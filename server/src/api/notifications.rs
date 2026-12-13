//! A person's feed address and push channels.

use axum::{
    Json,
    extract::{Path, State},
    http::header,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, FromRow};

use crate::{
    AppState,
    auth::User,
    error::{ApiError, ApiResult},
    notify,
};

type Empty = ApiResult<Json<serde_json::Value>>;

fn done() -> Empty {
    Ok(Json(serde_json::json!({})))
}

/// Where this app is reached, as the person's browser sees it, for links in messages.
fn base(input: &str) -> ApiResult<String> {
    let url = notify::address(input).map_err(|e| ApiError::BadRequest(e.into()))?;
    Ok(url.origin().ascii_serialization())
}

#[derive(Serialize, FromRow)]
struct Channel {
    id: i64,
    kind: String,
    host: String,
    last_sent_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
}

#[derive(Serialize)]
pub struct Overview {
    feed: Option<String>,
    channels: Vec<Channel>,
}

pub async fn overview(user: User, State(state): State<AppState>) -> ApiResult<Json<Overview>> {
    let feed: Option<(Vec<u8>, String)> =
        sqlx::query_as("SELECT token, link_base FROM feeds WHERE user_id = $1")
            .bind(user.id)
            .fetch_optional(&state.db)
            .await?;
    let feed = feed.and_then(|(token, base)| {
        let token = state.secret.open(&token)?;
        Some(format!("{base}/api/feed/{token}"))
    });
    let channels = sqlx::query_as(
        "SELECT id, kind, host, last_sent_at, last_error FROM notification_channels \
         WHERE user_id = $1 ORDER BY id",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(Overview { feed, channels }))
}

#[derive(Deserialize)]
pub struct NewFeed {
    base: String,
}

/// Makes a feed address, replacing any earlier one.
pub async fn create_feed(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<NewFeed>,
) -> Empty {
    let base = base(&body.base)?;
    let token: String = rand::random::<[u8; 24]>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    sqlx::query(
        "INSERT INTO feeds (user_id, token_hash, token, link_base) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (user_id) DO UPDATE SET token_hash = excluded.token_hash, \
           token = excluded.token, link_base = excluded.link_base",
    )
    .bind(user.id)
    .bind(Sha256::digest(token.as_bytes()).to_vec())
    .bind(state.secret.seal(&token)?)
    .bind(base)
    .execute(&state.db)
    .await?;
    done()
}

pub async fn remove_feed(user: User, State(state): State<AppState>) -> Empty {
    sqlx::query("DELETE FROM feeds WHERE user_id = $1")
        .bind(user.id)
        .execute(&state.db)
        .await?;
    done()
}

/// The feed itself. A feed reader cannot sign in, so the address is the permission.
pub async fn feed(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<impl IntoResponse> {
    let (user, base): (i64, String) =
        sqlx::query_as("SELECT user_id, link_base FROM feeds WHERE token_hash = $1")
            .bind(Sha256::digest(token.as_bytes()).to_vec())
            .fetch_optional(&state.db)
            .await?
            .ok_or(ApiError::NotFound)?;
    let items: Vec<notify::Item> = sqlx::query_as(AssertSqlSafe(format!(
        "{} WHERE n.user_id = $1 ORDER BY n.found_at DESC, g.id LIMIT 100",
        notify::ITEMS
    )))
    .bind(user)
    .fetch_all(&state.db)
    .await?;
    Ok((
        [(header::CONTENT_TYPE, "application/rss+xml; charset=utf-8")],
        notify::rss(&base, &items),
    ))
}

#[derive(Deserialize)]
pub struct NewChannel {
    kind: String,
    url: String,
    token: Option<String>,
    base: String,
}

pub async fn add_channel(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<NewChannel>,
) -> Empty {
    if !["ntfy", "discord", "webhook"].contains(&body.kind.as_str()) {
        return Err(ApiError::BadRequest(
            "Choose ntfy, Discord or webhook.".into(),
        ));
    }
    if body.url.len() > 2000 || body.token.as_ref().is_some_and(|t| t.len() > 500) {
        return Err(ApiError::BadRequest("That is too long.".into()));
    }
    let url = notify::address(&body.url).map_err(|e| ApiError::BadRequest(e.into()))?;
    if body.kind == "ntfy" && notify::ntfy_topic(&url).is_none() {
        return Err(ApiError::BadRequest(
            "Include the topic, such as https://ntfy.sh/your-topic.".into(),
        ));
    }
    let token = body
        .token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty() && body.kind == "ntfy")
        .map(|t| state.secret.seal(t))
        .transpose()?;
    let host = match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
        None => url.host_str().unwrap_or_default().to_string(),
    };
    let added = sqlx::query(
        "INSERT INTO notification_channels (user_id, kind, url, token, host, link_base) \
         SELECT $1, $2, $3, $4, $5, $6 \
         WHERE (SELECT count(*) FROM notification_channels WHERE user_id = $1) < 10",
    )
    .bind(user.id)
    .bind(&body.kind)
    .bind(state.secret.seal(url.as_str())?)
    .bind(token)
    .bind(host)
    .bind(base(&body.base)?)
    .execute(&state.db)
    .await?;
    if added.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "Remove one before adding another.".into(),
        ));
    }
    done()
}

pub async fn test_channel(user: User, State(state): State<AppState>, Path(id): Path<i64>) -> Empty {
    let (kind, url, token, link_base): (String, Vec<u8>, Option<Vec<u8>>, String) = sqlx::query_as(
        "SELECT kind, url, token, link_base FROM notification_channels \
         WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    let target = notify::Target {
        kind,
        url: state.secret.open(&url).ok_or(ApiError::BadRequest(
            "Remove this address and add it again: its key was lost.".into(),
        ))?,
        token: token.and_then(|t| state.secret.open(&t)),
        link_base,
    };
    notify::test(&target).await.map_err(ApiError::BadRequest)?;
    // It works, so anything waiting need not sit out the rest of a backoff.
    sqlx::query(
        "UPDATE notification_channels SET failures = 0, last_error = NULL, next_attempt = now() \
         WHERE id = $1",
    )
    .bind(id)
    .execute(&state.db)
    .await?;
    done()
}

pub async fn remove_channel(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Empty {
    let removed = sqlx::query("DELETE FROM notification_channels WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    if removed.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    done()
}
