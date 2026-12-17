//! Scanning libraries: on demand, on a schedule, and incrementally.

pub mod albums;
pub mod tags;
pub mod walk;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use lofty::config::{GlobalOptions, apply_global_options};
use sqlx::PgPool;

use crate::{AppState, images};

const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Below this many vanished files the percentage guard stays quiet.
const VANISHED_FLOOR: usize = 5;
/// Room for the tag reader to load embedded art. A file with art over the cover limit must
/// still be read, so this is well above it.
const TAG_ALLOCATION: usize = 128 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Done,
    /// Stopped by a safety check, with nothing removed.
    Aborted(String),
}

/// Adds a scan to the queue. A library has at most one scan waiting.
pub async fn enqueue(state: &AppState, library_id: i64, force: bool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO scan_runs (library_id, force) VALUES ($1, $2) \
         ON CONFLICT (library_id) WHERE status = 'queued' \
         DO UPDATE SET force = scan_runs.force OR excluded.force",
    )
    .bind(library_id)
    .bind(force)
    .execute(&state.db)
    .await?;
    state.scan_wake.notify_one();
    Ok(())
}

async fn schedule_due(state: &AppState) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO scan_runs (library_id) \
         SELECT l.id FROM libraries l, instance_settings s \
         WHERE s.scan_interval_minutes > 0 AND NOT EXISTS ( \
           SELECT 1 FROM scan_runs r WHERE r.library_id = l.id AND ( \
             r.status IN ('queued', 'running') \
             OR r.finished_at > now() - make_interval(mins => s.scan_interval_minutes))) \
         ON CONFLICT DO NOTHING",
    )
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Runs the oldest queued scan. Returns false when the queue is empty.
pub async fn run_next(state: &AppState) -> Result<bool, sqlx::Error> {
    let next: Option<(i64, i64, bool)> = sqlx::query_as(
        "UPDATE scan_runs SET status = 'running', started_at = now() WHERE id = \
           (SELECT id FROM scan_runs WHERE status = 'queued' ORDER BY id \
            FOR UPDATE SKIP LOCKED LIMIT 1) \
         RETURNING id, library_id, force",
    )
    .fetch_optional(&state.db)
    .await?;
    let Some((run_id, library_id, force)) = next else {
        return Ok(false);
    };
    let (status, message) = match scan(state, run_id, library_id, force).await {
        Ok(Outcome::Done) => ("done", None),
        Ok(Outcome::Aborted(why)) => ("aborted", Some(why)),
        Err(e) => {
            tracing::error!("scan of library {library_id} failed: {e:#}");
            (
                "failed",
                Some("The scan hit an error. Check the server logs.".to_string()),
            )
        }
    };
    sqlx::query("UPDATE scan_runs SET status = $2, message = COALESCE($3, message), finished_at = now() WHERE id = $1")
        .bind(run_id)
        .bind(status)
        .bind(message)
        .execute(&state.db)
        .await?;
    Ok(true)
}

pub async fn worker(state: AppState) {
    // A scan cut off by a restart starts again; it only re-reads what it had not finished.
    let requeue = sqlx::query(
        "UPDATE scan_runs SET status = CASE WHEN EXISTS (SELECT 1 FROM scan_runs q \
             WHERE q.library_id = scan_runs.library_id AND q.status = 'queued') \
           THEN 'failed' ELSE 'queued' END \
         WHERE status = 'running'",
    );
    if let Err(e) = requeue.execute(&state.db).await {
        tracing::error!("could not requeue interrupted scans: {e}");
    }
    loop {
        if let Err(e) = schedule_due(&state).await {
            tracing::error!("scheduling scans: {e}");
        }
        match run_next(&state).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(e) => tracing::error!("scan queue: {e}"),
        }
        tokio::select! {
            () = state.scan_wake.notified() => {}
            () = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
    }
}

