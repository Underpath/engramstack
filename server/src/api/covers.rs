//! Choosing a cover: per album, and by which source is preferred.

use axum::{
    Json,
    extract::{Path, State},
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, ApiResult},
    mb,
};

type Empty = ApiResult<Json<serde_json::Value>>;

fn done() -> Empty {
    Ok(Json(serde_json::json!({})))
}

#[derive(Serialize, FromRow)]
struct Cover {
    image_id: i64,
    label: String,
    width: i32,
    height: i32,
}

#[derive(Serialize)]
pub struct Covers {
    options: Vec<Cover>,
    chosen: Option<i64>,
    searching: bool,
    searched: bool,
    /// Whether there is anywhere to search: the album is matched and matching is on.
    can_search: bool,
}

/// The files' cover, the archive's, and those of other editions, for an album of this person's.
const OPTIONS: &str = "\
WITH mine AS ( \
  SELECT a.id, a.cover_id AS disk, m.cover_id AS online FROM albums a \
    LEFT JOIN album_matches m ON m.album_id = a.id \
  WHERE a.id = $2 \
    AND a.library_id IN (SELECT library_id FROM library_members WHERE user_id = $1)), \
found AS ( \
  SELECT disk AS image_id, 'From your files' AS label, 0 AS rank FROM mine \
  UNION ALL SELECT online, 'Cover Art Archive', 1 FROM mine \
  UNION ALL SELECT o.image_id, o.label, 2 FROM cover_options o JOIN mine ON mine.id = o.album_id) \
SELECT image_id, label, width, height FROM ( \
  SELECT DISTINCT ON (f.image_id) f.image_id, f.label, f.rank, i.width, i.height \
  FROM found f JOIN images i ON i.id = f.image_id ORDER BY f.image_id, f.rank) c \
ORDER BY rank, label, image_id";

async fn own_album(state: &AppState, user: &User, id: i64) -> ApiResult<()> {
    sqlx::query_scalar::<_, i64>(
        "SELECT a.id FROM albums a WHERE a.id = $2 \
         AND a.library_id IN (SELECT library_id FROM library_members WHERE user_id = $1)",
    )
    .bind(user.id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .map(|_| ())
    .ok_or(ApiError::NotFound)
}

async fn options(state: &AppState, user: &User, id: i64) -> ApiResult<Vec<Cover>> {
    Ok(sqlx::query_as(OPTIONS)
        .bind(user.id)
        .bind(id)
        .fetch_all(&state.db)
        .await?)
}

pub async fn show(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Covers>> {
    own_album(&state, &user, id).await?;
    let chosen = sqlx::query_scalar(
        "SELECT image_id FROM cover_choices WHERE user_id = $1 AND album_id = $2",
    )
    .bind(user.id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (matched, searched, searching): (bool, bool, bool) = sqlx::query_as(
        "SELECT \
           EXISTS (SELECT 1 FROM album_matches WHERE album_id = $1 AND release_group_id IS NOT NULL), \
           EXISTS (SELECT 1 FROM album_matches WHERE album_id = $1 \
             AND options_found_at IS NOT NULL), \
           EXISTS (SELECT 1 FROM jobs WHERE kind = 'options' AND ref = $1::text)",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(Covers {
        options: options(&state, &user, id).await?,
        chosen,
        searching,
        searched,
        can_search: matched && state.mb.is_some(),
    }))
}

pub async fn find(user: User, State(state): State<AppState>, Path(id): Path<i64>) -> Empty {
    own_album(&state, &user, id).await?;
    mb::want_cover_options(&state, id).await?;
    done()
}

#[derive(Deserialize)]
pub struct Choice {
    /// Absent to go back to the person's usual order.
    image_id: Option<i64>,
}

pub async fn choose(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Choice>,
) -> Empty {
    own_album(&state, &user, id).await?;
    match body.image_id {
        Some(image) => {
            if !options(&state, &user, id)
                .await?
                .iter()
                .any(|c| c.image_id == image)
            {
                return Err(ApiError::NotFound);
            }
            sqlx::query(
                "INSERT INTO cover_choices (user_id, album_id, image_id) VALUES ($1, $2, $3) \
                 ON CONFLICT (user_id, album_id) DO UPDATE SET image_id = excluded.image_id",
            )
            .bind(user.id)
            .bind(id)
            .bind(image)
            .execute(&state.db)
            .await?;
        }
        None => {
            sqlx::query("DELETE FROM cover_choices WHERE user_id = $1 AND album_id = $2")
                .bind(user.id)
                .bind(id)
                .execute(&state.db)
                .await?;
        }
    }
    done()
}

#[derive(Serialize, Deserialize)]
pub struct Order {
    order: String,
}

pub async fn order(user: User, State(state): State<AppState>) -> ApiResult<Json<Order>> {
    let order: Option<String> =
        sqlx::query_scalar("SELECT cover_order FROM user_settings WHERE user_id = $1")
            .bind(user.id)
            .fetch_optional(&state.db)
            .await?;
    Ok(Json(Order {
        order: order.unwrap_or_else(|| "disk".into()),
    }))
}

pub async fn save_order(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<Order>,
) -> Empty {
    if !["disk", "online", "largest"].contains(&body.order.as_str()) {
        return Err(ApiError::BadRequest(
            "Choose disk, online or largest.".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO user_settings (user_id, cover_order) VALUES ($1, $2) \
         ON CONFLICT (user_id) DO UPDATE SET cover_order = excluded.cover_order",
    )
    .bind(user.id)
    .bind(&body.order)
    .execute(&state.db)
    .await?;
    if body.order != "disk" {
        mb::want_online_covers(&state).await?;
    }
    done()
}
