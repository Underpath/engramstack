//! Matching the collection against MusicBrainz, as a queue of jobs that survives restarts.

pub mod client;
pub mod extras;
mod portraits;
pub mod score;
pub mod store;

use std::{collections::HashSet, sync::Arc, time::Duration};

use chrono::Datelike;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, types::Json};

use crate::{AppState, discovery, images};
use client::{Client, FetchError, Release, credit_name};
use score::Local;

/// Lower runs first.
const URGENT: i32 = 0;
const MATCH: i32 = 10;
/// An album whose ID a batch could not settle, to be looked up on its own.
const MATCH_ALONE: i32 = 11;
/// Tracks and credits of an album already matched.
const DETAILS: i32 = 28;
/// How many releases one search can name.
const BATCH: i64 = 100;
/// A cover someone is looking at right now.
const WANTED_COVER: i32 = 5;
const COVER: i32 = 20;
const ARTIST: i32 = 25;
const PORTRAIT: i32 = 22;
const EDITIONS: i32 = 30;
const REFRESH: i32 = 40;
/// Composers can have thousands of release groups. Beyond this many only the newest are kept; the
/// page lists them a few at a time.
const MAX_STORED: usize = 5000;
/// How often a followed artist is looked at again.
const REFRESH_DAYS: i32 = 3;
/// An artist whose newest release is from this many years ago or more is looked at only every
/// `DORMANT_DAYS`, as a new one is unlikely.
const ACTIVE_YEARS: i32 = 5;
const DORMANT_DAYS: i32 = 14;
/// Artists with more release groups than this are refreshed by asking only for what is new.
const LONG_LIST: i32 = 100;
/// How long such an artist goes between reading the whole list, which catches anything the
/// quicker way cannot, such as a release added with an old date.
const FULL_READ_DAYS: i32 = 30;
/// Failures other than "busy" before a job is dropped.
const MAX_ATTEMPTS: i32 = 8;
const MAX_CANDIDATES: usize = 8;

pub const MATCHING: &[&str] = &["match", "artist", "details", "editions"];
pub const COVERS: &[&str] = &["options", "cover", "rgcover", "portrait"];
/// How many editions are asked for a cover, and how many different ones are offered.
const COVER_PROBES: i64 = 24;
const COVER_OPTIONS: usize = 12;

/// An edition offered to a person to choose from.
#[derive(Serialize, Deserialize, Clone)]
pub struct Candidate {
    pub release_id: String,
    pub title: String,
    pub artist: String,
    pub date: Option<String>,
    pub country: Option<String>,
    pub format: Option<String>,
    pub disambiguation: Option<String>,
    pub tracks: i32,
}

impl From<&Release> for Candidate {
    fn from(r: &Release) -> Self {
        let text = |s: &Option<String>| s.as_deref().and_then(crate::scan::tags::clean);
        Self {
            release_id: r.id.clone(),
            title: crate::scan::tags::clean(&r.title).unwrap_or_default(),
            artist: crate::scan::tags::clean(&credit_name(&r.artist_credit)).unwrap_or_default(),
            date: text(&r.date),
            country: text(&r.country),
            format: text(&r.format()),
            disambiguation: text(&r.disambiguation),
            tracks: r.track_count(),
        }
    }
}

/// Puts new and changed albums into the queue.
pub async fn enqueue_new(db: &PgPool) -> Result<(), sqlx::Error> {
    const COUNTS: &str = "SELECT a.id, count(f.id)::integer AS n FROM albums a \
        JOIN files f ON f.album_id = a.id AND NOT f.is_extra WHERE a.missing_since IS NULL GROUP BY a.id";
    let mut tx = db.begin().await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO album_matches (album_id, track_count) SELECT id, n FROM ({COUNTS}) c \
         ON CONFLICT (album_id) DO NOTHING"
    )))
    .execute(&mut *tx)
    .await?;
    // Those whose songs need sorting into tracks and extras, for new or changed files.
    let unsorted: Vec<i64> = sqlx::query_scalar(
        "SELECT m.album_id FROM album_matches m WHERE m.state = 'matched' AND (NOT m.extras_sorted \
           OR m.track_count <> (SELECT count(*) FROM files f \
                                WHERE f.album_id = m.album_id AND NOT f.is_extra))",
    )
    .fetch_all(&mut *tx)
    .await?;
    // More or fewer files than last time is a reason to look again, unless a person decided.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE album_matches m SET track_count = c.n, state = CASE \
           WHEN m.state IN ('review', 'unmatched') AND m.source IS DISTINCT FROM 'manual' \
           THEN 'pending' ELSE m.state END \
         FROM ({COUNTS}) c WHERE m.album_id = c.id AND m.track_count <> c.n"
    )))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) \
         SELECT 'match', m.album_id::text, $1 FROM album_matches m \
           JOIN albums a ON a.id = m.album_id \
         WHERE m.state = 'pending' AND a.missing_since IS NULL ORDER BY m.album_id \
         ON CONFLICT DO NOTHING",
    )
    .bind(MATCH)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) \
         SELECT 'cover', m.album_id::text, $1 FROM album_matches m \
           JOIN albums a ON a.id = m.album_id \
         WHERE m.state = 'matched' AND (a.cover_id IS NULL OR EXISTS \
             (SELECT 1 FROM user_settings WHERE cover_order <> 'disk')) AND m.cover_id IS NULL \
           AND m.cover_checked_at IS NULL \
         ON CONFLICT DO NOTHING",
    )
    .bind(COVER)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    for album in unsorted {
        extras::sort(db, album).await?;
    }
    discovery::track_artists(db).await?;
    discovery::clear_wishlist(db).await?;
    schedule_artists(db).await
}

