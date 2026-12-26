//! New releases, the wishlist, artist pages and everything a person records about them.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, types::Json as Stored};

use crate::{
    AppState,
    auth::User,
    discovery::{Overrides, Prefs, full_date},
    error::{ApiError, ApiResult},
    mb,
    stores::{self, Buy},
};

type Empty = ApiResult<Json<serde_json::Value>>;

fn done() -> Empty {
    Ok(Json(serde_json::json!({})))
}

/// Every release group with what one person knows and has said about it.
/// `$2` narrows to an artist, `$3` to one group, `$4` picks "new", "wishlist" or "all".
const RELEASES: &str = "\
WITH mine AS (SELECT library_id FROM library_members WHERE user_id = $1), \
own AS ( \
  SELECT DISTINCT ON (m.release_group_id) m.release_group_id, a.id AS album_id, \
         cover_for($1, a.id, a.cover_id, m.cover_id) AS cover_id, \
         coalesce(m.track_count < r.track_count, false) AS partial \
  FROM albums a JOIN album_matches m ON m.album_id = a.id \
    LEFT JOIN mb_releases r ON r.id = m.release_id \
  WHERE a.library_id IN (SELECT library_id FROM mine) AND a.missing_since IS NULL \
    AND m.release_group_id IS NOT NULL \
  ORDER BY m.release_group_id, m.track_count DESC, a.id), \
pairs AS ( \
  SELECT artist_id, release_group_id FROM artist_release_groups \
  UNION SELECT aa.artist_id, own.release_group_id FROM own \
    JOIN album_artists aa ON aa.album_id = own.album_id), \
unheard AS (SELECT id FROM statuses WHERE user_id = $1 AND builtin = 'unlistened') \
SELECT DISTINCT ON (g.id) g.id, g.title, g.primary_type, g.secondary_types, \
       g.first_release_date AS date, g.cover_id AS archive_cover, \
       g.cover_checked_at IS NOT NULL AS cover_checked, \
       ar.id AS artist_id, coalesce(ar.name, g.artist_credit) AS artist, \
       coalesce(ar.sort_name, g.artist_credit) AS artist_sort, \
       ua.since, coalesce(ua.backlog, false) AS backlog, ua.settings AS artist_settings, own.album_id, own.cover_id AS album_cover, \
       coalesce(own.partial, false) AS partial, s.status_id, \
       coalesce(s.wishlisted, false) AS wishlisted, s.held, s.upgrades, \
       coalesce(s.untracked, false) AS untracked, coalesce(s.set_aside, false) AS set_aside, \
       sa.artist_id IS NOT NULL AS artist_aside \
FROM mb_release_groups g \
  LEFT JOIN pairs p ON p.release_group_id = g.id \
  LEFT JOIN artists ar ON ar.id = p.artist_id \
  LEFT JOIN user_artists ua ON ua.user_id = $1 AND ua.artist_id = ar.id \
  LEFT JOIN set_aside_artists sa ON sa.user_id = $1 AND sa.artist_id = ar.id \
  LEFT JOIN own ON own.release_group_id = g.id \
  LEFT JOIN release_group_state s ON s.user_id = $1 AND s.release_group_id = g.id \
WHERE ($2::bigint IS NULL OR p.artist_id = $2) \
  AND ($3::text IS NULL OR g.id = $3) \
  AND CASE $4 \
        WHEN 'wishlist' THEN coalesce(s.wishlisted, false) \
        WHEN 'new' THEN s.status_id IN (SELECT id FROM unheard) OR ua.backlog OR (ua.since IS NOT NULL \
          AND g.first_release_date IS NOT NULL \
          AND g.first_release_date || substr('-01-01', greatest(length(g.first_release_date) - 3, 1)) \
              >= ua.since::text) \
        ELSE true END \
ORDER BY g.id, CASE ua.settings->>'follow' WHEN 'true' THEN 0 WHEN 'false' THEN 2 ELSE 1 END, \
         ua.backlog DESC NULLS LAST, ua.since NULLS LAST, ar.id";

#[derive(FromRow)]
struct Row {
    id: String,
    title: String,
    primary_type: Option<String>,
    secondary_types: Vec<String>,
    date: Option<String>,
    archive_cover: Option<i64>,
    cover_checked: bool,
    artist_id: Option<i64>,
    artist: String,
    artist_sort: String,
    since: Option<NaiveDate>,
    backlog: bool,
    artist_settings: Option<Stored<Overrides>>,
    album_id: Option<i64>,
    album_cover: Option<i64>,
    partial: bool,
    status_id: Option<i64>,
    wishlisted: bool,
    held: Option<String>,
    upgrades: Option<bool>,
    untracked: bool,
    set_aside: bool,
    artist_aside: bool,
}

#[derive(Serialize)]
pub struct Release {
    id: String,
    title: String,
    primary_type: Option<String>,
    secondary_types: Vec<String>,
    date: Option<String>,
    artist_id: Option<i64>,
    artist: String,
    /// What the artist is filed under, for sorting.
    artist_sort: String,
    cover_id: Option<i64>,
    cover_pending: bool,
    /// The album in this person's collection, if they have it.
    album_id: Option<i64>,
    partial: bool,
    status_id: Option<i64>,
    wishlisted: bool,
    /// Released since the artist was first tracked.
    new: bool,
    /// Older than that, but the person asked for everything by this artist.
    #[serde(skip)]
    backlog: bool,
    upcoming: bool,
    /// Whether this person's settings ask for releases of this kind. Owned ones always count.
    wanted: bool,
    /// The status was set by the person rather than worked out.
    #[serde(skip)]
    chosen: bool,
    /// The person stopped tracking it, which holds against their settings.
    #[serde(skip)]
    untracked: bool,
    /// Listened to and decided against. Never so for something they own.
    set_aside: bool,
    /// Owned on vinyl, CD or otherwise, as the person has said.
    held: Option<String>,
    /// Whether upgrades are suggested for this one.
    suggest: bool,
    /// Where to buy it, filled in where that is asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buy: Vec<Buy>,
    /// When it was last put on the wishlist, filled in for that list.
    #[serde(skip_serializing_if = "Option::is_none")]
    wished_at: Option<DateTime<Utc>>,
}

