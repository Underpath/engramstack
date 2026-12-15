//! Search from anywhere: a few of the best artists, albums and tracks.

use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow};

use super::browse::{MINE, NO_FILES, ONE_COPY, like_pattern};
use crate::{AppState, auth::User, error::ApiResult};

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
}

#[derive(Serialize, FromRow)]
pub struct ArtistHit {
    id: i64,
    name: String,
    image_id: Option<i64>,
}

#[derive(Serialize, FromRow)]
pub struct AlbumHit {
    /// The album, where there are files.
    id: Option<i64>,
    /// The release, where it is owned only some other way.
    release_group_id: Option<String>,
    title: String,
    artist: String,
    year: Option<i32>,
    cover_id: Option<i64>,
}

#[derive(Serialize, FromRow)]
pub struct TrackHit {
    album_id: i64,
    title: String,
    album: String,
    artist: String,
    /// Set when the match was on who wrote it.
    composer: Option<String>,
    cover_id: Option<i64>,
}

#[derive(Serialize, Default)]
pub struct Hits {
    artists: Vec<ArtistHit>,
    albums: Vec<AlbumHit>,
    tracks: Vec<TrackHit>,
}

pub async fn search(
    user: User,
    State(state): State<AppState>,
    Query(query): Query<Search>,
) -> ApiResult<Json<Hits>> {
    let q = query.q.trim();
    if q.is_empty() || q.len() > 200 {
        return Ok(Json(Hits::default()));
    }
    let anywhere = like_pattern(q);
    // Names that begin with what was typed come first.
    let start = anywhere[1..].to_string();
    let owned = format!("{MINE} AND {ONE_COPY} AND a.missing_since IS NULL");
    let cover = "cover_for($1, a.id, a.cover_id, \
                 (SELECT m.cover_id FROM album_matches m WHERE m.album_id = a.id))";

    // Releases owned some other way, with no file of them here.
    let by_hand = format!(
        "release_group_state s JOIN mb_release_groups g ON g.id = s.release_group_id \
         WHERE s.user_id = $1 AND s.held IS NOT NULL AND {NO_FILES}"
    );

    let artists = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT ar.id, ar.name, coalesce(ar.portrait_id, \
             (SELECT {cover} FROM album_artists aa JOIN albums a ON a.id = aa.album_id \
              WHERE aa.artist_id = ar.id AND {owned} ORDER BY a.year DESC NULLS LAST LIMIT 1), \
             (SELECT g.cover_id FROM artist_release_groups x \
                JOIN release_group_state s ON s.release_group_id = x.release_group_id \
                JOIN mb_release_groups g ON g.id = s.release_group_id \
              WHERE x.artist_id = ar.id AND s.user_id = $1 AND s.held IS NOT NULL AND {NO_FILES} \
              ORDER BY g.cover_id IS NULL, g.first_release_date DESC LIMIT 1)) \
             AS image_id \
         FROM artists ar \
         WHERE unaccent(ar.name) ILIKE unaccent($2) \
           AND (EXISTS (SELECT 1 FROM user_artists u \
                  WHERE u.artist_id = ar.id AND u.user_id = $1 AND u.added) \
             OR EXISTS (SELECT 1 FROM album_artists aa JOIN albums a ON a.id = aa.album_id \
                  WHERE aa.artist_id = ar.id AND {owned}) \
             OR EXISTS (SELECT 1 FROM artist_release_groups x \
                  JOIN release_group_state s ON s.release_group_id = x.release_group_id \
                  JOIN mb_release_groups g ON g.id = s.release_group_id \
                  WHERE x.artist_id = ar.id AND s.user_id = $1 AND s.held IS NOT NULL \
                    AND {NO_FILES})) \
         ORDER BY NOT unaccent(ar.name) ILIKE unaccent($3), ar.sort_name, ar.id LIMIT 5"
    )))
    .bind(user.id)
    .bind(&anywhere)
    .bind(&start)
    .fetch_all(&state.db)
    .await?;
    let albums = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT * FROM ( \
           SELECT a.id, NULL::text AS release_group_id, a.title, ar.name AS artist, a.year, \
             {cover} AS cover_id \
           FROM albums a JOIN artists ar ON ar.id = a.album_artist_id WHERE {owned} \
           UNION ALL \
           SELECT NULL, g.id, g.title, g.artist_credit, \
             nullif(left(g.first_release_date, 4), '')::integer, g.cover_id \
           FROM {by_hand}) i \
         WHERE unaccent(i.title) ILIKE unaccent($2) \
         ORDER BY NOT unaccent(i.title) ILIKE unaccent($3), lower(i.title), i.id, \
           i.release_group_id LIMIT 6"
    )))
    .bind(user.id)
    .bind(&anywhere)
    .bind(&start)
    .fetch_all(&state.db)
    .await?;
    let tracks = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT a.id AS album_id, coalesce(f.title, 'Untitled') AS title, a.title AS album, \
                coalesce(f.artist, ar.name) AS artist, \
                CASE WHEN unaccent(coalesce(f.title, '')) ILIKE unaccent($2) THEN NULL \
                     ELSE f.composer END AS composer, \
                {cover} AS cover_id \
         FROM files f JOIN albums a ON a.id = f.album_id \
           JOIN artists ar ON ar.id = a.album_artist_id \
         WHERE {owned} AND (unaccent(f.title) ILIKE unaccent($2) \
           OR unaccent(f.composer) ILIKE unaccent($2)) \
         ORDER BY NOT coalesce(unaccent(f.title) ILIKE unaccent($3), false), lower(f.title), \
                  a.id LIMIT 6"
    )))
    .bind(user.id)
    .bind(&anywhere)
    .bind(&start)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(Hits {
        artists,
        albums,
        tracks,
    }))
}