/// Queues artists never looked up, and followed ones not looked at for a few days. Those with
/// nothing released lately are looked at less often. An artist nobody follows, or whom everyone
/// who has them has set aside, is read once and then left alone.
pub async fn schedule_artists(db: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) \
         SELECT 'artist', a.id::text, CASE WHEN a.fetched_at IS NULL THEN $1 ELSE $2 END \
         FROM artists a \
         WHERE a.mbid IS NOT NULL AND a.mbid <> '89ad4ac3-39f7-470e-963a-56509c546377' \
           AND (a.fetched_at IS NULL OR (a.fetched_at < now() - make_interval(days => $3) \
             AND (a.fetched_at < now() - make_interval(days => $5) OR coalesce(( \
               SELECT max(left(g.first_release_date, 4)) FROM artist_release_groups x \
                 JOIN mb_release_groups g ON g.id = x.release_group_id \
               WHERE x.artist_id = a.id AND g.first_release_date ~ '^[0-9]{4}'), '0') \
               >= (extract(year FROM now())::int - $4)::text) \
             AND EXISTS (SELECT 1 FROM user_artists u \
               LEFT JOIN user_settings us ON us.user_id = u.user_id \
               WHERE u.artist_id = a.id AND coalesce((u.settings->>'follow')::boolean, \
                 NOT EXISTS (SELECT 1 FROM set_aside_artists sa \
                   WHERE sa.user_id = u.user_id AND sa.artist_id = a.id) \
                 AND coalesce((us.settings->>'follow')::boolean, true))))) \
           AND EXISTS (SELECT 1 FROM user_artists u WHERE u.artist_id = a.id) \
         ORDER BY a.fetched_at NULLS FIRST, a.id \
         ON CONFLICT DO NOTHING",
    )
    .bind(ARTIST)
    .bind(REFRESH)
    .bind(REFRESH_DAYS)
    .bind(ACTIVE_YEARS)
    .bind(DORMANT_DAYS)
    .execute(db)
    .await?;
    Ok(())
}

/// Asks for the archive covers of release groups someone is looking at.
pub async fn want_covers(state: &AppState, groups: &[String]) -> Result<(), sqlx::Error> {
    if state.mb.is_none() || groups.is_empty() {
        return Ok(());
    }
    let added = sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) SELECT 'rgcover', unnest($1::text[]), $2 \
         ON CONFLICT DO NOTHING",
    )
    .bind(groups)
    .bind(WANTED_COVER)
    .execute(&state.db)
    .await?;
    if added.rows_affected() > 0 {
        state.cover_wake.notify_one();
    }
    Ok(())
}

/// Reads an artist again from the start because someone asked: their details, every release and
/// their photo, however recently those were read.
pub async fn refresh_artist(state: &AppState, id: i64) -> Result<(), sqlx::Error> {
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE artists SET full_at = NULL, portrait_checked_at = NULL WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) VALUES ('artist', $1::text, $2) \
         ON CONFLICT (kind, ref) DO UPDATE SET priority = excluded.priority, run_after = now(), \
           attempts = 0, last_error = NULL, rev = jobs.rev + 1",
    )
    .bind(id)
    .bind(URGENT)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    state.mb_wake.notify_one();
    Ok(())
}

/// Asks for an artist someone is waiting to see, ahead of the background work.
pub async fn want_artist(state: &AppState, id: i64) -> Result<(), sqlx::Error> {
    let added = sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) SELECT 'artist', a.id::text, $2 FROM artists a \
         WHERE a.id = $1 AND (a.fetched_at IS NULL \
           OR a.fetched_at < now() - make_interval(days => $3)) \
         ON CONFLICT (kind, ref) DO UPDATE SET priority = excluded.priority, run_after = now()",
    )
    .bind(id)
    .bind(URGENT)
    .bind(REFRESH_DAYS)
    .execute(&state.db)
    .await?;
    if added.rows_affected() > 0 {
        state.mb_wake.notify_one();
    }
    Ok(())
}

/// Asks for a release group's editions, which carry its store links and track lists.
pub async fn want_editions(state: &AppState, group: &str) -> Result<(), sqlx::Error> {
    if state.mb.is_none() {
        return Ok(());
    }
    let added = sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) SELECT 'editions', id, $2 \
         FROM mb_release_groups WHERE id = $1 AND (editions_fetched_at IS NULL \
           OR editions_fetched_at < now() - interval '30 days') \
         ON CONFLICT DO NOTHING",
    )
    .bind(group)
    .bind(EDITIONS)
    .execute(&state.db)
    .await?;
    if added.rows_affected() > 0 {
        state.mb_wake.notify_one();
    }
    Ok(())
}

async fn enqueue_urgent(db: &PgPool, album_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) VALUES ('match', $1, $2) \
         ON CONFLICT (kind, ref) DO UPDATE SET priority = excluded.priority, run_after = now(), \
           attempts = 0, last_error = NULL, rev = jobs.rev + 1",
    )
    .bind(album_id.to_string())
    .bind(URGENT)
    .execute(db)
    .await?;
    Ok(())
}

pub enum Decision {
    Use(String),
    /// The album is that of the release group of this release, whichever edition it is.
    Group(String),
    Retry,
    Reject,
}