/// Resolves a library path, which must be a directory inside the music root.
pub fn library_root(music_root: &Path, rel: &str) -> Result<PathBuf, String> {
    let gone = || "The folder cannot be found. Is the share mounted?".to_string();
    let base = music_root.canonicalize().map_err(|_| gone())?;
    let root = base.join(rel).canonicalize().map_err(|_| gone())?;
    if !root.starts_with(&base) {
        return Err("The folder is outside the music directory.".into());
    }
    if !root.is_dir() {
        return Err(gone());
    }
    Ok(root)
}

async fn read_tags(path: PathBuf) -> Result<tags::Tags, String> {
    // A parser panic or a stalled read costs one file, never the scan.
    let task = tokio::task::spawn_blocking(move || {
        let mut options = GlobalOptions::new();
        options.allocation_limit(TAG_ALLOCATION);
        apply_global_options(options);
        tags::read(&path)
    });
    match tokio::time::timeout(READ_TIMEOUT, task).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("The file is damaged.".into()),
        Err(_) => Err("Reading the file timed out.".into()),
    }
}

enum CoverError {
    Rejected(String),
    Unreadable(String),
}

/// Reads at most `max_bytes` of a cover file, after checking its size.
async fn read_cover(path: PathBuf, caps: images::Caps) -> Result<Vec<u8>, CoverError> {
    let unreadable = |e| CoverError::Unreadable(format!("Cannot read the image: {e}"));
    let meta = tokio::fs::symlink_metadata(&path)
        .await
        .map_err(unreadable)?;
    if !meta.is_file() {
        return Err(CoverError::Rejected("Not a regular file.".into()));
    }
    if meta.len() > caps.max_bytes {
        return Err(CoverError::Rejected(images::too_large_message(
            meta.len(),
            caps,
        )));
    }
    tokio::fs::read(&path).await.map_err(unreadable)
}

pub(crate) async fn store_file(
    state: &AppState,
    library_id: i64,
    rel: &str,
    stat: walk::Stat,
    t: tags::Tags,
    image_id: Option<i64>,
    cover_error: Option<String>,
) -> Result<(), sqlx::Error> {
    let title = t
        .album
        .clone()
        .unwrap_or_else(|| albums::fallback_title(rel));
    let key = albums::album_key(
        rel,
        &title,
        t.album_artist.as_deref(),
        t.release_mbid.as_deref(),
    );
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let numbered = t.track_no.is_some() || name.starts_with(|c: char| c.is_ascii_digit());
    let tagged = t.album.is_some();
    let track_title = t.title.clone().or_else(|| {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        tags::clean(name.rsplit_once('.').map_or(name, |(stem, _)| stem))
    });
    sqlx::query(
        "INSERT INTO files (library_id, rel_path, size, mtime_ns, error, album_key, album_title, \
           album_artist, album_artist_mbid, title, artist, composer, track_no, disc_no, year, \
           duration_ms, format, release_mbid, release_group_mbid, recording_mbid, release_type, \
           compilation, image_id, cover_error, video, numbered, tagged) \
         VALUES ($1,$2,$3,$4,NULL,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26) \
         ON CONFLICT (library_id, rel_path) DO UPDATE SET \
           size = excluded.size, mtime_ns = excluded.mtime_ns, error = NULL, \
           album_key = excluded.album_key, album_title = excluded.album_title, \
           album_artist = excluded.album_artist, album_artist_mbid = excluded.album_artist_mbid, \
           title = excluded.title, artist = excluded.artist, composer = excluded.composer, \
           track_no = excluded.track_no, disc_no = excluded.disc_no, year = excluded.year, \
           duration_ms = excluded.duration_ms, format = excluded.format, \
           release_mbid = excluded.release_mbid, release_group_mbid = excluded.release_group_mbid, \
           recording_mbid = excluded.recording_mbid, release_type = excluded.release_type, \
           compilation = excluded.compilation, image_id = excluded.image_id, \
           cover_error = excluded.cover_error, video = excluded.video, \
           numbered = excluded.numbered, tagged = excluded.tagged",
    )
    .bind(library_id)
    .bind(rel)
    .bind(stat.size)
    .bind(stat.mtime_ns)
    .bind(key)
    .bind(title)
    .bind(t.album_artist)
    .bind(t.album_artist_mbid)
    .bind(track_title)
    .bind(t.artist)
    .bind(t.composer)
    .bind(t.track_no)
    .bind(t.disc_no)
    .bind(t.year)
    .bind(t.duration_ms)
    .bind(t.format)
    .bind(t.release_mbid)
    .bind(t.release_group_mbid)
    .bind(t.recording_mbid)
    .bind(t.release_type)
    .bind(t.compilation)
    .bind(image_id)
    .bind(cover_error)
    .bind(t.video)
    .bind(numbered)
    .bind(tagged)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Records a read failure. Earlier metadata is kept, and the file is retried next scan.
async fn store_error(
    state: &AppState,
    library_id: i64,
    rel: &str,
    error: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO files (library_id, rel_path, size, mtime_ns, error) VALUES ($1, $2, -1, -1, $3) \
         ON CONFLICT (library_id, rel_path) DO UPDATE SET error = excluded.error, size = -1",
    )
    .bind(library_id)
    .bind(rel)
    .bind(error)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// What was on record at the last scan, with the album each file belongs to.
pub(crate) async fn known_files(
    db: &PgPool,
    library_id: i64,
) -> Result<HashMap<String, (walk::Stat, Option<i64>)>, sqlx::Error> {
    Ok(sqlx::query_as::<_, (String, i64, i64, Option<i64>)>(
        "SELECT rel_path, size, mtime_ns, album_id FROM files WHERE library_id = $1",
    )
    .bind(library_id)
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|(p, size, mtime_ns, album)| (p, (walk::Stat { size, mtime_ns }, album)))
    .collect())
}

