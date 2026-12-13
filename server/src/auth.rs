use std::time::{Duration, Instant};

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::{AppState, error::ApiError};

pub const COOKIE: &str = "engramstack_session";
const SESSION_DAYS: i64 = 30;
const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);

pub struct Attempts {
    failures: u32,
    last: Instant,
}

#[derive(Clone, serde::Serialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub is_admin: bool,
}

pub struct Admin(pub User);

/// Password hashing is slow on purpose, so it runs off the async workers.
pub async fn hash_password(password: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("hashing failed: {e}"))
    })
    .await?
}

pub async fn verify_password(password: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .verify_password(password.as_bytes(), hash.as_str())
            .is_ok()
    })
    .await
    .unwrap_or(false)
}

pub async fn check_login_allowed(state: &AppState, username: &str) -> Result<(), ApiError> {
    let map = state.logins.lock().await;
    match map.get(&username.to_lowercase()) {
        Some(a) if a.failures >= MAX_FAILURES && a.last.elapsed() < LOCKOUT => {
            Err(ApiError::TooMany)
        }
        _ => Ok(()),
    }
}

pub async fn record_login(state: &AppState, username: &str, ok: bool) {
    let mut map = state.logins.lock().await;
    let key = username.to_lowercase();
    if ok {
        map.remove(&key);
        return;
    }
    // Keep the table bounded even if someone guesses random names.
    if map.len() > 1000 {
        map.retain(|_, a| a.last.elapsed() < LOCKOUT);
    }
    let entry = map.entry(key).or_insert(Attempts {
        failures: 0,
        last: Instant::now(),
    });
    if entry.last.elapsed() >= LOCKOUT {
        entry.failures = 0;
    }
    entry.failures += 1;
    entry.last = Instant::now();
}

fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Creates a session and returns the `Set-Cookie` value for it.
pub async fn create_session(state: &AppState, user_id: i64) -> Result<String, ApiError> {
    let bytes: [u8; 32] = rand::random();
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    sqlx::query("DELETE FROM sessions WHERE expires_at < now()")
        .execute(&state.db)
        .await?;
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, expires_at) \
         VALUES ($1, $2, now() + make_interval(days => $3))",
    )
    .bind(token_hash(&token))
    .bind(user_id)
    .bind(SESSION_DAYS as i32)
    .execute(&state.db)
    .await?;
    Ok(cookie(state, &token, SESSION_DAYS * 86_400))
}

pub fn cookie(state: &AppState, token: &str, max_age: i64) -> String {
    let secure = if state.cfg.cookie_secure {
        "; Secure"
    } else {
        ""
    };
    format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}")
}

pub fn session_token(parts: &Parts) -> Option<String> {
    parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, value)| value.to_string())
}

pub async fn end_session(db: &PgPool, token: &str) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
        .bind(token_hash(token))
        .execute(db)
        .await?;
    Ok(())
}

impl FromRequestParts<AppState> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let signed_out = || ApiError::Unauthorized("Sign in to continue.".into());
        let token = session_token(parts).ok_or_else(signed_out)?;
        let row: Option<(i64, String, bool)> = sqlx::query_as(
            "SELECT u.id, u.username, u.is_admin FROM sessions s JOIN users u ON u.id = s.user_id \
             WHERE s.token_hash = $1 AND s.expires_at > now()",
        )
        .bind(token_hash(&token))
        .fetch_optional(&state.db)
        .await?;
        let (id, username, is_admin) = row.ok_or_else(signed_out)?;
        Ok(User {
            id,
            username,
            is_admin,
        })
    }
}

impl FromRequestParts<AppState> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let user = User::from_request_parts(parts, state).await?;
        if user.is_admin {
            Ok(Admin(user))
        } else {
            Err(ApiError::Forbidden)
        }
    }
}