/// Records what a person decided about an album. It overrides tags and search from then on.
pub async fn decide(
    state: &AppState,
    album_id: i64,
    decision: Decision,
) -> Result<(), sqlx::Error> {
    let (new_state, source, wanted) = match &decision {
        Decision::Use(id) | Decision::Group(id) => ("pending", Some("manual"), Some(id.as_str())),
        Decision::Retry => ("pending", None, None),
        Decision::Reject => ("rejected", Some("manual"), None),
    };
    sqlx::query(
        "INSERT INTO album_matches (album_id, track_count) \
         SELECT $1, count(*) FROM files WHERE album_id = $1 AND NOT is_extra \
         ON CONFLICT DO NOTHING",
    )
    .bind(album_id)
    .execute(&state.db)
    .await?;
    let reject = matches!(decision, Decision::Reject);
    let group_only = matches!(decision, Decision::Group(_));
    sqlx::query(
        "UPDATE album_matches SET state = $2, source = $3, wanted_release = $4, note = NULL, \
           group_only = $6, \
           release_id = CASE WHEN $5 THEN NULL ELSE release_id END, \
           release_group_id = CASE WHEN $5 THEN NULL ELSE release_group_id END, \
           cover_id = CASE WHEN $5 THEN NULL ELSE cover_id END, \
           cover_checked_at = NULL, rev = rev + 1 \
         WHERE album_id = $1",
    )
    .bind(album_id)
    .bind(new_state)
    .bind(source)
    .bind(wanted)
    .bind(reject)
    .bind(group_only)
    .execute(&state.db)
    .await?;
    // Until it is matched again, every song is a track.
    extras::sort(&state.db, album_id).await?;
    if !reject {
        enqueue_urgent(&state.db, album_id).await?;
        state.mb_wake.notify_one();
    }
    Ok(())
}

/// What the files say about one album.
pub struct Files {
    pub local: Local,
    release_mbid: Option<String>,
    group_mbid: Option<String>,
}

pub async fn local_album(db: &PgPool, album_id: i64) -> Result<Option<Files>, sqlx::Error> {
    #[derive(FromRow)]
    struct Head {
        title: String,
        artist: String,
        release_mbid: Option<String>,
        release_group_mbid: Option<String>,
    }
    let head: Option<Head> = sqlx::query_as(
        "SELECT a.title, ar.name AS artist, a.release_mbid, a.release_group_mbid \
         FROM albums a JOIN artists ar ON ar.id = a.album_artist_id \
         WHERE a.id = $1 AND a.missing_since IS NULL",
    )
    .bind(album_id)
    .fetch_optional(db)
    .await?;
    let Some(head) = head else { return Ok(None) };
    let tracks: Vec<String> = sqlx::query_scalar(
        "SELECT coalesce(title, '') FROM files WHERE album_id = $1 \
           AND moved IS NOT TRUE AND NOT (video AND is_extra) \
         ORDER BY coalesce(disc_no, 1), track_no NULLS LAST, rel_path",
    )
    .bind(album_id)
    .fetch_all(db)
    .await?;
    Ok(Some(Files {
        local: Local {
            title: head.title,
            artist: head.artist,
            tracks,
        },
        release_mbid: head.release_mbid,
        group_mbid: head.release_group_mbid,
    }))
}

/// Releases found by search, best first.
pub async fn search_ranked(
    client: &Client,
    local: &Local,
    title: &str,
    artist: Option<&str>,
) -> Result<Vec<Release>, FetchError> {
    let mut found = client.search(score::plain_title(title), artist).await?;
    rank(local, &mut found);
    Ok(found)
}

fn rank(local: &Local, releases: &mut [Release]) {
    // Among equal fits: official, then the kind of medium files come from, then the earliest.
    let tie = |r: &Release| {
        let from_files = r
            .media
            .iter()
            .all(|m| matches!(m.format.as_deref(), Some("CD" | "Digital Media") | None));
        let date = r.date.clone().filter(|d| !d.is_empty());
        (
            r.status.as_deref() != Some("Official"),
            !from_files,
            date.is_none(),
            date,
        )
    };
    releases.sort_by(|a, b| {
        score::summary_score(local, b)
            .total_cmp(&score::summary_score(local, a))
            .then_with(|| tie(a).cmp(&tie(b)))
    });
}

