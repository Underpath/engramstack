//! Which of an album's songs are not on the release it is matched to.

use std::collections::{BTreeMap, HashSet};

use sqlx::{FromRow, PgPool};

use super::score::similarity;

/// A song of the album, or a track of a release.
#[derive(FromRow)]
pub struct Song {
    pub id: i64,
    pub release_id: String,
    pub title: String,
    pub duration_ms: Option<i64>,
    pub recording_id: Option<String>,
}

/// How likely it is that a file is a track, or nothing if it cannot be.
fn likeness(file: &Song, track: &Song) -> Option<f64> {
    if file.recording_id.is_some() && file.recording_id == track.recording_id {
        return Some(10.0);
    }
    let title = similarity(&file.title, &track.title);
    let same_words = file.title.to_lowercase() == track.title.to_lowercase();
    let bonus = if same_words { 0.5 } else { 0.0 };
    let apart = match (file.duration_ms, track.duration_ms) {
        (Some(a), Some(b)) => (a - b).abs() as f64 / 1000.0,
        _ => return (title >= 0.9).then_some(title + bonus),
    };
    // Titles are often written differently, so the closer the length, the less they must agree.
    let (a, b) = (file.title.to_lowercase(), track.title.to_lowercase());
    let contained = a.starts_with(&b) || b.starts_with(&a) || a.contains(&b) || b.contains(&a);
    let fits = (title >= 0.9 && apart <= 15.0)
        || (title >= 0.6 && apart <= 5.0)
        || ((title >= 0.45 || contained) && apart <= 2.0);
    fits.then(|| title + bonus + (1.0 - apart.min(15.0) / 15.0))
}

/// The files that are tracks of a release, or nothing unless every one of its tracks is there.
fn paired(files: &[Song], tracks: &[Song]) -> Option<HashSet<i64>> {
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (f, file) in files.iter().enumerate() {
        for (t, track) in tracks.iter().enumerate() {
            if let Some(score) = likeness(file, track) {
                pairs.push((score, f, t));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let (mut used, mut found) = (HashSet::new(), HashSet::new());
    for (_, f, t) in pairs {
        if !used.contains(&f) && !found.contains(&t) {
            used.insert(f);
            found.insert(t);
        }
    }
    (!tracks.is_empty() && found.len() == tracks.len())
        .then(|| used.into_iter().map(|f| files[f].id).collect())
}

/// Sorts an album's songs into tracks and extras. Songs stay tracks unless every track of the
/// release, or of one of its editions when which one is not known, is among them.
pub async fn sort(db: &PgPool, album_id: i64) -> Result<(), sqlx::Error> {
    let files: Vec<Song> = sqlx::query_as(
        "SELECT id, '' AS release_id, coalesce(title, '') AS title, duration_ms, \
                lower(recording_mbid) AS recording_id \
         FROM files WHERE album_id = $1 AND NOT video AND moved IS NOT TRUE ORDER BY id",
    )
    .bind(album_id)
    .fetch_all(db)
    .await?;
    let tracks: Vec<Song> = sqlx::query_as(
        "SELECT 0::bigint AS id, t.release_id, t.title, t.length_ms::bigint AS duration_ms, \
                t.recording_id \
         FROM album_matches m JOIN mb_releases r ON r.release_group_id = m.release_group_id \
           JOIN mb_tracks t ON t.release_id = r.id \
         WHERE m.album_id = $1 AND m.state = 'matched' \
           AND (m.release_id IS NULL OR r.id = m.release_id) \
         ORDER BY t.release_id, t.medium, t.position",
    )
    .bind(album_id)
    .fetch_all(db)
    .await?;
    let mut editions = BTreeMap::<String, Vec<Song>>::new();
    for track in tracks {
        editions
            .entry(track.release_id.clone())
            .or_default()
            .push(track);
    }
    let whole: Vec<HashSet<i64>> = editions
        .values()
        .filter_map(|tracks| paired(&files, tracks))
        .collect();
    // With several editions, a song on any of them is a track, whole or not.
    let on_a_release = |file: &Song| {
        if editions.len() == 1 {
            whole.iter().any(|found| found.contains(&file.id))
        } else {
            editions
                .values()
                .flatten()
                .any(|track| likeness(file, track).is_some())
        }
    };
    let extras: Vec<i64> = files
        .iter()
        .filter(|file| !whole.is_empty() && !on_a_release(file))
        .map(|file| file.id)
        .collect();
    sqlx::query("UPDATE files SET extra = (id = ANY($2)) WHERE album_id = $1 AND NOT video")
        .bind(album_id)
        .bind(&extras)
        .execute(db)
        .await?;
    sqlx::query(
        "UPDATE album_matches SET extras_sorted = true, track_count = \
           (SELECT count(*) FROM files WHERE album_id = $1 AND NOT is_extra) \
         WHERE album_id = $1",
    )
    .bind(album_id)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: i64, title: &str, seconds: i64) -> Song {
        Song {
            id,
            release_id: String::new(),
            title: title.into(),
            duration_ms: Some(seconds * 1000),
            recording_id: None,
        }
    }

    #[test]
    fn songs_pair_despite_differing_titles_and_other_versions_stay_out() {
        let files = [
            song(1, "No One Knows", 278),
            song(2, "First It Giveth Number One", 198),
            song(3, "Song for the Deaf", 402),
            song(4, "No One Knows (Studio Version)", 255),
        ];
        let tracks = [
            song(0, "No One Knows", 278),
            song(0, "First It Giveth", 198),
            song(
                0,
                "A Song for the Deaf / Feel Good Hit of the Summer (reprise)",
                402,
            ),
        ];
        let mut found: Vec<i64> = paired(&files, &tracks).unwrap().into_iter().collect();
        found.sort_unstable();
        assert_eq!(found, [1, 2, 3]);
    }

    #[test]
    fn nothing_is_an_extra_while_a_track_is_missing() {
        let files = [song(1, "One", 100), song(2, "Bonus", 90)];
        let tracks = [song(0, "One", 100), song(0, "Two", 120)];
        assert!(paired(&files, &tracks).is_none());
    }
}