pub(crate) async fn known_covers(
    db: &PgPool,
    library_id: i64,
) -> Result<HashMap<String, walk::Stat>, sqlx::Error> {
    Ok(sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT rel_path, size, mtime_ns FROM cover_files WHERE library_id = $1",
    )
    .bind(library_id)
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|(p, size, mtime_ns)| (p, walk::Stat { size, mtime_ns }))
    .collect())
}

/// Why removals this large should not be believed without a person saying so.
pub(crate) async fn unsafe_removal(
    db: &PgPool,
    what: &str,
    before: usize,
    now: usize,
    vanished: usize,
) -> Result<Option<String>, sqlx::Error> {
    if before == 0 {
        return Ok(None);
    }
    if now == 0 {
        return Ok(Some(format!(
            "No {what} were found, although there were {before} before. Nothing was changed."
        )));
    }
    let max: i32 = sqlx::query_scalar("SELECT max_vanished_percent FROM instance_settings")
        .fetch_one(db)
        .await?;
    Ok(
        (vanished > VANISHED_FLOOR && vanished * 100 > before * max.max(0) as usize).then(|| {
            format!(
                "{vanished} of {before} {what} have disappeared, more than the {max}% limit. \
                 Nothing was changed. If this is intended, scan again and accept the removals."
            )
        }),
    )
}

/// Remembered in the database, so a scan cut short still rebuilds the albums next time.
pub(crate) async fn mark_changed(db: &PgPool, library_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE libraries SET needs_regroup = true WHERE id = $1")
        .bind(library_id)
        .execute(db)
        .await?;
    Ok(())
}

