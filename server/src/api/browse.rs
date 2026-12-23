//! The collection. Every query here is limited to the libraries of the signed-in person.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::header,
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow};

use crate::{
    AppState,
    auth::User,
    error::{ApiError, ApiResult},
    images,
};

pub const MINE: &str =
    "a.library_id IN (SELECT library_id FROM library_members WHERE user_id = $1)";

/// The same album seen on disk and on a server counts once: the disk copy is the one shown.
/// Two releases with different MusicBrainz IDs are different albums.
pub const ONE_COPY: &str = "NOT (EXISTS (SELECT 1 FROM libraries sl \
      WHERE sl.id = a.library_id AND sl.kind = 'subsonic') \
    AND EXISTS (SELECT 1 FROM albums d \
      JOIN libraries dl ON dl.id = d.library_id \
      JOIN library_members dm ON dm.library_id = d.library_id AND dm.user_id = $1 \
      WHERE d.id <> a.id AND d.missing_since IS NULL \
        AND (dl.kind = 'folder' OR d.id < a.id) \
        AND (d.release_mbid = a.release_mbid \
          OR (d.album_artist_id = a.album_artist_id AND lower(d.title) = lower(a.title) \
            AND (d.release_mbid IS NULL OR a.release_mbid IS NULL)))))";

/// No album of this person's that is still there is of this release group (`g`).
pub const NO_FILES: &str = "NOT EXISTS (SELECT 1 FROM albums a JOIN album_matches m ON m.album_id = a.id \
    WHERE m.release_group_id = g.id AND a.missing_since IS NULL \
      AND a.library_id IN (SELECT library_id FROM library_members WHERE user_id = $1))";

/// Online data about an album, where there is a match.
const MATCH_JOIN: &str = "LEFT JOIN album_matches m ON m.album_id = a.id \
    LEFT JOIN mb_releases r ON r.id = m.release_id \
    LEFT JOIN mb_release_groups g ON g.id = m.release_group_id";
/// The person's pick, else by their cover order, which starts with what is on disk.
const COVER: &str = "cover_for($1, a.id, a.cover_id, m.cover_id)";
const TYPE: &str = "coalesce(a.release_type, lower(g.primary_type))";

/// One thing in the collection: an album with files, or a release owned only some other way.
#[derive(Serialize, FromRow)]
pub struct AlbumCard {
    /// The album, where there are files.
    id: Option<i64>,
    /// The release, where there are none.
    release_group_id: Option<String>,
    /// How it is owned, where there are no files.
    media: Option<String>,
    title: String,
    artist_id: Option<i64>,
    artist: String,
    year: Option<i32>,
    cover_id: Option<i64>,
    release_type: Option<String>,
    missing: bool,
    /// Listened to and set aside, where there are no files.
    set_aside: bool,
    #[serde(skip)]
    sort_key: String,
    #[serde(skip)]
    tie: String,
    /// The divider it sits behind: a letter, or a year. Empty where the order has none.
    group: String,
}

#[derive(Deserialize)]
pub struct AlbumQuery {
    #[serde(default)]
    sort: String,
    q: Option<String>,
    artist_id: Option<i64>,
    #[serde(default)]
    missing: bool,
    after_key: Option<String>,
    after_id: Option<String>,
    limit: Option<i64>,
    r#type: Option<String>,
    year_from: Option<i32>,
    year_to: Option<i32>,
    status: Option<i64>,
    #[serde(default)]
    wishlisted: bool,
    /// Only what was added by hand, with no files.
    #[serde(default)]
    manual: bool,
    /// Start at this divider, for jumping ahead by letter.
    from: Option<String>,
    /// Everything that matches, in one page, for stepping from one album to the next.
    #[serde(default)]
    all: bool,
    /// "all" adds what was listened to, wanted or set aside without being owned; "aside" is only
    /// what was set aside. Anything else is the collection.
    show: Option<String>,
}

#[derive(Serialize)]
pub struct Cursor {
    after_key: String,
    after_id: String,
}