enum Matched {
    Release(Box<Release>, &'static str),
    Unsure(Vec<Candidate>, Option<String>),
}

async fn find(client: &Client, files: &Files, wanted: Option<&str>) -> Result<Matched, FetchError> {
    if let Some(id) = wanted {
        return match client.release(id).await {
            Ok(r) => Ok(Matched::Release(Box::new(r), "manual")),
            Err(FetchError::NotFound) => Ok(Matched::Unsure(
                Vec::new(),
                Some("MusicBrainz has no release with that ID.".into()),
            )),
            Err(e) => Err(e),
        };
    }
    // An ID written by a tagger is trusted as it stands.
    if let Some(id) = &files.release_mbid {
        match client.release(id).await {
            Ok(r) => return Ok(Matched::Release(Box::new(r), "tags")),
            Err(FetchError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    let local = &files.local;
    if let Some(group) = &files.group_mbid {
        match client.editions(group).await {
            Ok(mut editions) => {
                rank(local, &mut editions);
                if let Some(best) = editions.first() {
                    return Ok(Matched::Release(
                        Box::new(client.release(&best.id).await?),
                        "tags",
                    ));
                }
            }
            Err(FetchError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    let found = search_ranked(client, local, &local.title, local.searchable_artist()).await?;
    let candidates: Vec<Candidate> = found
        .iter()
        .take(MAX_CANDIDATES)
        .map(Candidate::from)
        .collect();
    // Look closely at the best few that have the right number of tracks.
    let close = found.iter().filter(|r| {
        r.track_count() as usize == local.tracks.len() && score::summary_score(local, r) >= 0.9
    });
    for summary in close.take(2) {
        match client.release(&summary.id).await {
            Ok(full) if score::certain(local, &full) => {
                return Ok(Matched::Release(Box::new(full), "search"));
            }
            Ok(_) | Err(FetchError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(Matched::Unsure(candidates, None))
}

enum JobError {
    Fetch(FetchError),
    Database(sqlx::Error),
}

impl From<FetchError> for JobError {
    fn from(e: FetchError) -> Self {
        Self::Fetch(e)
    }
}

impl From<sqlx::Error> for JobError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}

async fn match_album(state: &AppState, client: &Client, album_id: i64) -> Result<(), JobError> {
    let db = &state.db;
    let row: Option<(String, Option<String>, i32)> =
        sqlx::query_as("SELECT state, wanted_release, rev FROM album_matches WHERE album_id = $1")
            .bind(album_id)
            .fetch_optional(db)
            .await?;
    // The album may have gone, or been decided on, since the job was queued.
    let Some((match_state, wanted, rev)) = row else {
        return Ok(());
    };
    if match_state != "pending" {
        return Ok(());
    }
    let Some(files) = local_album(db, album_id).await? else {
        return Ok(());
    };
    match find(client, &files, wanted.as_deref()).await? {
        Matched::Release(release, source) if release.release_group.is_some() => {
            store::full_release(db, &release).await?;
            let group = release.release_group.as_ref().map(|g| g.id.as_str());
            let updated = sqlx::query(
                "UPDATE album_matches SET state = 'matched', source = $2, \
                   release_id = CASE WHEN group_only THEN NULL ELSE $3 END, \
                   release_group_id = $5, candidates = '[]', note = NULL, cover_id = NULL, \
                   cover_checked_at = NULL \
                 WHERE album_id = $1 AND rev = $4",
            )
            .bind(album_id)
            .bind(source)
            .bind(&release.id)
            .bind(rev)
            .bind(group)
            .execute(db)
            .await?;
            if updated.rows_affected() == 0 {
                return Ok(());
            }
            follow_up(state, album_id, &release).await?;
            follow_artists(state).await?;
        }
        outcome => {
            let (candidates, note) = match outcome {
                Matched::Unsure(candidates, note) => (candidates, note),
                Matched::Release(..) => (
                    Vec::new(),
                    Some("That release has no release group on MusicBrainz.".to_string()),
                ),
            };
            sqlx::query(
                "UPDATE album_matches SET \
                   state = CASE WHEN $2 THEN 'unmatched' ELSE 'review' END, \
                   release_id = NULL, release_group_id = NULL, cover_id = NULL, \
                   candidates = $3, note = $4 \
                 WHERE album_id = $1 AND rev = $5",
            )
            .bind(album_id)
            .bind(candidates.is_empty())
            .bind(Json(&candidates))
            .bind(note)
            .bind(rev)
            .execute(db)
            .await?;
            extras::sort(db, album_id).await?;
        }
    }
    Ok(())
}

/// What a newly matched album sets off.
async fn follow_up(state: &AppState, album_id: i64, release: &Release) -> Result<(), sqlx::Error> {
    let db = &state.db;
    extras::sort(db, album_id).await?;
    store::identify_artist(db, album_id, release).await?;
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) SELECT 'editions', id, $2 \
         FROM mb_release_groups WHERE id = $1 AND (editions_fetched_at IS NULL \
           OR editions_fetched_at < now() - interval '30 days') \
         ON CONFLICT DO NOTHING",
    )
    .bind(release.release_group.as_ref().map(|g| g.id.as_str()))
    .bind(EDITIONS)
    .execute(db)
    .await?;
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) SELECT 'cover', id::text, $2 \
         FROM albums WHERE id = $1 AND (cover_id IS NULL OR EXISTS \
           (SELECT 1 FROM user_settings WHERE cover_order <> 'disk')) \
         ON CONFLICT DO NOTHING",
    )
    .bind(album_id)
    .bind(COVER)
    .execute(db)
    .await?;
    Ok(())
}

/// The match can name artists the files did not, and they are followed too. Done once for
/// however many albums were just matched.
async fn follow_artists(state: &AppState) -> Result<(), sqlx::Error> {
    discovery::track_artists(&state.db).await?;
    schedule_artists(&state.db).await?;
    discovery::clear_wishlist(&state.db).await?;
    state.cover_wake.notify_one();
    Ok(())
}

/// Settles many albums tagged with release IDs in one request. Returns false, having done
/// nothing, when there are too few to be worth it: a single lookup then learns everything.
async fn match_batch(state: &AppState, client: &Client) -> Result<bool, sqlx::Error> {
    let db = &state.db;
    let waiting: Vec<(i64, i64, String, i32)> = sqlx::query_as(
        "SELECT j.id, a.id, lower(a.release_mbid), m.rev FROM jobs j \
           JOIN albums a ON a.id::text = j.ref JOIN album_matches m ON m.album_id = a.id \
         WHERE j.kind = 'match' AND j.priority = $1 AND j.run_after <= now() \
           AND m.state = 'pending' AND m.wanted_release IS NULL AND a.missing_since IS NULL \
           AND a.release_mbid ~* '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' \
         ORDER BY j.id LIMIT $2",
    )
    .bind(MATCH)
    .bind(BATCH)
    .fetch_all(db)
    .await?;
    if waiting.len() < 2 {
        return Ok(false);
    }
    let jobs: Vec<i64> = waiting.iter().map(|w| w.0).collect();
    let ids: Vec<&str> = waiting.iter().map(|w| w.2.as_str()).collect();
    let releases = match client.releases_by_id(&ids).await {
        Ok(releases) => releases,
        // Busy is only a wait. Anything else is left to the single lookups, which know when
        // to give up.
        Err(FetchError::Busy) => {
            sqlx::query(
                "UPDATE jobs SET run_after = now() + interval '1 minute' WHERE id = ANY($1)",
            )
            .bind(&jobs)
            .execute(db)
            .await?;
            return Ok(true);
        }
        Err(e) => {
            tracing::debug!(
                "a batch of {} albums will be looked up singly: {e}",
                jobs.len()
            );
            Vec::new()
        }
    };
    for (job, album_id, id, rev) in &waiting {
        let found = releases
            .iter()
            .find(|r| &r.id == id && r.release_group.is_some());
        let Some(release) = found else {
            sqlx::query("UPDATE jobs SET priority = $2 WHERE id = $1")
                .bind(job)
                .bind(MATCH_ALONE)
                .execute(db)
                .await?;
            continue;
        };
        store::summary(db, release).await?;
        let updated = sqlx::query(
            "UPDATE album_matches SET state = 'matched', source = 'tags', release_id = $2, \
               candidates = '[]', note = NULL, cover_id = NULL, cover_checked_at = NULL \
             WHERE album_id = $1 AND rev = $3 AND state = 'pending'",
        )
        .bind(album_id)
        .bind(&release.id)
        .bind(rev)
        .execute(db)
        .await?;
        // A person decided in the meantime, and their job stays.
        if updated.rows_affected() == 0 {
            continue;
        }
        sqlx::query(
            "INSERT INTO jobs (kind, ref, priority) VALUES ('details', $1, $2) \
             ON CONFLICT DO NOTHING",
        )
        .bind(&release.id)
        .bind(DETAILS)
        .execute(db)
        .await?;
        follow_up(state, *album_id, release).await?;
        sqlx::query("DELETE FROM jobs WHERE id = $1 AND priority = $2")
            .bind(job)
            .bind(MATCH)
            .execute(db)
            .await?;
    }
    follow_artists(state).await?;
    Ok(true)
}

async fn fetch_details(state: &AppState, client: &Client, id: &str) -> Result<(), JobError> {
    let release = client.release(id).await?;
    if release.release_group.is_some() {
        store::full_release(&state.db, &release).await?;
        sort_matched(&state.db, "release_id", id).await?;
    }
    Ok(())
}

async fn fetch_editions(state: &AppState, client: &Client, group: &str) -> Result<(), JobError> {
    let editions = client.editions(group).await?;
    let mut tx = state.db.begin().await?;
    let found =
        sqlx::query("UPDATE mb_release_groups SET editions_fetched_at = now() WHERE id = $1")
            .bind(group)
            .execute(&mut *tx)
            .await?;
    if found.rows_affected() > 0 {
        for release in &editions {
            store::edition(&mut tx, release, group).await?;
            store::tracks(&mut tx, release).await?;
        }
    }
    tx.commit().await?;
    sort_matched(&state.db, "release_group_id", group).await?;
    Ok(())
}

/// Sorts the songs of the albums matched to a release or group whose tracks have arrived.
async fn sort_matched(db: &PgPool, column: &'static str, id: &str) -> Result<(), sqlx::Error> {
    let albums: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT album_id FROM album_matches WHERE state = 'matched' AND {column} = $1"
    )))
    .bind(id)
    .fetch_all(db)
    .await?;
    for album in albums {
        extras::sort(db, album).await?;
    }
    Ok(())
}

async fn fetch_cover(state: &AppState, client: &Client, album_id: i64) -> Result<(), JobError> {
    let row: Option<(Option<String>, String, i32)> = sqlx::query_as(
        "SELECT m.release_id, m.release_group_id, m.rev FROM album_matches m \
           JOIN albums a ON a.id = m.album_id \
         WHERE m.album_id = $1 AND m.release_group_id IS NOT NULL AND (a.cover_id IS NULL OR EXISTS \
           (SELECT 1 FROM user_settings WHERE cover_order <> 'disk'))",
    )
    .bind(album_id)
    .fetch_optional(&state.db)
    .await?;
    let Some((release, group, rev)) = row else {
        return Ok(());
    };
    let caps = image_caps(&state.db).await?;
    let mut bytes = None;
    // An album of no known edition has only the cover of its group.
    let paths = release
        .map(|release| format!("release/{release}"))
        .into_iter()
        .chain([format!("release-group/{group}")]);
    for path in paths {
        match client.cover(&path, caps.max_bytes).await {
            Ok(found) => {
                bytes = Some(found);
                break;
            }
            Err(FetchError::NotFound) => {}
            Err(e) => return Err(e.into()),
        }
    }
    let image = match bytes {
        Some(bytes) => images::ingest(state, bytes, caps).await?.ok(),
        None => None,
    };
    sqlx::query(
        "UPDATE album_matches SET cover_id = $2, cover_checked_at = now() \
         WHERE album_id = $1 AND rev = $3",
    )
    .bind(album_id)
    .bind(image)
    .bind(rev)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Queues the online covers that a change of cover order now calls for.
pub async fn want_online_covers(state: &AppState) -> Result<(), sqlx::Error> {
    enqueue_new(&state.db).await?;
    state.cover_wake.notify_one();
    Ok(())
}

/// Gathers the front covers of an album's other editions, for someone choosing one.
pub async fn want_cover_options(state: &AppState, album_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) VALUES ('options', $1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(album_id.to_string())
    .bind(WANTED_COVER)
    .execute(&state.db)
    .await?;
    state.cover_wake.notify_one();
    Ok(())
}

/// ID, date, country and format.
type Edition = (String, Option<String>, Option<String>, Option<String>);

async fn fetch_cover_options(
    state: &AppState,
    client: &Client,
    album_id: i64,
) -> Result<(), JobError> {
    let found: Option<(Option<String>, String)> = sqlx::query_as(
        "SELECT release_id, release_group_id FROM album_matches \
         WHERE album_id = $1 AND release_group_id IS NOT NULL",
    )
    .bind(album_id)
    .fetch_optional(&state.db)
    .await?;
    let Some((release, group)) = found else {
        return Ok(());
    };
    let editions: Vec<Edition> = sqlx::query_as(
        "SELECT id, date, country, format FROM mb_releases WHERE release_group_id = $1 \
         ORDER BY id <> coalesce($2, ''), date NULLS LAST, id LIMIT $3",
    )
    .bind(&group)
    .bind(&release)
    .bind(COVER_PROBES)
    .fetch_all(&state.db)
    .await?;
    let caps = image_caps(&state.db).await?;
    let mut kept = std::collections::HashSet::new();
    for (id, date, country, format) in editions {
        if kept.len() >= COVER_OPTIONS {
            break;
        }
        let bytes = match client.cover(&format!("release/{id}"), caps.max_bytes).await {
            Ok(bytes) => bytes,
            // One edition with no cover, or a bad one, says nothing about the others.
            Err(FetchError::NotFound | FetchError::TooLarge) => continue,
            Err(e) => return Err(e.into()),
        };
        let Ok(image) = images::ingest(state, bytes, caps).await? else {
            continue;
        };
        if !kept.insert(image) {
            continue;
        }
        let label = [date, country, format]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
        sqlx::query(
            "INSERT INTO cover_options (album_id, image_id, label) VALUES ($1, $2, $3) \
             ON CONFLICT DO NOTHING",
        )
        .bind(album_id)
        .bind(image)
        .bind(label)
        .execute(&state.db)
        .await?;
    }
    sqlx::query("UPDATE album_matches SET options_found_at = now() WHERE album_id = $1")
        .bind(album_id)
        .execute(&state.db)
        .await?;
    Ok(())
}

async fn image_caps(db: &PgPool) -> Result<images::Caps, sqlx::Error> {
    let (max_side, max_bytes): (i32, i64) =
        sqlx::query_as("SELECT max_image_side, max_image_bytes FROM instance_settings")
            .fetch_one(db)
            .await?;
    Ok(images::Caps {
        max_side: max_side.max(1) as u32,
        max_bytes: max_bytes.max(1) as u64,
    })
}

/// The cover shown for a release group nobody here owns.
async fn fetch_group_cover(state: &AppState, client: &Client, group: &str) -> Result<(), JobError> {
    let caps = image_caps(&state.db).await?;
    let image = match client
        .cover(&format!("release-group/{group}"), caps.max_bytes)
        .await
    {
        Ok(bytes) => images::ingest(state, bytes, caps).await?.ok(),
        Err(FetchError::NotFound) => None,
        Err(e) => return Err(e.into()),
    };
    sqlx::query(
        "UPDATE mb_release_groups SET cover_id = $2, cover_checked_at = now() WHERE id = $1",
    )
    .bind(group)
    .bind(image)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Who an artist is, and everything they have released.
async fn fetch_artist(state: &AppState, client: &Client, id: i64) -> Result<(), JobError> {
    let db = &state.db;
    let found: Option<(Option<String>, String)> =
        sqlx::query_as("SELECT mbid, name FROM artists WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await?;
    let Some((Some(mbid), name)) = found else {
        return Ok(());
    };
    let artist = match client.artist(&mbid).await {
        Ok(a) => a,
        Err(FetchError::NotFound) => {
            sqlx::query("UPDATE artists SET fetched_at = now() WHERE id = $1")
                .bind(id)
                .execute(db)
                .await?;
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    let (groups, count, full) = match newer_releases(state, client, id, &mbid).await? {
        Some((groups, count)) => (groups, count, false),
        None => {
            let (mut groups, count) = all_releases(client, &mbid).await?;
            // MusicBrainz gives them in no order that helps, so the newest are picked out here.
            groups.sort_by(|a, b| {
                b.first_release_date
                    .cmp(&a.first_release_date)
                    .then_with(|| a.id.cmp(&b.id))
            });
            groups.truncate(MAX_STORED);
            (groups, count, true)
        }
    };

    let mut tx = db.begin().await?;
    let span = artist.life_span.as_ref();
    let text = |s: Option<&String>| s.and_then(|s| crate::scan::tags::clean(s));
    let links: Vec<serde_json::Value> = artist
        .relations
        .iter()
        .filter_map(|l| {
            let url = &l.url.as_ref()?.resource;
            let web = url.starts_with("https://") || url.starts_with("http://");
            web.then(|| serde_json::json!({ "type": l.kind, "url": url }))
        })
        // A well-known artist has well over a hundred, in no useful order.
        .take(500)
        .collect();
    // The other names they go by, apart from the one MusicBrainz shows for them.
    let mut aliases: Vec<String> = Vec::new();
    for alias in artist.aliases.iter().filter_map(|a| text(Some(&a.name))) {
        let key = crate::scan::albums::name_key(&alias);
        let official = crate::scan::albums::name_key(&artist.name);
        if key != official
            && !aliases.iter().any(|a| crate::scan::albums::name_key(a) == key)
            && aliases.len() < 20
        {
            aliases.push(alias);
        }
    }
    sqlx::query(
        "UPDATE artists SET kind = $2, country = $3, began = $4, ended = $5, disbanded = $6, \
           links = $7, release_count = $8, fetched_at = now(), \
           full_at = CASE WHEN $9 THEN now() ELSE full_at END, \
           mb_name = $10, aliases = $11 WHERE id = $1",
    )
    .bind(id)
    .bind(text(artist.kind.as_ref()))
    .bind(text(artist.country.as_ref()))
    .bind(text(span.and_then(|s| s.begin.as_ref())))
    .bind(text(span.and_then(|s| s.end.as_ref())))
    .bind(span.and_then(|s| s.ended).unwrap_or(false))
    .bind(Json(links))
    .bind(count)
    .bind(full)
    .bind(text(Some(&artist.name)))
    .bind(Json(aliases))
    .execute(&mut *tx)
    .await?;
    if full {
        // Anything somebody has done something with stays, however old it is.
        sqlx::query(
            "DELETE FROM artist_release_groups x WHERE x.artist_id = $1 AND NOT EXISTS ( \
               SELECT 1 FROM release_group_state s WHERE s.release_group_id = x.release_group_id \
                 AND (s.wishlisted OR s.held IS NOT NULL OR s.status_id IS NOT NULL))",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    for group in &groups {
        store::listed_group(&mut tx, group, &name).await?;
        sqlx::query(
            "INSERT INTO artist_release_groups (artist_id, release_group_id) \
             VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(&group.id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    // A photo changes rarely, so it is looked for far less often than releases.
    sqlx::query(
        "INSERT INTO jobs (kind, ref, priority) SELECT 'portrait', id::text, $2 FROM artists \
         WHERE id = $1 AND (portrait_checked_at IS NULL \
           OR portrait_checked_at < now() - interval '30 days') ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(PORTRAIT)
    .execute(db)
    .await?;
    state.cover_wake.notify_one();
    Ok(())
}

/// Every release group of an artist, and how many MusicBrainz says there are.
async fn all_releases(
    client: &Client,
    mbid: &str,
) -> Result<(Vec<client::ReleaseGroup>, i32), FetchError> {
    let mut groups = Vec::new();
    let mut count;
    loop {
        let page = client.discography(mbid, groups.len()).await?;
        count = page.release_group_count;
        let got = page.release_groups.len();
        groups.extend(page.release_groups);
        if got == 0 || groups.len() as i32 >= count {
            break;
        }
    }
    Ok((groups, count))
}

/// For an artist with a long list that was read in full not long ago: whatever is new, found by
/// asking for releases from the year of the newest one held (or this year, if that is further
/// off, as announced releases are dated ahead). Nothing is asked for when the count is the same.
/// None when that cannot be trusted, and the whole list should be read: the count fell, or
/// fewer turned up than the count says were added, so something was added with an older date.
async fn newer_releases(
    state: &AppState,
    client: &Client,
    artist: i64,
    mbid: &str,
) -> Result<Option<(Vec<client::ReleaseGroup>, i32)>, JobError> {
    let db = &state.db;
    let (before, recent): (Option<i32>, bool) = sqlx::query_as(
        "SELECT release_count, coalesce(full_at > now() - make_interval(days => $2), false) \
         FROM artists WHERE id = $1",
    )
    .bind(artist)
    .bind(FULL_READ_DAYS)
    .fetch_one(db)
    .await?;
    let newest: Option<String> = sqlx::query_scalar(
        "SELECT max(left(g.first_release_date, 4)) FROM artist_release_groups x \
         JOIN mb_release_groups g ON g.id = x.release_group_id \
         WHERE x.artist_id = $1 AND g.first_release_date ~ '^[0-9]{4}'",
    )
    .bind(artist)
    .fetch_one(db)
    .await?;
    let (Some(before), true, Some(newest)) = (before, recent, newest) else {
        return Ok(None);
    };
    let Ok(newest) = newest.parse::<i32>() else {
        return Ok(None);
    };
    if before <= LONG_LIST {
        return Ok(None);
    }
    let count = client.discography_count(mbid).await?;
    if count == before {
        return Ok(Some((Vec::new(), count)));
    }
    if count < before {
        return Ok(None);
    }
    let year = newest.min(chrono::Utc::now().year());
    let mut found: Vec<client::ReleaseGroup> = Vec::new();
    loop {
        let page = client.discography_since(mbid, year, found.len()).await?;
        let got = page.release_groups.len();
        found.extend(page.release_groups);
        if got == 0 || found.len() as i32 >= page.release_group_count || found.len() > 1000 {
            break;
        }
    }
    let known: HashSet<String> = sqlx::query_scalar(
        "SELECT release_group_id FROM artist_release_groups WHERE artist_id = $1",
    )
    .bind(artist)
    .fetch_all(db)
    .await?
    .into_iter()
    .collect();
    found.retain(|g| !known.contains(&g.id));
    if (found.len() as i32) < count - before {
        return Ok(None);
    }
    Ok(Some((found, count)))
}

async fn fetch_portrait(state: &AppState, client: &Client, id: i64) -> Result<(), JobError> {
    let mbid: Option<String> = sqlx::query_scalar("SELECT mbid FROM artists WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .flatten();
    let picture = match mbid {
        Some(mbid) => client.picture(&mbid).await?,
        None => None,
    };
    let mut kept = None;
    if let Some(picture) = picture {
        let caps = image_caps(&state.db).await?;
        match client.picture_file(&picture.url, caps.max_bytes).await {
            Ok(bytes) => {
                if let Ok(image) = images::ingest(state, bytes, caps).await? {
                    kept = Some((image, portraits::SOURCE, picture.page));
                }
            }
            Err(FetchError::NotFound | FetchError::TooLarge) => {}
            Err(e) => return Err(e.into()),
        }
    }
    let (image, credit, page) = match kept {
        Some((image, credit, page)) => (Some(image), Some(credit), Some(page)),
        None => (None, None, None),
    };
    sqlx::query(
        "UPDATE artists SET portrait_id = $2, portrait_credit = $3, portrait_page = $4, \
           portrait_checked_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(image)
    .bind(credit)
    .bind(page)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Runs one due job of the given kinds. Returns false when none is due.
pub async fn run_next(state: &AppState, kinds: &[&str]) -> Result<bool, sqlx::Error> {
    let Some(client) = state.mb.clone() else {
        return Ok(false);
    };
    let job: Option<(i64, String, String, i32, i32, i32)> = sqlx::query_as(
        "SELECT id, kind, ref, attempts, rev, priority FROM jobs WHERE kind = ANY($1) AND run_after <= now() \
         ORDER BY priority, run_after, id LIMIT 1",
    )
    .bind(kinds)
    .fetch_optional(&state.db)
    .await?;
    let Some((id, kind, subject, attempts, rev, priority)) = job else {
        return Ok(false);
    };
    if kind == "match" && priority == MATCH && match_batch(state, &client).await? {
        return Ok(true);
    }
    let album = subject.parse::<i64>().unwrap_or(0);
    let result = match kind.as_str() {
        "match" => match_album(state, &client, album).await,
        "editions" => fetch_editions(state, &client, &subject).await,
        "details" => fetch_details(state, &client, &subject).await,
        "artist" => fetch_artist(state, &client, album).await,
        "rgcover" => fetch_group_cover(state, &client, &subject).await,
        "options" => fetch_cover_options(state, &client, album).await,
        "portrait" => fetch_portrait(state, &client, album).await,
        _ => fetch_cover(state, &client, album).await,
    };
    let (why, permanent) = match result {
        Ok(()) | Err(JobError::Fetch(FetchError::NotFound)) => {
            sqlx::query("DELETE FROM jobs WHERE id = $1 AND rev = $2")
                .bind(id)
                .bind(rev)
                .execute(&state.db)
                .await?;
            return Ok(true);
        }
        Err(JobError::Fetch(e @ FetchError::Busy)) => (e.to_string(), false),
        Err(JobError::Fetch(e)) => (e.to_string(), true),
        Err(JobError::Database(e)) => {
            tracing::error!("{kind} job {subject}: {e}");
            ("A database error. Check the server logs.".to_string(), true)
        }
    };
    tracing::debug!("{kind} job {subject} will be retried: {why}");
    // Being told to wait never counts against a job; other failures eventually do.
    let attempts = attempts + 1;
    if permanent && attempts >= MAX_ATTEMPTS {
        tracing::warn!("giving up on {kind} job {subject}: {why}");
        if kind == "match" {
            sqlx::query(
                "UPDATE album_matches SET state = 'unmatched', note = $2 \
                 WHERE album_id = $1 AND state = 'pending'",
            )
            .bind(album)
            .bind(&why)
            .execute(&state.db)
            .await?;
        }
        // Stamped as looked at, or it would be queued again at once.
        let stamp = match kind.as_str() {
            "artist" => Some("UPDATE artists SET fetched_at = now() WHERE id::text = $1"),
            "portrait" => {
                Some("UPDATE artists SET portrait_checked_at = now() WHERE id::text = $1")
            }
            "rgcover" => {
                Some("UPDATE mb_release_groups SET cover_checked_at = now() WHERE id = $1")
            }
            _ => None,
        };
        if let Some(stamp) = stamp {
            sqlx::query(stamp).bind(&subject).execute(&state.db).await?;
        }
        sqlx::query("DELETE FROM jobs WHERE id = $1 AND rev = $2")
            .bind(id)
            .bind(rev)
            .execute(&state.db)
            .await?;
    } else {
        let delay = (30_i32 << attempts.min(7)).min(3600);
        sqlx::query(
            "UPDATE jobs SET attempts = $3, last_error = $4, \
               run_after = now() + make_interval(secs => $5) WHERE id = $1 AND rev = $2",
        )
        .bind(id)
        .bind(rev)
        .bind(attempts)
        .bind(why)
        .bind(f64::from(delay))
        .execute(&state.db)
        .await?;
    }
    Ok(true)
}

/// Works through jobs of the given kinds for as long as the app runs.
pub async fn worker(
    state: AppState,
    kinds: &'static [&'static str],
    wake: Arc<tokio::sync::Notify>,
) {
    loop {
        match run_next(&state, kinds).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(e) => tracing::error!("job queue: {e}"),
        }
        if kinds == MATCHING
            && let Err(e) = schedule_artists(&state.db).await
        {
            tracing::error!("scheduling artist refreshes: {e}");
        }
        tokio::select! {
            () = wake.notified() => {}
            () = tokio::time::sleep(Duration::from_secs(15)) => {}
        }
    }
}