pub(crate) async fn store_cover(
    db: &PgPool,
    library_id: i64,
    rel: &str,
    stat: walk::Stat,
    result: Result<i64, String>,
) -> Result<(), sqlx::Error> {
    let (image_id, error) = match result {
        Ok(id) => (Some(id), None),
        Err(why) => (None, Some(why)),
    };
    sqlx::query(
        "INSERT INTO cover_files (library_id, rel_path, size, mtime_ns, image_id, error) \
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (library_id, rel_path) DO UPDATE SET \
           size = excluded.size, mtime_ns = excluded.mtime_ns, \
           image_id = excluded.image_id, error = excluded.error",
    )
    .bind(library_id)
    .bind(rel)
    .bind(stat.size)
    .bind(stat.mtime_ns)
    .bind(image_id)
    .bind(error)
    .execute(db)
    .await?;
    Ok(())
}

/// Removes what has gone and rebuilds the albums. Returns the number of files removed.
pub(crate) async fn apply(
    db: &PgPool,
    library_id: i64,
    gone_files: &[&str],
    gone_covers: &[&str],
    lost: &HashSet<i64>,
) -> Result<u64, sqlx::Error> {
    if !gone_files.is_empty() || !gone_covers.is_empty() {
        mark_changed(db, library_id).await?;
    }
    let stale: bool = sqlx::query_scalar("SELECT needs_regroup FROM libraries WHERE id = $1")
        .bind(library_id)
        .fetch_one(db)
        .await?;
    if !stale {
        return Ok(0);
    }
    // Removals and regrouping happen together, so an album is never seen half updated.
    let mut tx = db.begin().await?;
    let removed = sqlx::query("DELETE FROM files WHERE library_id = $1 AND rel_path = ANY($2)")
        .bind(library_id)
        .bind(gone_files)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    sqlx::query("DELETE FROM cover_files WHERE library_id = $1 AND rel_path = ANY($2)")
        .bind(library_id)
        .bind(gone_covers)
        .execute(&mut *tx)
        .await?;
    albums::resolve(&mut tx, library_id, lost).await?;
    sqlx::query("UPDATE libraries SET needs_regroup = false WHERE id = $1")
        .bind(library_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(removed)
}

/// Records how far a scan has got, often enough to watch but not once a file.
pub(crate) struct Progress {
    run_id: i64,
    written: Instant,
}

impl Progress {
    pub(crate) fn new(run_id: i64) -> Self {
        Self {
            run_id,
            written: Instant::now(),
        }
    }

    pub(crate) async fn report(
        &mut self,
        db: &PgPool,
        checked: usize,
        read: i32,
    ) -> Result<(), sqlx::Error> {
        if self.written.elapsed() < Duration::from_millis(500) {
            return Ok(());
        }
        self.finish(db, checked, read).await
    }

    /// Records it now, however recently the last time was.
    pub(crate) async fn finish(
        &mut self,
        db: &PgPool,
        checked: usize,
        read: i32,
    ) -> Result<(), sqlx::Error> {
        self.written = Instant::now();
        sqlx::query("UPDATE scan_runs SET files_checked = $2, files_read = $3 WHERE id = $1")
            .bind(self.run_id)
            .bind(checked as i32)
            .bind(read)
            .execute(db)
            .await?;
        Ok(())
    }
}

pub async fn scan(
    state: &AppState,
    run_id: i64,
    library_id: i64,
    force: bool,
) -> anyhow::Result<Outcome> {
    let db = &state.db;
    let (kind, rel_root): (String, Option<String>) =
        sqlx::query_as("SELECT kind, path FROM libraries WHERE id = $1")
            .bind(library_id)
            .fetch_one(db)
            .await?;
    if kind == "subsonic" {
        return crate::subsonic::sync(state, run_id, library_id, force).await;
    }
    let rel_root = rel_root.unwrap_or_default();
    let (max_side, max_bytes): (i32, i64) =
        sqlx::query_as("SELECT max_image_side, max_image_bytes FROM instance_settings")
            .fetch_one(db)
            .await?;
    let caps = images::Caps {
        max_side: max_side.max(1) as u32,
        max_bytes: max_bytes.max(1) as u64,
    };
    let root = match library_root(&state.cfg.music_root, &rel_root) {
        Ok(r) => r,
        Err(why) => return Ok(Outcome::Aborted(why)),
    };
    let walk_root = root.clone();
    let found = tokio::task::spawn_blocking(move || walk::walk(&walk_root)).await?;

    let known = known_files(db, library_id).await?;

    sqlx::query("UPDATE scan_runs SET files_seen = $2, skipped = $3 WHERE id = $1")
        .bind(run_id)
        .bind(found.audio.len() as i32)
        .bind(&found.skipped)
        .execute(db)
        .await?;

    // Safety checks, all made before anything is changed.
    let vanished: Vec<&String> = known
        .keys()
        .filter(|p| !found.audio.contains_key(*p))
        .collect();
    if !force
        && let Some(mut why) = unsafe_removal(
            db,
            "audio files",
            known.len(),
            found.audio.len(),
            vanished.len(),
        )
        .await?
    {
        if found.audio.is_empty() {
            why.push_str(" Is the share mounted?");
        }
        return Ok(Outcome::Aborted(why));
    }

    let mut read = 0;
    let mut progress = Progress::new(run_id);
    for (checked, (rel, stat)) in found.audio.iter().enumerate() {
        progress.report(db, checked, read).await?;
        if known.get(rel).is_some_and(|(k, _)| k == stat) {
            continue;
        }
        mark_changed(db, library_id).await?;
        read += 1;
        match read_tags(root.join(rel)).await {
            Ok(mut t) => {
                let (image_id, cover_error) = match t.picture.take() {
                    Some(bytes) => match images::ingest(state, bytes, caps).await? {
                        Ok(id) => (Some(id), None),
                        Err(why) => (None, Some(why)),
                    },
                    None => (None, None),
                };
                store_file(state, library_id, rel, *stat, t, image_id, cover_error).await?;
            }
            Err(why) => store_error(state, library_id, rel, &why).await?,
        }
    }
    progress.finish(db, found.audio.len(), read).await?;

    let known_covers = known_covers(db, library_id).await?;
    for (rel, stat) in &found.covers {
        if known_covers.get(rel) == Some(stat) {
            continue;
        }
        mark_changed(db, library_id).await?;
        // A picture that was rejected stays rejected; one that could not be read is retried.
        let mut stat = *stat;
        let result = match read_cover(root.join(rel), caps).await {
            Ok(bytes) => images::ingest(state, bytes, caps).await?,
            Err(CoverError::Rejected(why)) => Err(why),
            Err(CoverError::Unreadable(why)) => {
                stat.size = -1;
                Err(why)
            }
        };
        store_cover(db, library_id, rel, stat, result).await?;
    }

    // If any folder could not be listed, a file's absence proves nothing.
    let (gone_files, gone_covers): (Vec<&str>, Vec<&str>) = if found.errors == 0 {
        (
            vanished.iter().map(|p| p.as_str()).collect(),
            known_covers
                .keys()
                .filter(|p| !found.covers.contains_key(*p))
                .map(String::as_str)
                .collect(),
        )
    } else {
        Default::default()
    };
    let lost: HashSet<i64> = gone_files.iter().filter_map(|p| known[*p].1).collect();
    let removed = apply(db, library_id, &gone_files, &gone_covers, &lost).await?;

    let message = (found.errors > 0).then(|| {
        format!(
            "{} folders or files could not be listed, so nothing was removed.",
            found.errors
        )
    });
    sqlx::query(
        "UPDATE scan_runs SET files_read = $2, files_removed = $3, message = $4 WHERE id = $1",
    )
    .bind(run_id)
    .bind(read)
    .bind(removed as i32)
    .bind(message)
    .execute(db)
    .await?;
    crate::mb::enqueue_new(db).await?;
    state.mb_wake.notify_one();
    state.cover_wake.notify_one();
    Ok(Outcome::Done)
}