#[derive(Serialize)]
pub struct AlbumPage {
    albums: Vec<AlbumCard>,
    total: i64,
    /// Every letter there is to jump to, whichever one the page starts at.
    letters: Vec<String>,
    next: Option<Cursor>,
}

/// One ascending text key per sort order, so that a single keyset condition serves them all.
/// Accents are ignored, and names that do not start with a letter come first, so that each
/// letter's albums stay together.
fn sort_expression(sort: &str) -> String {
    match sort {
        "title" => by_name("i.title"),
        "added" => {
            "lpad((9999999999 - floor(extract(epoch FROM i.added_at))::bigint)::text, 10, '0')"
                .into()
        }
        "year" => {
            "lpad((9999 - coalesce(i.year, 0))::text, 4, '0') || lower(unaccent(i.title))".into()
        }
        _ => format!(
            "{} || chr(31) || lpad(coalesce(i.year, 9999)::text, 4, '0') || chr(31) || lower(i.title)",
            by_name("i.artist_sort")
        ),
    }
}

fn by_name(column: &str) -> String {
    format!(
        "CASE WHEN unaccent({column}) ~ '^[[:alpha:]]' THEN '1' ELSE '0' END \
         || lower(unaccent({column}))"
    )
}

fn letter(column: &str) -> String {
    format!(
        "CASE WHEN unaccent({column}) ~ '^[[:alpha:]]' THEN upper(left(unaccent({column}), 1)) \
         ELSE '#' END"
    )
}

fn group_expression(sort: &str) -> String {
    match sort {
        "title" => letter("i.title"),
        "added" => "''".into(),
        "year" => "coalesce(i.year::text, 'Year unknown')".into(),
        _ => letter("i.artist_sort"),
    }
}

pub fn like_pattern(q: &str) -> String {
    let escaped = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// A random pick of covers from the whole collection, for the wall behind the list pages.
pub async fn wall(user: User, State(state): State<AppState>) -> ApiResult<Json<Vec<i64>>> {
    let covers = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT cover_id FROM (SELECT DISTINCT {COVER} AS cover_id FROM albums a {MATCH_JOIN} \
         WHERE {MINE} AND {ONE_COPY} AND a.missing_since IS NULL) c \
         WHERE cover_id IS NOT NULL ORDER BY random() LIMIT 160"
    )))
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(covers))
}

