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
    video: bool,
    /// Numbered like a track.
    numbered: bool,
    /// Tagged as being of an album.
    tagged: bool,
}

/// The album folder a video belongs to: one kept in `Album/Videos` is the album's.
fn video_dir(rel_path: &str) -> &str {
    let dir = album_dir(rel_path);
    let last = dir.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    if ["videos", "video", "extras", "bonus"].contains(&last.as_str()) {
        parent(dir)
    } else {
        dir
    }
}

/// Puts each video that names no album with the album whose songs are in its folder, and returns
/// what each of those albums gained, then the videos whose folder holds several albums. A video
/// in a folder with no songs is grouped like any other track.
fn place_videos(
    groups: &mut BTreeMap<String, Vec<File>>,
    loose: Vec<(String, File)>,
) -> (HashMap<String, Vec<File>>, Vec<File>) {
    let mut songs = HashMap::<String, HashSet<String>>::new();
    for (key, files) in groups.iter() {
        for file in files.iter().filter(|f| !f.video) {
            songs
                .entry(video_dir(&file.rel_path).to_string())
                .or_default()
                .insert(key.clone());
        }
    }
    let mut beside = HashMap::<String, Vec<File>>::new();
    let mut nowhere = Vec::new();
    for (own, video) in loose {
        match songs.get(video_dir(&video.rel_path)) {
            Some(albums) if albums.len() == 1 => {
                if let Some(album) = albums.iter().next() {
                    beside.entry(album.clone()).or_default().push(video);
                }
            }
            Some(_) if !video.numbered => nowhere.push(video),
            _ => groups.entry(own).or_default().push(video),
        }
    }
    (beside, nowhere)
}

/// Where an album sits and what it is called, to tell whether files are of the same one.
fn place(file: &File) -> (String, String) {
    (
        album_dir(&file.rel_path).to_string(),
        name_key(&file.album_title),
    )
}

/// A track with no release ID, in the folder of an album that has one and called the same, is
/// that album's track with its tags left out, such as a hidden intro. It joins that album when
/// there is only one such album and the track names no other album artist.
fn fold_untagged(groups: &mut BTreeMap<String, Vec<File>>) {
    let mut tagged = HashMap::<(String, String), Vec<String>>::new();
    for (key, files) in groups.iter().filter(|(k, _)| k.starts_with("mb:")) {
        for place in files.iter().map(place).collect::<HashSet<_>>() {
            tagged.entry(place).or_default().push(key.clone());
        }
    }
    let loose: Vec<String> = groups
        .keys()
        .filter(|k| !k.starts_with("mb:"))
        .cloned()
        .collect();
    for key in loose {
        let files = &groups[&key];
        let places: HashSet<_> = files.iter().map(place).collect();
        let Some(only) = places.iter().next().filter(|_| places.len() == 1) else {
            continue;
        };
        let Some([target]) = tagged.get(only).map(Vec::as_slice) else {
            continue;
        };
        let (artist, _) = album_artist(&groups[target]);
        let same_artist = files.iter().all(|f| {
            f.album_artist
                .as_deref()
                .is_none_or(|a| name_key(a) == name_key(&artist))
        });
        if files.iter().any(|f| f.release_mbid.is_some()) || !same_artist {
            continue;
        }
        let target = target.clone();
        let moved = groups.remove(&key).unwrap_or_default();
        groups.entry(target).or_default().extend(moved);
    }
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
             ON CONFLICT (mbid) DO UPDATE SET mbid = excluded.mbid \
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
                year, release_mbid, release_group_mbid, release_type, compilation, image_id, \
                video, numbered, tagged \
         FROM files WHERE library_id = $1 AND album_key IS NOT NULL \
         ORDER BY album_key, disc_no NULLS FIRST, track_no NULLS FIRST, rel_path",
    )
    .bind(library_id)
    .fetch_all(&mut *db)
    .await?;
    let mut groups = BTreeMap::<String, Vec<File>>::new();
    let mut loose = Vec::new();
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
            video: r.try_get("video")?,
            numbered: r.try_get("numbered")?,
            tagged: r.try_get("tagged")?,
        };
        if file.video && !file.tagged {
            loose.push((key, file));
        } else {
            groups.entry(key).or_default().push(file);
        }
    }
    fold_untagged(&mut groups);
    let (beside, nowhere) = place_videos(&mut groups, loose);
    let mut albums_in_dir = HashMap::<String, HashSet<String>>::new();
    for (key, files) in &groups {
        for file in files {
            albums_in_dir
                .entry(album_dir(&file.rel_path).to_string())
                .or_default()
                .insert(key.clone());
        }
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
                                 release_mbid, release_group_mbid, release_type, cover_id, \
                                 artist_name) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (library_id, album_key) DO UPDATE SET \
               title = excluded.title, album_artist_id = excluded.album_artist_id, \
               artist_name = excluded.artist_name, \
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
        .bind(&artist)
        .fetch_one(&mut *db)
        .await?;
        let videos = beside.get(key).map(Vec::as_slice).unwrap_or_default();
        let ids: Vec<i64> = files.iter().chain(videos).map(|f| f.id).collect();
        sqlx::query("UPDATE files SET album_id = $1 WHERE id = ANY($2)")
            .bind(album_id)
            .bind(&ids)
            .execute(&mut *db)
            .await?;
        // A video in the album's own group is a track. One found beside it is a track only
        // when it is numbered like one.
        let extra: Vec<i64> = videos
            .iter()
            .filter(|v| !v.numbered)
            .map(|v| v.id)
            .collect();
        sqlx::query("UPDATE files SET extra = (id = ANY($2)) WHERE id = ANY($1) AND video")
            .bind(&ids)
            .bind(&extra)
            .execute(&mut *db)
            .await?;
    }
    let ids: Vec<i64> = nowhere.iter().map(|f| f.id).collect();
    sqlx::query("UPDATE files SET album_id = NULL, extra = true WHERE id = ANY($1)")
        .bind(&ids)
        .execute(&mut *db)
        .await?;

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
    show_names(&mut *db).await
}

