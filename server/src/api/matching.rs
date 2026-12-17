//! Looking at and correcting MusicBrainz matches. Scoped to the signed-in person's albums.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow, types::Json as Stored};

use super::browse::ONE_COPY;
use crate::{
    AppState,
    auth::User,
    error::{ApiError, ApiResult},
    mb::{self, Candidate, Decision},
};

const MINE: &str = "a.library_id IN (SELECT library_id FROM library_members WHERE user_id = $1) \
                    AND a.missing_since IS NULL";

#[derive(Serialize, FromRow)]
pub struct Status {
    matched: i64,
    review: i64,
    unmatched: i64,
    pending: i64,
    rejected: i64,
    #[sqlx(skip)]
    enabled: bool,
    /// Why waiting albums are not moving, if the last try failed.
    #[sqlx(skip)]
    problem: Option<String>,
}

pub async fn status(user: User, State(state): State<AppState>) -> ApiResult<Json<Status>> {
    let mut out: Status = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT count(*) FILTER (WHERE m.state = 'matched') AS matched, \
                count(*) FILTER (WHERE m.state = 'review') AS review, \
                count(*) FILTER (WHERE m.state = 'unmatched') AS unmatched, \
                count(*) FILTER (WHERE m.state = 'pending') AS pending, \
                count(*) FILTER (WHERE m.state = 'rejected') AS rejected \
         FROM albums a JOIN album_matches m ON m.album_id = a.id WHERE {MINE} AND {ONE_COPY}"
    )))
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;
    out.enabled = state.mb.is_some();
    if out.pending > 0 {
        out.problem = sqlx::query_scalar(
            "SELECT last_error FROM jobs WHERE kind = 'match' AND last_error IS NOT NULL \
             ORDER BY run_after DESC LIMIT 1",
        )
        .fetch_optional(&state.db)
        .await?;
    }
    Ok(Json(out))
}

#[derive(Serialize, FromRow)]
pub struct Unsettled {
    id: i64,
    title: String,
    artist: String,
    year: Option<i32>,
    cover_id: Option<i64>,
    tracks: i32,
    folder: Option<String>,
    note: Option<String>,
    candidates: Stored<Vec<Candidate>>,
}

#[derive(Deserialize)]
pub struct After {
    #[serde(default)]
    after: i64,
    /// The albums marked as not being on MusicBrainz, rather than those waiting for a choice.
    #[serde(default)]
    rejected: bool,
}

pub async fn attention(
    user: User,
    State(state): State<AppState>,
    Query(q): Query<After>,
) -> ApiResult<Json<Vec<Unsettled>>> {
    Ok(Json(
        sqlx::query_as(AssertSqlSafe(format!(
            "SELECT a.id, a.title, ar.name AS artist, a.year, cover_for($1, a.id, a.cover_id, m.cover_id) AS cover_id, \
                m.track_count AS tracks, \
                (SELECT regexp_replace(f.rel_path, '/?[^/]*$', '') FROM files f \
                  JOIN libraries l ON l.id = f.library_id AND l.kind = 'folder' \
                  WHERE f.album_id = a.id ORDER BY f.rel_path LIMIT 1) AS folder, \
                m.note, m.candidates \
             FROM albums a JOIN album_matches m ON m.album_id = a.id \
               JOIN artists ar ON ar.id = a.album_artist_id \
             WHERE {MINE} AND {ONE_COPY} AND (CASE WHEN $3 THEN m.state = 'rejected' \
                  ELSE m.state IN ('review', 'unmatched') END) AND a.id > $2 \
             ORDER BY a.id LIMIT 20"
        )))
        .bind(user.id)
        .bind(q.after)
        .bind(q.rejected)
        .fetch_all(&state.db)
        .await?,
    ))
}

async fn require_album(state: &AppState, user: &User, id: i64) -> ApiResult<()> {
    let ok: bool = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM albums a WHERE {MINE} AND a.id = $2)"
    )))
    .bind(user.id)
    .bind(id)
    .fetch_one(&state.db)
    .await?;
    if ok { Ok(()) } else { Err(ApiError::NotFound) }
}

#[derive(Serialize, FromRow)]
pub struct Edition {
    release_id: String,
    title: String,
    date: Option<String>,
    country: Option<String>,
    format: Option<String>,
    disambiguation: Option<String>,
    tracks: i32,
}