pub async fn albums(
    user: User,
    State(state): State<AppState>,
    Query(q): Query<AlbumQuery>,
) -> ApiResult<Json<AlbumPage>> {
    let key = sort_expression(&q.sort);
    let group = group_expression(&q.sort);
    let lettered = !q.all && !matches!(q.sort.as_str(), "added" | "year");
    let limit = if q.all {
        i64::MAX - 1
    } else {
        q.limit.unwrap_or(60).clamp(1, 200)
    };
    let search =
        q.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 200)
            .map(like_pattern);
    let kind = q
        .r#type
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase);
    let show = match q.show.as_deref() {
        Some("all") => "all",
        Some("aside") => "aside",
        _ => "",
    };
    // What the person has said about releases they do not own, for the wider views.
    let tracked = if show.is_empty() {
        String::new()
    } else {
        format!(
            " UNION ALL \
           SELECT NULL, g.id, NULL, 'r' || g.id, g.title, who.id, coalesce(who.name, g.artist_credit), \
             coalesce(who.sort_name, g.artist_credit), \
             nullif(left(g.first_release_date, 4), '')::integer, 'epoch'::timestamptz, \
             g.cover_id, lower(g.primary_type), false, g.id, NULL, s.set_aside \
           FROM release_group_state s JOIN mb_release_groups g ON g.id = s.release_group_id \
             LEFT JOIN LATERAL (SELECT ar.id, ar.name, ar.sort_name FROM artist_release_groups x \
               JOIN artists ar ON ar.id = x.artist_id WHERE x.release_group_id = g.id \
               ORDER BY ar.id LIMIT 1) who ON true \
           WHERE s.user_id = $1 AND s.held IS NULL AND {NO_FILES} \
             AND (s.set_aside OR s.wishlisted OR s.status_id IS NOT NULL)"
        )
    };
    // Albums with files, and releases owned some other way that no file here is of.
    let items = format!(
        "WITH items AS ( \
           SELECT a.id AS album_id, NULL::text AS release_group_id, NULL::text AS media, \
             'a' || lpad(a.id::text, 12, '0') AS tie, a.title, ar.id AS artist_id, ar.name AS artist, \
             ar.sort_name AS artist_sort, a.year, a.added_at, {COVER} AS cover_id, \
             {TYPE} AS release_type, a.missing_since IS NOT NULL AS missing, \
             m.release_group_id AS known_as, m.release_id, false AS aside \
           FROM albums a JOIN artists ar ON ar.id = a.album_artist_id {MATCH_JOIN} \
           WHERE {MINE} AND {ONE_COPY} \
           UNION ALL \
           SELECT NULL, g.id, s.held, 'r' || g.id, g.title, who.id, coalesce(who.name, g.artist_credit), \
             coalesce(who.sort_name, g.artist_credit), \
             nullif(left(g.first_release_date, 4), '')::integer, \
             coalesce((SELECT max(e.at) FROM state_events e WHERE e.user_id = $1 \
               AND e.release_group_id = g.id AND e.what LIKE '%Owned %'), 'epoch'::timestamptz), \
             g.cover_id, lower(g.primary_type), false, g.id, NULL, false \
           FROM release_group_state s JOIN mb_release_groups g ON g.id = s.release_group_id \
             LEFT JOIN LATERAL (SELECT ar.id, ar.name, ar.sort_name FROM artist_release_groups x \
               JOIN artists ar ON ar.id = x.artist_id WHERE x.release_group_id = g.id \
               ORDER BY ar.id LIMIT 1) who ON true \
           WHERE s.user_id = $1 AND s.held IS NOT NULL AND {NO_FILES}{tracked})"
    );
    let aside_only = if show == "aside" { " AND i.aside" } else { "" };
    let filter = format!(
        "FROM items i \
         WHERE i.missing = $2 \
           AND ($3::bigint IS NULL OR EXISTS (SELECT 1 FROM album_artists aa \
             WHERE aa.album_id = i.album_id AND aa.artist_id = $3) \
             OR (i.album_id IS NULL AND EXISTS (SELECT 1 FROM artist_release_groups x \
               WHERE x.release_group_id = i.known_as AND x.artist_id = $3))) \
           AND ($4::text IS NULL OR loosely(i.artist || ' ' || i.title, $4) \
             OR EXISTS (SELECT 1 FROM album_artists aa JOIN artists c ON c.id = aa.artist_id \
               WHERE aa.album_id = i.album_id AND loosely(c.name, $4)) OR EXISTS ( \
             SELECT 1 FROM files f WHERE f.album_id = i.album_id \
               AND (unaccent(f.composer) ILIKE unaccent($4) OR unaccent(f.title) ILIKE unaccent($4) OR unaccent(f.artist) ILIKE unaccent($4))) \
             OR EXISTS (SELECT 1 FROM mb_tracks t \
               WHERE t.release_id = i.release_id AND unaccent(t.composers) ILIKE unaccent($4))) \
           AND ($5::text IS NULL OR starts_with(lower(i.release_type), $5)) \
           AND ($6::integer IS NULL OR i.year >= $6) AND ($7::integer IS NULL OR i.year <= $7) \
           AND ($8::bigint IS NULL OR $8 = coalesce( \
             (SELECT s.status_id FROM release_group_state s \
               WHERE s.user_id = $1 AND s.release_group_id = i.known_as), \
             (SELECT id FROM statuses WHERE user_id = $1 AND builtin = 'listened'))) \
           AND (NOT $9 OR EXISTS (SELECT 1 FROM release_group_state s WHERE s.user_id = $1 \
             AND s.release_group_id = i.known_as AND s.wishlisted)) \
           AND (NOT $10 OR i.album_id IS NULL){aside_only}"
    );
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!("{items} SELECT count(*) {filter}")))
        .bind(user.id)
        .bind(q.missing)
        .bind(q.artist_id)
        .bind(&search)
        .bind(&kind)
        .bind(q.year_from)
        .bind(q.year_to)
        .bind(q.status)
        .bind(q.wishlisted)
        .bind(q.manual)
        .fetch_one(&state.db)
        .await?;
    let letters: Vec<String> = if lettered {
        sqlx::query_scalar(AssertSqlSafe(format!(
            "{items} SELECT letter FROM (SELECT DISTINCT {group} AS letter {filter}) l \
             ORDER BY letter COLLATE \"C\""
        )))
        .bind(user.id)
        .bind(q.missing)
        .bind(q.artist_id)
        .bind(&search)
        .bind(&kind)
        .bind(q.year_from)
        .bind(q.year_to)
        .bind(q.status)
        .bind(q.wishlisted)
        .bind(q.manual)
        .fetch_all(&state.db)
        .await?
    } else {
        Vec::new()
    };
    let from = q.from.as_deref().filter(|f| lettered && !f.is_empty());
    let sql = format!(
        "{items} SELECT i.album_id AS id, i.release_group_id, i.media, i.title, i.artist_id, i.artist, \
                i.year, i.cover_id, i.release_type, i.missing, i.aside AS set_aside, {key} AS sort_key, i.tie, \
                {group} AS \"group\" \
         {filter} AND ($11::text IS NULL OR ({key}, i.tie) > ($11, $12)) \
           AND ($14::text IS NULL OR ({group}) >= $14 COLLATE \"C\") \
         ORDER BY {key}, i.tie LIMIT $13"
    );
    let mut albums: Vec<AlbumCard> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(user.id)
        .bind(q.missing)
        .bind(q.artist_id)
        .bind(&search)
        .bind(&kind)
        .bind(q.year_from)
        .bind(q.year_to)
        .bind(q.status)
        .bind(q.wishlisted)
        .bind(q.manual)
        .bind(&q.after_key)
        .bind(q.after_id.as_deref().unwrap_or_default())
        .bind(limit + 1)
        .bind(from)
        .fetch_all(&state.db)
        .await?;
    let more = albums.len() as i64 > limit;
    albums.truncate(limit as usize);
    let next = albums.last().filter(|_| more).map(|a| Cursor {
        after_key: a.sort_key.clone(),
        after_id: a.tie.clone(),
    });
    Ok(Json(AlbumPage {
        albums,
        total,
        letters,
        next,
    }))
}

