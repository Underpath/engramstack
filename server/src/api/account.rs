use axum::{
    Json,
    extract::State,
    http::{header, request::Parts},
    response::IntoResponse,
};
use serde::Deserialize;

use crate::{
    AppState,
    auth::{self, User},
    error::{ApiError, ApiResult},
};

#[derive(Deserialize)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

pub fn validate(username: &str, password: &str) -> ApiResult<String> {
    let username = username.trim();
    if username.is_empty()
        || username.chars().count() > 40
        || username.chars().any(char::is_control)
    {
        return Err(ApiError::BadRequest(
            "Use a name of 1 to 40 characters.".into(),
        ));
    }
    validate_password(password)?;
    Ok(username.to_string())
}

fn validate_password(password: &str) -> ApiResult<()> {
    if !(8..=200).contains(&password.chars().count()) {
        return Err(ApiError::BadRequest(
            "Use a password of 8 to 200 characters.".into(),
        ));
    }
    Ok(())
}

async fn user_count(state: &AppState) -> ApiResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&state.db)
        .await?)
}

pub async fn session(
    State(state): State<AppState>,
    user: Result<User, ApiError>,
) -> ApiResult<Json<serde_json::Value>> {
    let user = match user {
        Ok(u) => Some(u),
        Err(ApiError::Unauthorized(_)) => None,
        Err(e) => return Err(e),
    };
    Ok(Json(serde_json::json!({
        "user": user,
        "setup_required": user_count(&state).await? == 0,
        // Only to people who are signed in.
        "version": user.is_some().then_some(env!("CARGO_PKG_VERSION")),
    })))
}

async fn signed_in(state: &AppState, user: User) -> ApiResult<impl IntoResponse + use<>> {
    let cookie = auth::create_session(state, user.id).await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(user)))
}

/// Creates the first account, which is the admin. Works only while there are no accounts.
pub async fn setup(
    State(state): State<AppState>,
    Json(body): Json<Credentials>,
) -> ApiResult<impl IntoResponse> {
    let username = validate(&body.username, &body.password)?;
    let hash = auth::hash_password(body.password).await?;
    let mut tx = state.db.begin().await?;
    // Two people finishing setup at once must not both become the first admin.
    sqlx::query("SELECT pg_advisory_xact_lock(1)")
        .execute(&mut *tx)
        .await?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO users (username, password_hash, is_admin) \
         SELECT $1, $2, true WHERE NOT EXISTS (SELECT 1 FROM users) RETURNING id",
    )
    .bind(&username)
    .bind(hash)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    let id = id.ok_or_else(|| ApiError::Conflict("Setup is already done. Sign in.".into()))?;
    signed_in(
        &state,
        User {
            id,
            username,
            is_admin: true,
        },
    )
    .await
}

pub async fn login(
    State(state): State<AppState>,
    Json(body): Json<Credentials>,
) -> ApiResult<impl IntoResponse> {
    let name = body.username.trim().to_string();
    if name.chars().count() > 40 || body.password.len() > 1000 {
        return Err(ApiError::Unauthorized("Wrong name or password.".into()));
    }
    auth::check_login_allowed(&state, &name).await?;
    let row: Option<(i64, String, bool, String)> = sqlx::query_as(
        "SELECT id, username, is_admin, password_hash FROM users WHERE lower(username) = lower($1)",
    )
    .bind(&name)
    .fetch_optional(&state.db)
    .await?;
    let user = match row {
        Some((id, username, is_admin, hash)) => auth::verify_password(body.password, hash)
            .await
            .then_some(User {
                id,
                username,
                is_admin,
            }),
        None => {
            // Spend the same time as for a real account, so names cannot be probed.
            auth::hash_password(body.password).await?;
            None
        }
    };
    auth::record_login(&state, &name, user.is_some()).await;
    let user = user.ok_or_else(|| ApiError::Unauthorized("Wrong name or password.".into()))?;
    signed_in(&state, user).await
}

pub async fn logout(State(state): State<AppState>, parts: Parts) -> ApiResult<impl IntoResponse> {
    if let Some(token) = auth::session_token(&parts) {
        auth::end_session(&state.db, &token).await?;
    }
    Ok((
        [(header::SET_COOKIE, auth::cookie(&state, "", 0))],
        Json(serde_json::json!({})),
    ))
}

#[derive(Deserialize)]
pub struct PasswordChange {
    current: String,
    new: String,
}

pub async fn change_password(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<PasswordChange>,
) -> ApiResult<impl IntoResponse> {
    validate_password(&body.new)?;
    auth::check_login_allowed(&state, &user.username).await?;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
    let ok = body.current.len() <= 1000 && auth::verify_password(body.current, hash).await;
    auth::record_login(&state, &user.username, ok).await;
    if !ok {
        return Err(ApiError::BadRequest(
            "The current password is wrong.".into(),
        ));
    }
    let hash = auth::hash_password(body.new).await?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(user.id)
        .bind(hash)
        .execute(&state.db)
        .await?;
    // Sign out every other device.
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(user.id)
        .execute(&state.db)
        .await?;
    signed_in(&state, user).await
}