struct Person {
    prefs: Prefs,
    unlistened: i64,
    listened: i64,
    today: String,
}

async fn person(state: &AppState, user_id: i64) -> ApiResult<Person> {
    let stored: Option<Stored<Overrides>> =
        sqlx::query_scalar("SELECT settings FROM user_settings WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await?;
    let builtins: Vec<(String, i64)> = sqlx::query_as(
        "SELECT builtin, id FROM statuses WHERE user_id = $1 AND builtin IS NOT NULL",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await?;
    let builtins: HashMap<String, i64> = builtins.into_iter().collect();
    let today: NaiveDate = sqlx::query_scalar("SELECT current_date")
        .fetch_one(&state.db)
        .await?;
    Ok(Person {
        prefs: Prefs::default().with(&stored.map(|s| s.0).unwrap_or_default()),
        unlistened: builtins.get("unlistened").copied().unwrap_or(0),
        listened: builtins.get("listened").copied().unwrap_or(0),
        today: today.to_string(),
    })
}

/// Works out status, novelty and whether it is wanted, from a row and the person's settings.
fn release(person: &Person, row: Row) -> (Release, Prefs) {
    let mut settings = row.artist_settings.map(|s| s.0).unwrap_or_default();
    // An artist set aside is not followed, unless the person has said otherwise.
    if row.artist_aside && settings.follow.is_none() {
        settings.follow = Some(false);
    }
    let prefs = person.prefs.with(&settings);
    let date = row.date.as_deref().map(full_date);
    let new = matches!((&date, row.since), (Some(d), Some(s)) if *d >= s.to_string());
    let upcoming = date.as_ref().is_some_and(|d| *d > person.today);
    // Owned in any form, so listened to unless the person says otherwise.
    let owned = row.album_id.is_some() || row.held.is_some();
    let status_id = row.status_id.or(if owned {
        Some(person.listened)
    } else if !row.untracked && (new || row.backlog) && prefs.follow && prefs.notify {
        Some(person.unlistened)
    } else {
        None
    });
    let wanted = owned || prefs.shows(row.primary_type.as_deref(), &row.secondary_types);
    let cover_id = row.album_cover.or(row.archive_cover);
    let release = Release {
        id: row.id,
        title: row.title,
        primary_type: row.primary_type,
        secondary_types: row.secondary_types,
        date: row.date,
        artist_id: row.artist_id,
        artist: row.artist,
        artist_sort: row.artist_sort,
        cover_id,
        cover_pending: cover_id.is_none() && !row.cover_checked,
        album_id: row.album_id,
        partial: row.partial,
        status_id,
        wishlisted: row.wishlisted,
        new,
        backlog: row.backlog,
        upcoming,
        wanted,
        chosen: row.status_id.is_some(),
        untracked: row.untracked,
        suggest: row.upgrades.unwrap_or(prefs.upgrades),
        set_aside: row.set_aside && !owned,
        held: row.held,
        buy: Vec::new(),
        wished_at: None,
    };
    (release, prefs)
}

async fn releases(
    state: &AppState,
    user_id: i64,
    person: &Person,
    artist: Option<i64>,
    group: Option<&str>,
    mode: &str,
) -> ApiResult<Vec<(Release, Prefs)>> {
    let rows: Vec<Row> = sqlx::query_as(RELEASES)
        .bind(user_id)
        .bind(artist)
        .bind(group)
        .bind(mode)
        .fetch_all(&state.db)
        .await?;
    Ok(rows.into_iter().map(|r| release(person, r)).collect())
}

/// Fetches the covers about to be shown, and tells the browser to look again.
async fn want_covers(state: &AppState, list: &mut [Release]) -> ApiResult<()> {
    if state.mb.is_none() {
        for r in list.iter_mut() {
            r.cover_pending = false;
        }
        return Ok(());
    }
    let ids: Vec<String> = list
        .iter()
        .filter(|r| r.cover_pending)
        .map(|r| r.id.clone())
        .collect();
    mb::want_covers(state, &ids).await?;
    Ok(())
}

/// Releases that are out and worth telling this person about.
pub(crate) async fn announceable(state: &AppState, user_id: i64) -> ApiResult<Vec<String>> {
    let person = person(state, user_id).await?;
    let found = releases(state, user_id, &person, None, None, "new").await?;
    Ok(found
        .into_iter()
        .filter(|(r, prefs)| {
            r.new
                && !r.upcoming
                && r.album_id.is_none()
                && r.held.is_none()
                && r.wanted
                && !r.untracked
                && prefs.follow
                && prefs.notify
                // Not if they have already said something about it.
                && (!r.chosen || r.status_id == Some(person.unlistened))
        })
        .map(|(r, _)| r.id)
        .collect())
}

/// Newest first, undated last.
fn newest_first(list: &mut [Release]) {
    list.sort_by(|a, b| {
        let key = |r: &Release| r.date.as_deref().map(full_date).unwrap_or_default();
        key(b).cmp(&key(a)).then_with(|| a.title.cmp(&b.title))
    });
}

#[derive(Serialize)]
pub struct New {
    releases: Vec<Release>,
    upcoming: Vec<Release>,
}

/// Unheard releases from followed artists, and those still to come.
pub async fn new_releases(user: User, State(state): State<AppState>) -> ApiResult<Json<New>> {
    let person = person(&state, user.id).await?;
    let mut out = New {
        releases: Vec::new(),
        upcoming: Vec::new(),
    };
    for (r, prefs) in releases(&state, user.id, &person, None, None, "new").await? {
        let unheard = r.status_id == Some(person.unlistened);
        let fresh =
            (r.new || r.backlog) && r.wanted && !r.untracked && prefs.follow && prefs.notify;
        if r.upcoming {
            if fresh {
                out.upcoming.push(r);
            }
            // Something a person marked unlistened stays listed whatever the settings say.
        } else if unheard && (r.chosen || fresh) {
            out.releases.push(r);
        }
    }
    newest_first(&mut out.releases);
    newest_first(&mut out.upcoming);
    out.upcoming.reverse();
    out.releases.truncate(300);
    add_buy_links(&state, &mut out.releases).await?;
    add_buy_links(&state, &mut out.upcoming).await?;
    want_covers(&state, &mut out.releases).await?;
    want_covers(&state, &mut out.upcoming).await?;
    Ok(Json(out))
}

/// Store links for a release: MusicBrainz's own where it has them, else a search.
async fn add_buy_links(state: &AppState, list: &mut [Release]) -> ApiResult<()> {
    for r in list {
        let release: Vec<String> = sqlx::query_scalar(
            "SELECT jsonb_array_elements_text(links) FROM mb_releases WHERE release_group_id = $1",
        )
        .bind(&r.id)
        .fetch_all(&state.db)
        .await?;
        let artist: Vec<String> = sqlx::query_scalar(
            "SELECT l->>'url' FROM artists a, jsonb_array_elements(a.links) l WHERE a.id = $1",
        )
        .bind(r.artist_id)
        .fetch_all(&state.db)
        .await?;
        r.buy = stores::links(&release, &artist, &r.artist, &r.title);
    }
    Ok(())
}

async fn listed(state: &AppState, user_id: i64, mode: &str) -> ApiResult<Vec<Release>> {
    let person = person(state, user_id).await?;
    let mut list: Vec<Release> = releases(state, user_id, &person, None, None, mode)
        .await?
        .into_iter()
        .map(|(r, _)| r)
        .collect();
    list.sort_by(|a, b| (&a.artist, &a.date).cmp(&(&b.artist, &b.date)));
    want_covers(state, &mut list).await?;
    Ok(list)
}

pub async fn wishlist(user: User, State(state): State<AppState>) -> ApiResult<Json<Vec<Release>>> {
    let mut list = listed(&state, user.id, "wishlist").await?;
    add_buy_links(&state, &mut list).await?;
    // Every addition is in the history, so the latest one says when.
    let added: Vec<(String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT release_group_id, max(at) FROM state_events \
         WHERE user_id = $1 AND what LIKE '%Added to wishlist%' GROUP BY release_group_id",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    let added: HashMap<String, DateTime<Utc>> = added.into_iter().collect();
    for release in &mut list {
        release.wished_at = added.get(&release.id).copied();
    }
    Ok(Json(list))
}

/// An official edition with more tracks than a person has.
#[derive(Serialize)]
pub struct Upgrade {
    release_id: String,
    title: String,
    date: Option<String>,
    country: Option<String>,
    format: Option<String>,
    disambiguation: Option<String>,
    /// How many more tracks it has than the person's copy.
    more: i64,
    /// The tracks that are new to the person.
    tracks: Vec<NewTrack>,
}

#[derive(Serialize, PartialEq, Eq, Hash, Clone)]
pub struct NewTrack {
    title: String,
    /// What kind of version it is, such as "live", where MusicBrainz says and the title does not.
    note: Option<String>,
}

/// Whether a title already says what a note does, in brackets or after a dash.
fn says(title: &str, note: &str) -> bool {
    let title = title.to_lowercase();
    let note = note.to_lowercase();
    let word = note.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty());
    let from = title.find(['(', '[']).or_else(|| title.find(" - "));
    matches!((from, word), (Some(from), Some(word)) if title[from..].contains(word))
}

#[derive(FromRow)]
struct Extra {
    group_id: String,
    release_id: String,
    title: String,
    date: Option<String>,
    country: Option<String>,
    format: Option<String>,
    disambiguation: Option<String>,
    more: i64,
    tracks: Vec<String>,
    /// One for each track, empty where there is none.
    notes: Vec<String>,
}

/// A track title reduced to its letters and digits, without a "(Remastered)" style note, so a
/// remaster's "Song (Remastered)" is the same name as "Song".
macro_rules! track_name {
    ($col:literal) => {
        concat!(
            "regexp_replace(regexp_replace(lower(",
            $col,
            "), '[[:space:]]*([(]|[[])[^])]*remaster[^])]*([)]|[]])\
             |[[:space:]]+-[[:space:]]+[^-]*remaster.*$', '', 'g'), '[^[:alnum:]]+', '', 'g')"
        )
    };
}

/// An edition is an upgrade when it has more tracks than the person's own copy: whichever is
/// larger of their files and the release they matched. Which of its tracks are new is worked out
/// apart, as a list to show: a track is new when nothing owned is that recording, and the edition
/// has more tracks of its name than the person does, remaster notes ignored. The files are asked
/// as well as the matched release, because they often carry different recording IDs.
const EXTRAS: &str = concat!("\
WITH own AS ( \
  SELECT a.id AS album_id, m.release_group_id AS group_id, m.release_id \
  FROM albums a JOIN album_matches m ON m.album_id = a.id \
  WHERE a.library_id IN (SELECT library_id FROM library_members WHERE user_id = $1) \
    AND a.missing_since IS NULL AND m.release_group_id IS NOT NULL \
    AND ($2::text IS NULL OR m.release_group_id = $2)), \
owned AS ( \
  SELECT group_id, max(greatest( \
    (SELECT count(*) FROM files f WHERE f.album_id = own.album_id AND NOT (f.video AND f.is_extra)), \
    (SELECT count(*) FROM mb_tracks t WHERE t.release_id = own.release_id))) AS n \
  FROM own GROUP BY group_id), \
mine AS ( \
  SELECT own.group_id, own.album_id, 'files' AS source, f.recording_mbid AS recording_id, f.title \
  FROM own JOIN files f ON f.album_id = own.album_id AND NOT (f.video AND f.is_extra) \
  UNION ALL \
  SELECT own.group_id, own.album_id, 'release', t.recording_id, t.title \
  FROM own JOIN mb_tracks t ON t.release_id = own.release_id), \
have AS (SELECT DISTINCT group_id, recording_id FROM mine WHERE recording_id IS NOT NULL), \
named AS ( \
  SELECT group_id, name, max(n) AS n FROM ( \
    SELECT group_id, ", track_name!("title"), " AS name, count(*) AS n \
    FROM mine WHERE title IS NOT NULL GROUP BY group_id, album_id, source, 2) c \
  GROUP BY group_id, name), \
listed AS ( \
  SELECT r.release_group_id AS group_id, r.id AS release_id, r.title, r.date, r.country, \
         r.format, r.disambiguation, t.medium, t.position, t.recording_id, t.title AS track, \
         btrim(regexp_replace(btrim(regexp_replace(coalesce(t.note, ''), \
           ',?[[:space:]]*\\m(19|20)[0-9][0-9](-[0-9][0-9]){0,2}\\M', '', 'g'), ' ,:;-–'), \
           '[,:].*$', ''), ' ;-–') AS note, \
         ", track_name!("t.title"), " AS name, \
         h.recording_id IS NOT NULL AS had, \
         count(*) OVER (PARTITION BY r.id) AS total \
  FROM mb_releases r JOIN mb_tracks t ON t.release_id = r.id \
    LEFT JOIN have h ON h.group_id = r.release_group_id AND h.recording_id = t.recording_id \
  WHERE r.release_group_id IN (SELECT group_id FROM own) AND r.status = 'Official'), \
ranked AS ( \
  SELECT listed.*, row_number() OVER ( \
    PARTITION BY release_id, name ORDER BY had DESC, medium, position) AS nth \
  FROM listed) \
SELECT x.group_id, x.release_id, x.title, x.date, x.country, x.format, x.disambiguation, \
       x.total - o.n AS more, \
       coalesce(array_agg(x.track ORDER BY x.medium, x.position) \
         FILTER (WHERE NOT x.had AND x.nth > coalesce(n.n, 0)), ARRAY[]::text[]) AS tracks, \
       coalesce(array_agg(x.note ORDER BY x.medium, x.position) \
         FILTER (WHERE NOT x.had AND x.nth > coalesce(n.n, 0)), ARRAY[]::text[]) AS notes \
FROM ranked x JOIN owned o ON o.group_id = x.group_id \
  LEFT JOIN named n ON n.group_id = x.group_id AND n.name = x.name \
WHERE x.total > o.n \
GROUP BY x.group_id, x.release_id, x.title, x.date, x.country, x.format, x.disambiguation, \
         x.total, o.n \
ORDER BY x.group_id, more DESC, x.date NULLS LAST, x.release_id");

/// Upgrades by release group, the edition that adds most first.
async fn upgrades(
    state: &AppState,
    user_id: i64,
    group: Option<&str>,
) -> ApiResult<HashMap<String, Vec<Upgrade>>> {
    let rows: Vec<Extra> = sqlx::query_as(EXTRAS)
        .bind(user_id)
        .bind(group)
        .fetch_all(&state.db)
        .await?;
    let mut out: HashMap<String, Vec<Upgrade>> = HashMap::new();
    let mut seen = HashSet::new();
    for row in rows {
        let tracks: Vec<NewTrack> = row
            .tracks
            .into_iter()
            .zip(row.notes)
            .map(|(title, note)| NewTrack {
                note: Some(note).filter(|n| !n.is_empty() && !says(&title, n)),
                title,
            })
            .collect();
        let list = out.entry(row.group_id.clone()).or_default();
        // Editions that add the same tracks are one suggestion.
        if seen.insert((row.group_id, row.more, tracks.clone())) {
            list.push(Upgrade {
                release_id: row.release_id,
                title: row.title,
                date: row.date,
                country: row.country,
                format: row.format,
                disambiguation: row.disambiguation,
                more: row.more,
                tracks,
            });
        }
    }
    Ok(out)
}

#[derive(Serialize)]
pub struct Upgradable {
    #[serde(flatten)]
    release: Release,
    /// The fuller editions, the one that adds most first.
    editions: Vec<Upgrade>,
}

/// Everything owned that has a fuller edition, where upgrades are suggested.
pub async fn upgradable(
    user: User,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<Upgradable>>> {
    let mut found = upgrades(&state, user.id, None).await?;
    let person = person(&state, user.id).await?;
    let mut list: Vec<Release> = releases(&state, user.id, &person, None, None, "all")
        .await?
        .into_iter()
        .map(|(r, _)| r)
        .filter(|r| r.suggest && found.contains_key(&r.id))
        .collect();
    add_buy_links(&state, &mut list).await?;
    let mut list: Vec<Upgradable> = list
        .into_iter()
        .map(|release| Upgradable {
            editions: found.remove(&release.id).unwrap_or_default(),
            release,
        })
        .collect();
    let gain = |u: &Upgradable| u.editions.first().map_or(0, |e| e.more);
    list.sort_by(|a, b| {
        gain(b).cmp(&gain(a)).then_with(|| {
            (&a.release.artist, &a.release.date).cmp(&(&b.release.artist, &b.release.date))
        })
    });
    Ok(Json(list))
}

#[derive(Serialize, FromRow)]
struct Event {
    at: DateTime<Utc>,
    what: String,
    note: Option<String>,
}

#[derive(Serialize)]
pub struct Detail {
    release: Release,
    history: Vec<Event>,
    upgrades: Vec<Upgrade>,
    /// From MusicBrainz, for a release that is not in the collection.
    tracks: Vec<EditionTrack>,
    /// The editions, and so the tracks, have yet to be fetched.
    tracks_pending: bool,
}

#[derive(Serialize, FromRow)]
struct EditionTrack {
    disc_no: i32,
    track_no: i32,
    title: String,
    composer: Option<String>,
    duration_ms: Option<i64>,
}

/// The tracks of one edition: an official one before any other, then the first released.
const EDITION_TRACKS: &str = "\
SELECT medium AS disc_no, position AS track_no, title, composers AS composer, \
       length_ms AS duration_ms \
FROM mb_tracks WHERE release_id = ( \
  SELECT r.id FROM mb_releases r \
  WHERE r.release_group_id = $1 AND EXISTS (SELECT 1 FROM mb_tracks t WHERE t.release_id = r.id) \
  ORDER BY (r.status = 'Official') DESC NULLS LAST, r.date NULLS LAST, r.track_count, r.id LIMIT 1) \
ORDER BY medium, position";

pub async fn release_group(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Detail>> {
    let person = person(&state, user.id).await?;
    let (release, _) = releases(&state, user.id, &person, None, Some(&id), "all")
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    let history = sqlx::query_as(
        "SELECT at, what, note FROM state_events \
         WHERE user_id = $1 AND release_group_id = $2 ORDER BY id DESC LIMIT 100",
    )
    .bind(user.id)
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let upgrades = if release.suggest {
        upgrades(&state, user.id, Some(&id))
            .await?
            .remove(&id)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut list = [release];
    want_covers(&state, &mut list).await?;
    // Store links come with the editions, which are otherwise only fetched for albums owned.
    mb::want_editions(&state, &id).await?;
    add_buy_links(&state, &mut list).await?;
    let [release] = list;
    let (mut tracks, mut tracks_pending) = (Vec::new(), false);
    if release.album_id.is_none() {
        tracks = sqlx::query_as(EDITION_TRACKS)
            .bind(&id)
            .fetch_all(&state.db)
            .await?;
        tracks_pending = tracks.is_empty()
            && state.mb.is_some()
            && sqlx::query_scalar(
                "SELECT editions_fetched_at IS NULL FROM mb_release_groups WHERE id = $1",
            )
            .bind(&id)
            .fetch_one(&state.db)
            .await?;
    }
    Ok(Json(Detail {
        release,
        history,
        upgrades,
        tracks,
        tracks_pending,
    }))
}

#[derive(Deserialize)]
pub struct Change {
    status_id: Option<i64>,
    /// False to stop tracking it. Giving it a status is what tracks it.
    tracked: Option<bool>,
    wishlisted: Option<bool>,
    /// Listened to, and not wanted. Goes with a listened status, and off the wishlist.
    set_aside: Option<bool>,
    note: Option<String>,
    /// "digital", "vinyl", "cd", "cassette", "other", or empty for only what the libraries hold.
    held: Option<String>,
    upgrades: Option<bool>,
}

/// Records a status change, a wishlist change or a note, each with its time.
pub async fn set_state(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(change): Json<Change>,
) -> Empty {
    let note = change
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if note.is_some_and(|n| n.chars().count() > 2000) {
        return Err(ApiError::BadRequest(
            "Keep the note under 2000 characters.".into(),
        ));
    }
    let person = person(&state, user.id).await?;
    let (release, _) = releases(&state, user.id, &person, None, Some(&id), "all")
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    if change.tracked == Some(false) && (release.album_id.is_some() || release.held.is_some()) {
        return Err(ApiError::BadRequest(
            "Something in your collection cannot be removed from New.".into(),
        ));
    }

    let mut tx = state.db.begin().await?;
    sqlx::query(
        "INSERT INTO release_group_state (user_id, release_group_id) VALUES ($1, $2) \
         ON CONFLICT DO NOTHING",
    )
    .bind(user.id)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    let mut said = Vec::new();
    if change.tracked == Some(false) {
        sqlx::query(
            "UPDATE release_group_state SET status_id = NULL, untracked = true, set_aside = false \
             WHERE user_id = $1 AND release_group_id = $2",
        )
        .bind(user.id)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
        said.push("Stopped tracking".to_string());
    }
    if let Some(status) = change.status_id {
        let name: String =
            sqlx::query_scalar("SELECT name FROM statuses WHERE id = $1 AND user_id = $2")
                .bind(status)
                .bind(user.id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(ApiError::NotFound)?;
        sqlx::query(
            "UPDATE release_group_state SET status_id = $3, untracked = false, \
               set_aside = set_aside AND $3 = $4 \
             WHERE user_id = $1 AND release_group_id = $2",
        )
        .bind(user.id)
        .bind(&id)
        .bind(status)
        .bind(person.listened)
        .execute(&mut *tx)
        .await?;
        said.push(format!("Marked {name}"));
    }
    if let Some(wished) = change.wishlisted {
        sqlx::query(
            "UPDATE release_group_state SET wishlisted = $3, wished_owned = $4, \
               set_aside = set_aside AND NOT $3 \
             WHERE user_id = $1 AND release_group_id = $2",
        )
        .bind(user.id)
        .bind(&id)
        .bind(wished)
        .bind(wished && (release.album_id.is_some() || release.held.is_some()))
        .execute(&mut *tx)
        .await?;
        said.push(
            if wished {
                "Added to wishlist"
            } else {
                "Removed from wishlist"
            }
            .to_string(),
        );
    }
    let owned_after = match change.held.as_deref() {
        Some(held) => !held.is_empty(),
        None => release.held.is_some(),
    } || release.album_id.is_some();
    if let Some(aside) = change.set_aside {
        if aside && owned_after {
            return Err(ApiError::BadRequest(
                "Something in your collection cannot be set aside.".into(),
            ));
        }
        let heard: bool = sqlx::query_scalar(
            "SELECT status_id IS NOT DISTINCT FROM $3 FROM release_group_state \
             WHERE user_id = $1 AND release_group_id = $2",
        )
        .bind(user.id)
        .bind(&id)
        .bind(person.listened)
        .fetch_one(&mut *tx)
        .await?;
        if aside && !heard {
            return Err(ApiError::BadRequest(
                "Listen to it before setting it aside.".into(),
            ));
        }
        sqlx::query(
            "UPDATE release_group_state SET set_aside = $3, \
               wishlisted = wishlisted AND NOT $3 \
             WHERE user_id = $1 AND release_group_id = $2",
        )
        .bind(user.id)
        .bind(&id)
        .bind(aside)
        .execute(&mut *tx)
        .await?;
        said.push(
            if aside {
                "Set aside"
            } else {
                "No longer set aside"
            }
            .to_string(),
        );
    }
    if let Some(held) = &change.held {
        let held = match held.as_str() {
            "" => None,
            "digital" | "vinyl" | "cd" | "cassette" | "other" => Some(held.as_str()),
            _ => {
                return Err(ApiError::BadRequest(
                    "Choose digital, vinyl, CD, cassette or other.".into(),
                ));
            }
        };
        // Getting it takes it off the wishlist, unless it was wished for while already owned.
        sqlx::query(
            "UPDATE release_group_state SET held = $3, \
               set_aside = set_aside AND $3::text IS NULL, \
               wishlisted = wishlisted AND ($3::text IS NULL OR wished_owned) \
             WHERE user_id = $1 AND release_group_id = $2",
        )
        .bind(user.id)
        .bind(&id)
        .bind(held)
        .execute(&mut *tx)
        .await?;
        said.push(match held {
            Some("cd") => "Owned on CD".to_string(),
            Some("digital") => "Owned digitally".to_string(),
            Some("other") => "Owned in another form".to_string(),
            Some(kind) => format!("Owned on {kind}"),
            None if release.album_id.is_some() => "Owned digitally".to_string(),
            None => "Marked not owned".to_string(),
        });
    }
    if let Some(on) = change.upgrades {
        sqlx::query(
            "UPDATE release_group_state SET upgrades = $3 \
             WHERE user_id = $1 AND release_group_id = $2",
        )
        .bind(user.id)
        .bind(&id)
        .bind(on)
        .execute(&mut *tx)
        .await?;
    }
    // Listening to what you do not own ends with a decision: want it, or set it aside.
    if change.status_id == Some(person.listened) && person.listened != 0 && !owned_after {
        let decided: bool = sqlx::query_scalar(
            "SELECT wishlisted OR set_aside FROM release_group_state \
             WHERE user_id = $1 AND release_group_id = $2",
        )
        .bind(user.id)
        .bind(&id)
        .fetch_one(&mut *tx)
        .await?;
        if !decided {
            return Err(ApiError::BadRequest(
                "Choose whether to add it to your wishlist or set it aside.".into(),
            ));
        }
    }
    if said.is_empty() && note.is_some() {
        said.push("Note".to_string());
    }
    if !said.is_empty() {
        sqlx::query(
            "INSERT INTO state_events (user_id, release_group_id, what, note) \
             VALUES ($1, $2, $3, $4)",
        )
        .bind(user.id)
        .bind(&id)
        .bind(said.join(". "))
        .bind(note)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    // It now shows in the collection, so fetch its cover if that is still to be done.
    if change.held.as_deref().is_some_and(|h| !h.is_empty()) && state.mb.is_some() {
        mb::want_covers(&state, std::slice::from_ref(&id)).await?;
    }
    if change.wishlisted == Some(true) {
        mb::want_editions(&state, &id).await?;
    }
    done()
}

#[derive(Serialize, FromRow)]
pub struct Status {
    id: i64,
    name: String,
    builtin: Option<String>,
}

pub async fn statuses(user: User, State(state): State<AppState>) -> ApiResult<Json<Vec<Status>>> {
    Ok(Json(
        sqlx::query_as("SELECT id, name, builtin FROM statuses WHERE user_id = $1 ORDER BY id")
            .bind(user.id)
            .fetch_all(&state.db)
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct NewStatus {
    name: String,
}

pub async fn add_status(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<NewStatus>,
) -> Empty {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(ApiError::BadRequest(
            "Give the status a name of up to 40 characters.".into(),
        ));
    }
    let added = sqlx::query(
        "INSERT INTO statuses (user_id, name) SELECT $1, $2 \
         WHERE (SELECT count(*) FROM statuses WHERE user_id = $1) < 30 ON CONFLICT DO NOTHING",
    )
    .bind(user.id)
    .bind(name)
    .execute(&state.db)
    .await?;
    if added.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "You already have that status, or too many of them.".into(),
        ));
    }
    done()
}

/// Albums with a removed status go back to whatever they would be without one.
pub async fn remove_status(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Empty {
    let removed =
        sqlx::query("DELETE FROM statuses WHERE id = $1 AND user_id = $2 AND builtin IS NULL")
            .bind(id)
            .bind(user.id)
            .execute(&state.db)
            .await?;
    if removed.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    done()
}

pub async fn preferences(user: User, State(state): State<AppState>) -> ApiResult<Json<Prefs>> {
    Ok(Json(person(&state, user.id).await?.prefs))
}

pub async fn save_preferences(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<Overrides>,
) -> Empty {
    sqlx::query(
        "INSERT INTO user_settings (user_id, settings) VALUES ($1, $2) \
         ON CONFLICT (user_id) DO UPDATE SET settings = excluded.settings",
    )
    .bind(user.id)
    .bind(Stored(body.tidy()))
    .execute(&state.db)
    .await?;
    done()
}

#[derive(Serialize, Deserialize)]
struct Link {
    #[serde(rename = "type")]
    kind: String,
    url: String,
}

#[derive(Serialize, FromRow)]
struct About {
    id: i64,
    name: String,
    mbid: Option<String>,
    kind: Option<String>,
    country: Option<String>,
    began: Option<String>,
    ended: Option<String>,
    disbanded: bool,
    links: Stored<Vec<Link>>,
    fetched_at: Option<DateTime<Utc>>,
    release_count: Option<i32>,
    /// Whether the releases are still being fetched from MusicBrainz, and not all are here yet.
    fetching: bool,
    /// Whether this artist's details are being read again right now, at somebody's asking.
    refreshing: bool,
    /// False for "Various Artists", which cannot be followed.
    tracked: bool,
    /// Added by name, rather than only found in a library.
    added: bool,
    /// Set aside: albums were listened to and set aside, and nothing is kept.
    set_aside: bool,
    portrait_id: Option<i64>,
    portrait_credit: Option<String>,
    portrait_page: Option<String>,
    since: NaiveDate,
    #[serde(skip)]
    settings: Stored<Overrides>,
}

/// A name an artist can be shown under, and where it is found.
#[derive(Serialize)]
struct NameOption {
    name: String,
    /// How many of the albums in the collection are tagged with it.
    albums: i64,
    /// What MusicBrainz calls them.
    official: bool,
    /// Another name MusicBrainz lists for them.
    alias: bool,
}

#[derive(Serialize)]
struct Names {
    /// The name somebody chose, if any. Otherwise the name on the newest album is shown.
    choice: Option<String>,
    /// That album: its tagged artist name, title and year.
    latest: Option<(String, String, Option<i32>)>,
    options: Vec<NameOption>,
}

/// The names to choose from: those on albums, newest first, then MusicBrainz's.
async fn names(db: &sqlx::PgPool, id: i64) -> Result<Names, sqlx::Error> {
    let (choice, official, aliases): (Option<String>, Option<String>, Stored<Vec<String>>) =
        sqlx::query_as("SELECT name_choice, mb_name, aliases FROM artists WHERE id = $1")
            .bind(id)
            .fetch_one(db)
            .await?;
    let latest: Option<(String, String, Option<i32>)> = sqlx::query_as(
        "SELECT artist_name, title, year FROM albums \
         WHERE album_artist_id = $1 AND missing_since IS NULL AND artist_name IS NOT NULL \
         ORDER BY year DESC NULLS LAST, added_at DESC, id DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let tagged: Vec<(String, i64)> = sqlx::query_as(
        "SELECT artist_name, count(*) FROM albums \
         WHERE album_artist_id = $1 AND missing_since IS NULL AND artist_name IS NOT NULL \
         GROUP BY artist_name ORDER BY max(year) DESC NULLS LAST, max(added_at) DESC, artist_name",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    let key = crate::scan::albums::name_key;
    let mut options: Vec<NameOption> = Vec::new();
    let mut add = |name: &str, albums: i64| {
        let k = key(name);
        match options.iter_mut().find(|o| key(&o.name) == k) {
            Some(o) => o.albums += albums,
            None => options.push(NameOption {
                name: name.to_string(),
                albums,
                official: official.as_deref().is_some_and(|o| key(o) == k),
                alias: aliases.0.iter().any(|a| key(a) == k),
            }),
        }
    };
    for (name, albums) in &tagged {
        add(name, *albums);
    }
    if let Some(name) = &official {
        add(name, 0);
    }
    for name in &aliases.0 {
        add(name, 0);
    }
    if let Some(name) = &choice {
        add(name, 0);
    }
    Ok(Names {
        choice,
        latest,
        options,
    })
}

#[derive(Serialize)]
pub struct ArtistPage {
    names: Names,
    artist: About,
    /// What applies to this artist, and which of it is particular to them.
    prefs: Prefs,
    overrides: Overrides,
    releases: Vec<Release>,
    /// How many releases not in the collection are listed, newest first.
    limit: usize,
    /// How many more there are, which this many more at a time can bring.
    older: usize,
    page_size: usize,
    /// Where to buy their music.
    buy: Vec<Buy>,
}

/// An artist this person tracks or has albums by. Nobody else's artists can be seen.
async fn about(state: &AppState, user: &User, id: i64) -> ApiResult<About> {
    sqlx::query_as(
        "SELECT a.id, a.name, a.mbid, a.kind, a.country, a.began, a.ended, a.disbanded, a.links, \
                a.fetched_at, a.release_count, \
                (coalesce(a.release_count > (SELECT count(*) FROM artist_release_groups x \
                                             WHERE x.artist_id = a.id), false) \
                 AND EXISTS (SELECT 1 FROM jobs j WHERE j.kind = 'artist' \
                             AND j.ref = a.id::text)) AS fetching, \
                (EXISTS (SELECT 1 FROM jobs j WHERE j.kind = 'artist' AND j.ref = a.id::text \
                         AND j.priority = 0) \
                 OR (a.portrait_checked_at IS NULL AND EXISTS (SELECT 1 FROM jobs j \
                     WHERE j.kind = 'portrait' AND j.ref = a.id::text))) AS refreshing, \
                u.since IS NOT NULL AS tracked, \
                coalesce(u.added, false) AS added, \
                EXISTS (SELECT 1 FROM set_aside_artists sa WHERE sa.user_id = $1 \
                        AND sa.artist_id = a.id) AS set_aside, \
                a.portrait_id, a.portrait_credit, a.portrait_page, \
                coalesce(u.since, current_date) AS since, coalesce(u.settings, '{}') AS settings \
         FROM artists a LEFT JOIN user_artists u ON u.artist_id = a.id AND u.user_id = $1 \
         WHERE a.id = $2 AND (u.artist_id IS NOT NULL OR EXISTS (SELECT 1 FROM album_artists aa \
           JOIN albums al ON al.id = aa.album_id \
           JOIN library_members m ON m.library_id = al.library_id AND m.user_id = $1 \
           WHERE aa.artist_id = a.id) OR EXISTS (SELECT 1 FROM release_group_state s \
           JOIN artist_release_groups x ON x.release_group_id = s.release_group_id \
           WHERE s.user_id = $1 AND x.artist_id = a.id))",
    )
    .bind(user.id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)
}

/// How many of an artist's releases are listed at first, and each time more are asked for.
const PAGE: usize = 50;
/// The most that a search brings back.
const MATCHES: usize = 300;

#[derive(Deserialize)]
pub struct View {
    /// How many releases not in the collection to list, newest first.
    limit: Option<usize>,
    /// Look through all of the artist's releases by title instead.
    #[serde(default)]
    q: String,
}

pub async fn artist(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(view): Query<View>,
) -> ApiResult<Json<ArtistPage>> {
    let artist = about(&state, &user, id).await?;
    let person = person(&state, user.id).await?;
    let all = releases(&state, user.id, &person, Some(id), None, "all")
        .await?
        .into_iter()
        .map(|(r, _)| r);
    let word = view.q.trim().to_string();
    let mut list: Vec<Release> = if word.is_empty() {
        all.filter(|r| r.wanted || r.wishlisted).collect()
    } else {
        let all: Vec<Release> = all.collect();
        let ids: Vec<&str> = all.iter().map(|r| r.id.as_str()).collect();
        let hits: HashSet<String> = sqlx::query_scalar(
            "SELECT id FROM mb_release_groups WHERE id = ANY($1) AND loosely(title, $2)",
        )
        .bind(&ids)
        .bind(&word)
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .collect();
        all.into_iter().filter(|r| hits.contains(&r.id)).collect()
    };
    newest_first(&mut list);
    let limit = view.limit.unwrap_or(PAGE).clamp(PAGE, 5000);
    let mut older = 0;
    if word.is_empty() {
        // Whatever somebody has done something with is listed, however old.
        let mut plain = 0;
        list.retain(|r| {
            let shelf = r.album_id.is_none() && r.held.is_none();
            if !shelf || r.wishlisted || r.status_id.is_some() {
                return true;
            }
            plain += 1;
            if plain > limit {
                older += 1;
            }
            plain <= limit
        });
    } else {
        list.truncate(MATCHES);
    }
    want_covers(&state, &mut list).await?;
    let overrides = artist
        .settings
        .0
        .clone()
        .differing_aside(&person.prefs, artist.set_aside);
    let mut prefs = person.prefs.with(&overrides);
    if artist.set_aside && overrides.follow.is_none() {
        prefs.follow = false;
    }
    let urls: Vec<String> = artist.links.0.iter().map(|l| l.url.clone()).collect();
    let buy = stores::links(&[], &urls, &artist.name, "");
    Ok(Json(ArtistPage {
        names: names(&state.db, id).await?,
        buy,
        prefs,
        overrides,
        artist,
        releases: list,
        limit,
        older,
        page_size: PAGE,
    }))
}

#[derive(Deserialize)]
pub struct NameChoice {
    /// One of the names offered, or nothing for the name on the newest album.
    name: Option<String>,
}

/// Picks the name an artist is shown under. It is the artist's, so everyone sees it.
pub async fn save_artist_name(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<NameChoice>,
) -> Empty {
    about(&state, &user, id).await?;
    if let Some(name) = &body.name {
        let offered = names(&state.db, id).await?;
        if !offered.options.iter().any(|o| o.name == *name) {
            return Err(ApiError::BadRequest(
                "Choose one of the names listed.".into(),
            ));
        }
    }
    sqlx::query("UPDATE artists SET name_choice = $2 WHERE id = $1")
        .bind(id)
        .bind(&body.name)
        .execute(&state.db)
        .await?;
    let mut db = state.db.acquire().await?;
    crate::scan::albums::show_names(&mut db).await?;
    done()
}

pub async fn refresh_artist(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Empty {
    if about(&state, &user, id).await?.mbid.is_none() {
        return Err(ApiError::NotFound);
    }
    mb::refresh_artist(&state, id).await?;
    done()
}

pub async fn save_artist_preferences(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(mut body): Json<Overrides>,
) -> Empty {
    let before = about(&state, &user, id).await?;
    let person = person(&state, user.id).await?;
    // Set aside, an artist is not followed unless the person has said so.
    let follow_of = |o: &Overrides| {
        o.follow
            .unwrap_or(!before.set_aside && person.prefs.follow)
    };
    let followed = follow_of(&before.settings.0);
    let follows = follow_of(&body);
    // Unfollowing switches notifications off with it, and following again brings them back.
    // Not when it is only that the artist is set aside again, and nothing was switched.
    let by_rule = before.set_aside && body.follow.is_none();
    if followed && !follows && !by_rule {
        body.notify = person.prefs.notify.then_some(false);
    } else if !followed && follows && before.settings.0.notify == Some(false) {
        body.notify = None;
    }
    // Following again starts afresh: what came out in between is not news.
    sqlx::query(
        "UPDATE user_artists SET settings = $3, \
           since = CASE WHEN $4 THEN current_date ELSE since END, \
           backlog = backlog AND NOT $4 \
         WHERE user_id = $1 AND artist_id = $2",
    )
    .bind(user.id)
    .bind(id)
    .bind(Stored(
        body.tidy().differing_aside(&person.prefs, before.set_aside),
    ))
    .bind(follows && !followed)
    .execute(&state.db)
    .await?;
    done()
}