/// Gives every artist the name they are shown under: the one somebody chose, or else the one on
/// their newest album. Albums without a year come last, and the one added most recently wins a tie.
pub async fn show_names(db: &mut PgConnection) -> Result<(), sqlx::Error> {
    let rows: Vec<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT ar.id, ar.name, coalesce(ar.name_choice, \
           (SELECT a.artist_name FROM albums a \
            WHERE a.album_artist_id = ar.id AND a.missing_since IS NULL \
              AND a.artist_name IS NOT NULL \
            ORDER BY a.year DESC NULLS LAST, a.added_at DESC, a.id DESC LIMIT 1)) \
         FROM artists ar",
    )
    .fetch_all(&mut *db)
    .await?;
    for (id, name, shown) in rows {
        let Some(shown) = shown.filter(|s| *s != name) else {
            continue;
        };
        sqlx::query("UPDATE artists SET name = $2, sort_name = $3, name_key = $4 WHERE id = $1")
            .bind(id)
            .bind(&shown)
            .bind(sort_name(&shown))
            .bind(name_key(&shown))
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, artist: Option<&str>, release: Option<&str>) -> File {
        File {
            id: 0,
            rel_path: path.into(),
            album_title: "Reise, Reise".into(),
            album_artist: artist.map(Into::into),
            album_artist_mbid: None,
            artist: None,
            year: None,
            release_mbid: release.map(Into::into),
            release_group_mbid: None,
            release_type: None,
            compilation: false,
            image_id: None,
            video: false,
            numbered: false,
            tagged: true,
        }
    }

    #[test]
    fn a_video_goes_with_the_album_in_its_folder() {
        let video = |path: &str, numbered: bool| File {
            video: true,
            numbered,
            tagged: false,
            ..file(path, None, None)
        };
        let mut groups = BTreeMap::new();
        groups.insert(
            "mb:one".to_string(),
            vec![file("A/01.flac", None, Some("one"))],
        );
        let loose = vec![
            (
                "t:a".to_string(),
                video("A/Videos/Sacred (video).mp4", false),
            ),
            ("t:b".to_string(), video("B/Live.mp4", false)),
        ];
        let (beside, nowhere) = place_videos(&mut groups, loose);
        assert_eq!(beside["mb:one"].len(), 1);
        assert!(nowhere.is_empty());
        // A folder of videos alone is an album of its own.
        assert_eq!(keys(&groups), [("mb:one", 1), ("t:b", 1)]);
    }

    fn keys(groups: &BTreeMap<String, Vec<File>>) -> Vec<(&str, usize)> {
        groups.iter().map(|(k, v)| (k.as_str(), v.len())).collect()
    }

    #[test]
    fn a_track_without_tags_joins_the_tagged_album_in_its_folder() {
        let mut groups = BTreeMap::new();
        groups.insert(
            "mb:one".to_string(),
            vec![
                file("R/01.flac", Some("Rammstein"), Some("one")),
                file("R/02.flac", Some("Rammstein"), Some("one")),
            ],
        );
        groups.insert("t:loose".to_string(), vec![file("R/00.flac", None, None)]);
        fold_untagged(&mut groups);
        assert_eq!(keys(&groups), [("mb:one", 3)]);
    }

    #[test]
    fn other_albums_are_left_alone() {
        let tagged = |path: &str, release: &str| file(path, Some("Rammstein"), Some(release));
        // A different folder, a different artist, or two tagged albums to choose from.
        for (loose, others) in [
            (file("S/00.flac", None, None), vec![]),
            (file("R/00.flac", Some("Someone else"), None), vec![]),
            (
                file("R/00.flac", None, None),
                vec![tagged("R/03.flac", "two")],
            ),
        ] {
            let mut groups = BTreeMap::new();
            groups.insert("mb:one".to_string(), vec![tagged("R/01.flac", "one")]);
            if !others.is_empty() {
                groups.insert("mb:two".to_string(), others);
            }
            groups.insert("t:loose".to_string(), vec![loose]);
            let before = groups.len();
            fold_untagged(&mut groups);
            assert_eq!(groups.len(), before);
        }
    }
}