#[derive(Serialize, FromRow)]
pub struct Match {
    state: String,
    source: Option<String>,
    note: Option<String>,
    release_id: Option<String>,
    /// What the album is, even when which edition is not known.
    release_group_id: Option<String>,
    group_title: Option<String>,
    candidates: Stored<Vec<Candidate>>,
    #[sqlx(skip)]
    editions: Vec<Edition>,
    #[sqlx(skip)]
    enabled: bool,
}

pub async fn show(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Match>> {
    require_album(&state, &user, id).await?;
    let mut out: Match = sqlx::query_as(
        "SELECT m.state, m.source, m.note, m.release_id, m.release_group_id, g.title AS group_title, \
                m.candidates FROM album_matches m \
           LEFT JOIN mb_release_groups g ON g.id = m.release_group_id WHERE m.album_id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .unwrap_or(Match {
        state: "pending".into(),
        source: None,
        note: None,
        release_id: None,
        release_group_id: None,
        group_title: None,
        candidates: Stored(Vec::new()),
        editions: Vec::new(),
        enabled: false,
    });
    out.enabled = state.mb.is_some();
    if let Some(group) = &out.release_group_id {
        out.editions = sqlx::query_as(
            "SELECT id AS release_id, title, date, country, format, disambiguation, \
                    track_count AS tracks FROM mb_releases \
             WHERE release_group_id = $1 ORDER BY date NULLS LAST, id LIMIT 100",
        )
        .bind(group)
        .fetch_all(&state.db)
        .await?;
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct Search {
    title: String,
    #[serde(default)]
    artist: String,
}

pub async fn search(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<Search>,
) -> ApiResult<Json<Vec<Candidate>>> {
    require_album(&state, &user, id).await?;
    let client = state.mb.clone().ok_or_else(off)?;
    let title = q.title.trim();
    let artist = q.artist.trim();
    if title.is_empty() || title.len() > 300 || artist.len() > 300 {
        return Err(ApiError::BadRequest("Enter a title to search for.".into()));
    }
    let files = mb::local_album(&state.db, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let artist = (!artist.is_empty()).then_some(artist);
    let found = mb::search_ranked(&client, &files.local, title, artist)
        .await
        .map_err(|e| ApiError::Conflict(format!("MusicBrainz could not be searched. {e}")))?;
    Ok(Json(found.iter().take(15).map(Candidate::from).collect()))
}

fn off() -> ApiError {
    ApiError::Conflict("Matching is off. Set MUSICBRAINZ_CONTACT and restart the app.".into())
}

/// The release ID in a pasted ID or musicbrainz.org release address.
fn release_id(input: &str) -> Option<String> {
    let input = input.trim();
    let id = match input.split_once("/release/") {
        Some((_, rest)) => rest.get(..36)?,
        None => input,
    };
    let valid = id.len() == 36
        && id.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        });
    valid.then(|| id.to_ascii_lowercase())
}

#[derive(Deserialize)]
pub struct Move {
    extra: bool,
}

/// Moves a file between an album's tracks and its extras, which holds against later sorting.
pub async fn move_file(
    user: User,
    State(state): State<AppState>,
    Path((id, file)): Path<(i64, i64)>,
    Json(to): Json<Move>,
) -> ApiResult<Json<serde_json::Value>> {
    require_album(&state, &user, id).await?;
    let moved = sqlx::query(
        "UPDATE files SET moved = CASE WHEN $3 = extra THEN NULL ELSE $3 END \
         WHERE id = $2 AND album_id = $1",
    )
    .bind(id)
    .bind(file)
    .bind(to.extra)
    .execute(&state.db)
    .await?;
    if moved.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    mb::extras::sort(&state.db, id).await?;
    Ok(Json(serde_json::json!({})))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Action {
    Use {
        release: String,
    },
    /// The album is that of this release's group, whichever edition it is.
    Group {
        release: String,
    },
    Retry,
    Reject,
}

pub async fn decide(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(action): Json<Action>,
) -> ApiResult<Json<serde_json::Value>> {
    require_album(&state, &user, id).await?;
    let group = matches!(action, Action::Group { .. });
    let decision = match action {
        Action::Use { release } | Action::Group { release } => {
            if state.mb.is_none() {
                return Err(off());
            }
            let id = release_id(&release).ok_or_else(|| {
                ApiError::BadRequest(
                    "Paste the address of a release page on musicbrainz.org, or its ID.".into(),
                )
            })?;
            if group {
                Decision::Group(id)
            } else {
                Decision::Use(id)
            }
        }
        Action::Retry => Decision::Retry,
        Action::Reject => Decision::Reject,
    };
    mb::decide(&state, id, decision).await?;
    Ok(Json(serde_json::json!({})))
}
