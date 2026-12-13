//! Grouping scanned files into albums and album artists.

use std::collections::{BTreeMap, HashMap, HashSet};

use sqlx::{PgConnection, Row};

use super::walk::cover_rank;

pub const VARIOUS: &str = "Various Artists";
const UNKNOWN_ARTIST: &str = "Unknown artist";

pub fn name_key(s: &str) -> String {
    s.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn sort_name(s: &str) -> String {
    let lower = name_key(s);
    lower.strip_prefix("the ").unwrap_or(&lower).to_string()
}

pub(crate) fn parent(rel_path: &str) -> &str {
    rel_path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The folder that holds an album: `Album/CD1` and `Album/Disc 2` both give `Album`.
pub fn album_dir(rel_path: &str) -> &str {
    let dir = parent(rel_path);
    let last = dir.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    let is_disc = ["cd", "disc", "disk"].iter().any(|p| {
        last.strip_prefix(p)
            .map(|rest| rest.trim_start_matches([' ', '-', '_']))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    });
    if is_disc { parent(dir) } else { dir }
}

/// The title to show for a file without an album tag.
pub fn fallback_title(rel_path: &str) -> String {
    let dir = album_dir(rel_path);
    match dir.rsplit('/').next() {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => "Unknown album".to_string(),
    }
}

/// Files with the same key belong to the same album.
pub fn album_key(
    rel_path: &str,
    title: &str,
    artist: Option<&str>,
    release_mbid: Option<&str>,
) -> String {
    match release_mbid {
        Some(id) => format!("mb:{id}"),
        None => format!(
            "t:{}\u{1f}{}\u{1f}{}",
            name_key(title),
            artist.map(name_key).unwrap_or_default(),
            album_dir(rel_path)
        ),
    }
}

struct File {
    id: i64,
    rel_path: String,
    album_title: String,
    album_artist: Option<String>,
    album_artist_mbid: Option<String>,
    artist: Option<String>,
    year: Option<i32>,
    release_mbid: Option<String>,
    release_group_mbid: Option<String>,
    release_type: Option<String>,
    compilation: bool,
    image_id: Option<i64>,
}

fn most_common<T: Clone + Ord>(values: impl Iterator<Item = T>) -> Option<T> {
    let mut counts = BTreeMap::<T, usize>::new();
    for v in values {
        *counts.entry(v).or_default() += 1;
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(v, _)| v)
}

fn album_artist(files: &[File]) -> (String, Option<String>) {
    if let Some(name) = most_common(files.iter().filter_map(|f| f.album_artist.clone())) {
        let mbid = most_common(
            files
                .iter()
                .filter(|f| f.album_artist.as_ref() == Some(&name))
                .filter_map(|f| f.album_artist_mbid.clone()),
        );
        return (name, mbid);
    }
    if files.iter().any(|f| f.compilation) {
        return (VARIOUS.into(), None);
    }
    let names: HashSet<String> = files
        .iter()
        .filter_map(|f| f.artist.as_deref().map(name_key))
        .collect();
    match names.len() {
        0 => (UNKNOWN_ARTIST.into(), None),
        1 => (
            files
                .iter()
                .find_map(|f| f.artist.clone())
                .unwrap_or_default(),
            None,
        ),
        _ => (VARIOUS.into(), None),
    }
}

async fn upsert_artist(
    db: &mut PgConnection,
    name: &str,
    mbid: Option<&str>,
) -> Result<i64, sqlx::Error> {
    let key = name_key(name);
    if let Some(mbid) = mbid {
        // An artist first seen without an ID gains it rather than being duplicated.
        sqlx::query(
            "UPDATE artists SET mbid = $1 WHERE id = \
               (SELECT id FROM artists WHERE name_key = $2 AND mbid IS NULL ORDER BY id LIMIT 1) \
             AND NOT EXISTS (SELECT 1 FROM artists WHERE mbid = $1)",
        )
        .bind(mbid)
        .bind(&key)
        .execute(&mut *db)
        .await?;
        return sqlx::query_scalar(
            "INSERT INTO artists (name, sort_name, name_key, mbid) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (mbid) DO UPDATE SET name = excluded.name, \
               sort_name = excluded.sort_name, name_key = excluded.name_key \
             RETURNING id",
        )
        .bind(name)
        .bind(sort_name(name))
        .bind(&key)
        .bind(mbid)
        .fetch_one(&mut *db)
        .await;
    }
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM artists WHERE name_key = $1 ORDER BY mbid NULLS LAST, id LIMIT 1",
    )
    .bind(&key)
    .fetch_optional(&mut *db)
    .await?;
    match found {
        Some(id) => Ok(id),
        None => {
            sqlx::query_scalar(
                "INSERT INTO artists (name, sort_name, name_key) VALUES ($1, $2, $3) RETURNING id",
            )
            .bind(name)
            .bind(sort_name(name))
            .bind(&key)
            .fetch_one(&mut *db)
            .await
        }
    }
}

/// Rebuilds the albums of a library from its files.
///
/// `lost_files` holds albums that had files deleted from disk: if one ends up empty it is
/// kept and marked missing. An album emptied only by retagging is removed.
pub async fn resolve(
    db: &mut PgConnection,
    library_id: i64,
    lost_files: &HashSet<i64>,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, rel_path, album_key, album_title, album_artist, album_artist_mbid, artist, \
                year, release_mbid, release_group_mbid, release_type, compilation, image_id \
         FROM files WHERE library_id = $1 AND album_key IS NOT NULL \
         ORDER BY album_key, disc_no NULLS FIRST, track_no NULLS FIRST, rel_path",
    )
    .bind(library_id)
    .fetch_all(&mut *db)
    .await?;
    let mut groups = BTreeMap::<String, Vec<File>>::new();
    let mut albums_in_dir = HashMap::<String, HashSet<String>>::new();
    for r in rows {
        let key: String = r.try_get("album_key")?;
        let file = File {
            id: r.try_get("id")?,
            rel_path: r.try_get("rel_path")?,
            album_title: r
                .try_get::<Option<String>, _>("album_title")?
                .unwrap_or_default(),
            album_artist: r.try_get("album_artist")?,
            album_artist_mbid: r.try_get("album_artist_mbid")?,
            artist: r.try_get("artist")?,
            year: r.try_get("year")?,
            release_mbid: r.try_get("release_mbid")?,
            release_group_mbid: r.try_get("release_group_mbid")?,
            release_type: r.try_get("release_type")?,
            compilation: r.try_get("compilation")?,
            image_id: r.try_get("image_id")?,
        };
        albums_in_dir
            .entry(album_dir(&file.rel_path).to_string())
            .or_default()
            .insert(key.clone());
        groups.entry(key).or_default().push(file);
    }

    // Folder covers, best name first, by the album folder they sit in.
    let mut covers: Vec<(String, i64)> = sqlx::query_as(
        "SELECT rel_path, image_id FROM cover_files WHERE library_id = $1 AND image_id IS NOT NULL",
    )
    .bind(library_id)
    .fetch_all(&mut *db)
    .await?;
    covers.sort_by_key(|(p, _)| (cover_rank(p).unwrap_or(usize::MAX), p.len(), p.clone()));
    let mut folder_cover = HashMap::<&str, i64>::new();
    for (path, image) in &covers {
        folder_cover.entry(parent(path)).or_insert(*image);
    }

    for (key, files) in &groups {
        let title = most_common(files.iter().map(|f| f.album_title.clone())).unwrap_or_default();
        let (artist, artist_mbid) = album_artist(files);
        let artist_id = upsert_artist(&mut *db, &artist, artist_mbid.as_deref()).await?;
        // A folder cover only counts when the folder holds this one album.
        let from_folder = files.iter().find_map(|f| {
            let dir = album_dir(&f.rel_path);
            if albums_in_dir.get(dir).is_some_and(|a| a.len() > 1) {
                return None;
            }
            folder_cover
                .get(dir)
                .or_else(|| folder_cover.get(parent(&f.rel_path)))
                .copied()
        });
        let cover = from_folder.or_else(|| files.iter().find_map(|f| f.image_id));
        let album_id: i64 = sqlx::query_scalar(
            "INSERT INTO albums (library_id, album_key, title, album_artist_id, year, \
                                 release_mbid, release_group_mbid, release_type, cover_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
             ON CONFLICT (library_id, album_key) DO UPDATE SET \
               title = excluded.title, album_artist_id = excluded.album_artist_id, \
               year = excluded.year, release_mbid = excluded.release_mbid, \
               release_group_mbid = excluded.release_group_mbid, \
               release_type = excluded.release_type, cover_id = excluded.cover_id, \
               missing_since = NULL \
             RETURNING id",
        )
        .bind(library_id)
        .bind(key)
        .bind(&title)
        .bind(artist_id)
        .bind(most_common(files.iter().filter_map(|f| f.year)))
        .bind(files.iter().find_map(|f| f.release_mbid.clone()))
        .bind(files.iter().find_map(|f| f.release_group_mbid.clone()))
        .bind(files.iter().find_map(|f| f.release_type.clone()))
        .bind(cover)
        .fetch_one(&mut *db)
        .await?;
        let ids: Vec<i64> = files.iter().map(|f| f.id).collect();
        sqlx::query("UPDATE files SET album_id = $1 WHERE id = ANY($2)")
            .bind(album_id)
            .bind(&ids)
            .execute(&mut *db)
            .await?;
    }

    let keys: Vec<&String> = groups.keys().collect();
    let lost: Vec<i64> = lost_files.iter().copied().collect();
    sqlx::query(
        "DELETE FROM albums WHERE library_id = $1 AND album_key <> ALL($2) \
           AND id <> ALL($3) AND missing_since IS NULL",
    )
    .bind(library_id)
    .bind(&keys)
    .bind(&lost)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "UPDATE albums SET missing_since = now() \
         WHERE library_id = $1 AND album_key <> ALL($2) AND missing_since IS NULL",
    )
    .bind(library_id)
    .bind(&keys)
    .execute(&mut *db)
    .await?;
    sqlx::query(crate::discovery::FORGET_ARTISTS)
        .execute(&mut *db)
        .await?;
    Ok(())
}
