//! Following artists by name, whether or not any library has their music.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    auth::User,
    discovery::FORGET_ARTISTS,
    error::{ApiError, ApiResult},
    mb,
    scan::{
        albums::{name_key, sort_name},
        tags::clean,
    },
};

type Empty = ApiResult<Json<serde_json::Value>>;

fn done() -> Empty {
    Ok(Json(serde_json::json!({})))
}

#[derive(Deserialize)]
pub struct Name {
    q: String,
}

#[derive(Serialize)]
pub struct Found {
    mbid: String,
    name: String,
    disambiguation: Option<String>,
    kind: Option<String>,
    gender: Option<String>,
    country: Option<String>,
    /// The town or region they started in, or else the country's name.
    from: Option<String>,
    began: Option<String>,
    ended: Option<String>,
    disbanded: bool,
    genres: Vec<String>,
    aliases: Vec<String>,
    /// Already on this person's list of artists.
    id: Option<i64>,
}

fn off() -> ApiError {
    ApiError::Conflict("Set MUSICBRAINZ_CONTACT and restart the app to add artists.".into())
}

fn unreachable(e: impl std::fmt::Display) -> ApiError {
    ApiError::Conflict(format!("MusicBrainz could not be asked. {e}"))
}

pub async fn search(
    user: User,
    State(state): State<AppState>,
    Query(q): Query<Name>,
) -> ApiResult<Json<Vec<Found>>> {
    let client = state.mb.clone().ok_or_else(off)?;
    let name = q.q.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(ApiError::BadRequest("Enter an artist's name.".into()));
    }
    let found = client.find_artists(name).await.map_err(unreachable)?;
    let mut out = Vec::new();
    for artist in found {
        let Some(shown) = clean(&artist.name) else {
            continue;
        };
        let id: Option<i64> = sqlx::query_scalar(
            "SELECT a.id FROM artists a JOIN user_artists u ON u.artist_id = a.id \
             WHERE a.mbid = $1 AND u.user_id = $2",
        )
        .bind(&artist.id)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await?;
        let text = |s: Option<String>| s.as_deref().and_then(clean);
        let span = artist.life_span;
        let country = text(artist.country);
        let from = artist
            .begin_area
            .or(artist.area.filter(|_| country.is_none()))
            .and_then(|a| clean(&a.name));
        let mut tags = artist.tags;
        tags.retain(|t| t.count > 0);
        tags.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        let mut aliases = Vec::new();
        for alias in artist.aliases.iter().filter_map(|a| clean(&a.name)) {
            if aliases.len() < 4
                && name_key(&alias) != name_key(&shown)
                && !aliases.contains(&alias)
            {
                aliases.push(alias);
            }
        }
        out.push(Found {
            mbid: artist.id,
            name: shown,
            disambiguation: text(artist.disambiguation),
            kind: text(artist.kind),
            gender: text(artist.gender),
            country,
            from,
            disbanded: span.as_ref().and_then(|s| s.ended) == Some(true),
            began: span.as_ref().and_then(|s| text(s.begin.clone())),
            ended: span.and_then(|s| text(s.end)),
            genres: tags.iter().filter_map(|t| clean(&t.name)).take(5).collect(),
            aliases,
            id,
        });
    }
    Ok(Json(out))
}

/// How much of an artist's work to put in front of the person who adds them.
#[derive(Deserialize, Default, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Follow {
    /// Listed, and nothing more.
    None,
    /// What comes out from now on.
    #[default]
    New,
    /// That, and everything already out.
    All,
}

#[derive(Deserialize)]
pub struct Add {
    mbid: String,
    #[serde(default)]
    follow: Follow,
}

#[derive(Serialize)]
pub struct Added {
    id: i64,
}

pub async fn add(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<Add>,
) -> ApiResult<Json<Added>> {
    let client = state.mb.clone().ok_or_else(off)?;
    // The ID goes into an address, and "Various Artists" is not someone to follow.
    let mbid = body.mbid.to_ascii_lowercase();
    if !crate::scan::tags::is_mbid(&mbid) || mbid == "89ad4ac3-39f7-470e-963a-56509c546377" {
        return Err(ApiError::BadRequest("Pick an artist from the list.".into()));
    }
    // The name is MusicBrainz's, not whatever the browser says it is.
    let found = client.artist(&mbid).await.map_err(unreachable)?;
    let name = clean(&found.name).ok_or(ApiError::NotFound)?;
    let key = name_key(&name);

    let mut tx = state.db.begin().await?;
    // An artist known only by name gains the ID rather than being listed twice.
    sqlx::query(
        "UPDATE artists SET mbid = $1 WHERE id = \
           (SELECT id FROM artists WHERE name_key = $2 AND mbid IS NULL ORDER BY id LIMIT 1) \
         AND NOT EXISTS (SELECT 1 FROM artists WHERE mbid = $1)",
    )
    .bind(&mbid)
    .bind(&key)
    .execute(&mut *tx)
    .await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO artists (name, sort_name, name_key, mbid) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (mbid) DO UPDATE SET mbid = excluded.mbid RETURNING id",
    )
    .bind(&name)
    .bind(sort_name(&name))
    .bind(&key)
    .bind(&mbid)
    .fetch_one(&mut *tx)
    .await?;
    // What is chosen now replaces what was said before. A choice that matches the person's
    // usual settings is not stored, so that the artist keeps following those.
    let follow = body.follow != Follow::None;
    let usual: bool = sqlx::query_scalar(
        "SELECT coalesce((SELECT (settings->>'follow')::boolean FROM user_settings \
         WHERE user_id = $1), true)",
    )
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;
    let own = if follow == usual {
        serde_json::json!({})
    } else {
        serde_json::json!({ "follow": follow })
    };
    sqlx::query(
        "INSERT INTO user_artists (user_id, artist_id, added, settings, backlog) \
         VALUES ($1, $2, true, $3, $4) \
         ON CONFLICT (user_id, artist_id) DO UPDATE SET added = true, backlog = $4, \
           settings = (user_artists.settings - 'follow') || $3",
    )
    .bind(user.id)
    .bind(id)
    .bind(own)
    .bind(body.follow == Follow::All)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    mb::want_artist(&state, id).await?;
    Ok(Json(Added { id }))
}

/// Takes back an addition. An artist with albums in a library stays listed for those.
pub async fn remove(user: User, State(state): State<AppState>, Path(id): Path<i64>) -> Empty {
    let mut tx = state.db.begin().await?;
    let removed = sqlx::query(
        "UPDATE user_artists SET added = false WHERE user_id = $1 AND artist_id = $2 AND added",
    )
    .bind(user.id)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if removed.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    sqlx::query(
        "DELETE FROM user_artists u WHERE u.user_id = $1 AND u.artist_id = $2 \
         AND NOT EXISTS (SELECT 1 FROM album_artists aa JOIN albums a ON a.id = aa.album_id \
           JOIN library_members m ON m.library_id = a.library_id AND m.user_id = $1 \
           WHERE aa.artist_id = $2)",
    )
    .bind(user.id)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(FORGET_ARTISTS).execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}