#[derive(Serialize, FromRow)]
pub struct Track {
    id: i64,
    video: bool,
    /// Kept with the album, but not one of its tracks.
    extra: bool,
    /// Whether that is as a person said.
    moved: bool,
    disc_no: Option<i32>,
    track_no: Option<i32>,
    title: Option<String>,
    artist: Option<String>,
    composer: Option<String>,
    duration_ms: Option<i64>,
    format: Option<String>,
}

#[derive(Serialize, FromRow)]
pub struct Album {
    id: i64,
    title: String,
    artist_id: i64,
    artist: String,
    year: Option<i32>,
    release_type: Option<String>,
    cover_id: Option<i64>,
    color: Option<String>,
    library: String,
    missing: bool,
    release_id: Option<String>,
    release_group_id: Option<String>,
    #[sqlx(skip)]
    tracks: Vec<Track>,
    /// Who it is filed under, in credit order.
    #[sqlx(skip)]
    artists: Vec<Credited>,
}

#[derive(Serialize, FromRow)]
pub struct Credited {
    id: i64,
    name: String,
}

pub async fn album(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Album>> {
    let mut album: Album = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT a.id, a.title, ar.id AS artist_id, ar.name AS artist, a.year, \
                {TYPE} AS release_type, {COVER} AS cover_id, i.color, l.name AS library, \
                a.missing_since IS NOT NULL AS missing, m.release_id, m.release_group_id \
         FROM albums a JOIN artists ar ON ar.id = a.album_artist_id {MATCH_JOIN} \
           JOIN libraries l ON l.id = a.library_id LEFT JOIN images i ON i.id = {COVER} \
         WHERE {MINE} AND a.id = $2"
    )))
    .bind(user.id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    album.artists = sqlx::query_as(
        "SELECT ar.id, ar.name FROM album_artists aa JOIN artists ar ON ar.id = aa.artist_id \
         WHERE aa.album_id = $1 ORDER BY aa.position",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    album.tracks = sqlx::query_as(
        "SELECT f.id, f.video, f.is_extra AS extra, f.moved IS NOT NULL AS moved, \
           f.disc_no, f.track_no, f.title, f.artist, \
           coalesce(f.composer, (SELECT t.composers FROM mb_tracks t WHERE t.release_id = $2 \
             AND (t.recording_id = f.recording_mbid \
               OR (t.medium = coalesce(f.disc_no, 1) AND t.position = f.track_no)) \
             ORDER BY (t.recording_id = f.recording_mbid) DESC NULLS LAST LIMIT 1)) AS composer, \
           f.duration_ms, f.format FROM files f \
         WHERE f.album_id = $1 \
         ORDER BY coalesce(f.disc_no, 1), f.track_no NULLS LAST, f.rel_path",
    )
    .bind(id)
    .bind(&album.release_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(album))
}

#[derive(Serialize, FromRow)]
pub struct ArtistRow {
    id: i64,
    name: String,
    sort_name: String,
    albums: i64,
    mbid: Option<String>,
    /// Their photo, or else a cover of theirs.
    image_id: Option<i64>,
    /// Their photo alone.
    portrait_id: Option<i64>,
    /// A photo may still be on its way.
    pending: bool,
    followed: bool,
    /// Albums were listened to and set aside, and nothing of theirs is kept.
    set_aside: bool,
}

#[derive(Deserialize)]
pub struct ArtistsQuery {
    /// Anything else is the artists with something owned, followed or not. "following" is the
    /// followed ones, owned or added by name, who may have no albums; "unfollowed" is those,
    /// owned or added, who are not followed; "aside" is those set aside; "all" is everyone
    /// known, even from only what was listened to or wanted.
    show: Option<String>,
}

/// Whether an artist is followed: what the person said about them, else not if set aside, else
/// what they usually do. Uses `ar` for the artist, `aside` for the set aside artists and `$1`.
const FOLLOWED: &str = "coalesce((SELECT (u.settings->>'follow')::boolean FROM user_artists u \
       WHERE u.artist_id = ar.id AND u.user_id = $1), \
     CASE WHEN aside.artist_id IS NOT NULL THEN false END, \
     (SELECT (settings->>'follow')::boolean FROM user_settings WHERE user_id = $1), \
     true)";

pub async fn artists(
    user: User,
    State(state): State<AppState>,
    Query(q): Query<ArtistsQuery>,
) -> ApiResult<Json<Vec<ArtistRow>>> {
    let show = q.show.unwrap_or_default();
    // Those with albums here, and with "following" those added by name, who may have none.
    Ok(Json(
        sqlx::query_as(AssertSqlSafe(format!(
            "WITH shelf AS ( \
               SELECT aa.artist_id, cover_for($1, a.id, a.cover_id, m.cover_id) AS cover_id, a.year \
               FROM albums a JOIN album_artists aa ON aa.album_id = a.id \
                 LEFT JOIN album_matches m ON m.album_id = a.id \
               WHERE {MINE} AND {ONE_COPY} AND a.missing_since IS NULL \
               UNION ALL \
               SELECT x.artist_id, g.cover_id, nullif(left(g.first_release_date, 4), '')::integer \
               FROM release_group_state s JOIN mb_release_groups g ON g.id = s.release_group_id \
                 JOIN artist_release_groups x ON x.release_group_id = g.id \
               WHERE s.user_id = $1 AND s.held IS NOT NULL AND {NO_FILES}), \
             owned AS ( \
               SELECT artist_id, count(*) AS n, \
                 (array_agg(cover_id ORDER BY cover_id IS NULL, year DESC NULLS LAST, cover_id))[1] \
                   AS cover_id \
               FROM shelf GROUP BY artist_id) \
             SELECT ar.id, ar.name, ar.sort_name, coalesce(o.n, 0) AS albums, ar.mbid, \
               coalesce(ar.portrait_id, o.cover_id) AS image_id, ar.portrait_id, \
               ar.portrait_checked_at IS NULL AND EXISTS (SELECT 1 FROM jobs j \
                 WHERE j.kind IN ('artist', 'portrait') AND j.ref = ar.id::text) AS pending \
               , {FOLLOWED} AS followed, \
               aside.artist_id IS NOT NULL AS set_aside \
             FROM artists ar LEFT JOIN owned o ON o.artist_id = ar.id \
               LEFT JOIN set_aside_artists aside ON aside.user_id = $1 AND aside.artist_id = ar.id \
             WHERE CASE $2 \
               WHEN 'aside' THEN aside.artist_id IS NOT NULL \
               WHEN 'unfollowed' THEN aside.artist_id IS NULL AND NOT {FOLLOWED} \
                 AND (o.artist_id IS NOT NULL OR EXISTS (SELECT 1 FROM user_artists u \
                   WHERE u.artist_id = ar.id AND u.user_id = $1 AND u.added)) \
               WHEN 'all' THEN o.artist_id IS NOT NULL OR EXISTS (SELECT 1 FROM user_artists u \
                   WHERE u.artist_id = ar.id AND u.user_id = $1) \
                 OR EXISTS (SELECT 1 FROM release_group_state s \
                   JOIN artist_release_groups x ON x.release_group_id = s.release_group_id \
                   WHERE s.user_id = $1 AND x.artist_id = ar.id) \
               WHEN 'following' THEN aside.artist_id IS NULL AND {FOLLOWED} \
                 AND (o.artist_id IS NOT NULL OR EXISTS (SELECT 1 FROM user_artists u \
                   WHERE u.artist_id = ar.id AND u.user_id = $1 AND u.added)) \
               ELSE aside.artist_id IS NULL AND o.artist_id IS NOT NULL END \
             ORDER BY ar.sort_name, ar.id"
        )))
        .bind(user.id)
        .bind(&show)
        .fetch_all(&state.db)
        .await?,
    ))
}

/// A resized copy of a cover, only for people who have an album that uses it.
pub async fn image(
    user: User,
    State(state): State<AppState>,
    Path((id, size)): Path<(i64, u32)>,
) -> ApiResult<impl IntoResponse> {
    if !images::SIZES.contains(&size) {
        return Err(ApiError::NotFound);
    }
    let sha: String = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT i.sha256 FROM images i WHERE i.id = $2 AND (EXISTS \
           (SELECT 1 FROM albums a LEFT JOIN album_matches m ON m.album_id = a.id \
             WHERE (a.cover_id = i.id OR m.cover_id = i.id OR EXISTS (SELECT 1 FROM cover_options o \
               WHERE o.album_id = a.id AND o.image_id = i.id)) AND {MINE}) \
           OR EXISTS (SELECT 1 FROM mb_release_groups g WHERE g.cover_id = i.id) \
           OR EXISTS (SELECT 1 FROM artists ar WHERE ar.portrait_id = i.id AND (EXISTS \
             (SELECT 1 FROM user_artists u WHERE u.artist_id = ar.id AND u.user_id = $1) \
             OR EXISTS (SELECT 1 FROM album_artists aa JOIN albums a ON a.id = aa.album_id \
               WHERE aa.artist_id = ar.id AND {MINE}))))"
    )))
    .bind(user.id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    let bytes = tokio::fs::read(images::file_path(&state.cfg.cache_dir, &sha, size))
        .await
        .map_err(|_| ApiError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable",
            ),
        ],
        bytes,
    ))
}
