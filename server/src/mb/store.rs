//! Writing MusicBrainz data into the shared catalogue.

use sqlx::{PgConnection, PgPool};

use super::client::{Recording, Release, ReleaseGroup, credit_name};
use crate::scan::{albums::name_key, tags::clean};

fn text(s: &str) -> String {
    clean(s).unwrap_or_default()
}

fn optional(s: Option<&str>) -> Option<String> {
    s.and_then(clean)
}

async fn release_group(
    db: &mut PgConnection,
    group: &ReleaseGroup,
    artist: &str,
) -> Result<(), sqlx::Error> {
    let secondary: Vec<String> = group.secondary_types.iter().map(|s| text(s)).collect();
    sqlx::query(
        "INSERT INTO mb_release_groups \
           (id, title, artist_credit, primary_type, secondary_types, first_release_date) \
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (id) DO UPDATE SET \
           title = excluded.title, artist_credit = excluded.artist_credit, \
           primary_type = excluded.primary_type, secondary_types = excluded.secondary_types, \
           first_release_date = excluded.first_release_date",
    )
    .bind(&group.id)
    .bind(text(&group.title))
    .bind(artist)
    .bind(optional(group.primary_type.as_deref()))
    .bind(secondary)
    .bind(optional(group.first_release_date.as_deref()))
    .execute(db)
    .await?;
    Ok(())
}

/// A release group as listed for an artist, which comes without its credit line.
pub async fn listed_group(
    db: &mut PgConnection,
    group: &ReleaseGroup,
    artist: &str,
) -> Result<(), sqlx::Error> {
    let secondary: Vec<String> = group.secondary_types.iter().map(|s| text(s)).collect();
    sqlx::query(
        "INSERT INTO mb_release_groups \
           (id, title, artist_credit, primary_type, secondary_types, first_release_date) \
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (id) DO UPDATE SET \
           title = excluded.title, primary_type = excluded.primary_type, \
           secondary_types = excluded.secondary_types, \
           first_release_date = excluded.first_release_date",
    )
    .bind(&group.id)
    .bind(text(&group.title))
    .bind(artist)
    .bind(optional(group.primary_type.as_deref()))
    .bind(secondary)
    .bind(optional(group.first_release_date.as_deref()))
    .execute(db)
    .await?;
    Ok(())
}

/// Adds or refreshes one edition, without its tracks.
pub async fn edition(
    db: &mut PgConnection,
    release: &Release,
    group_id: &str,
) -> Result<(), sqlx::Error> {
    let links: Vec<&str> = release
        .relations
        .iter()
        .filter_map(|l| Some(l.url.as_ref()?.resource.as_str()))
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .take(40)
        .collect();
    let credits: Vec<serde_json::Value> = release
        .artist_credit
        .iter()
        .map(|c| serde_json::json!({"id": c.artist.id, "name": text(&c.artist.name)}))
        .collect();
    sqlx::query(
        "INSERT INTO mb_releases (id, release_group_id, title, artist_credit, date, country, \
           status, disambiguation, format, track_count, links, credits) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) ON CONFLICT (id) DO UPDATE SET \
           credits = excluded.credits, \
           links = CASE WHEN excluded.links = '[]' THEN mb_releases.links ELSE excluded.links END, \
           release_group_id = excluded.release_group_id, title = excluded.title, \
           artist_credit = excluded.artist_credit, date = excluded.date, \
           country = excluded.country, status = excluded.status, \
           disambiguation = excluded.disambiguation, format = excluded.format, \
           track_count = excluded.track_count",
    )
    .bind(&release.id)
    .bind(group_id)
    .bind(text(&release.title))
    .bind(text(&credit_name(&release.artist_credit)))
    .bind(optional(release.date.as_deref()))
    .bind(optional(release.country.as_deref()))
    .bind(optional(release.status.as_deref()))
    .bind(optional(release.disambiguation.as_deref()))
    .bind(optional(release.format().as_deref()))
    .bind(release.track_count())
    .bind(sqlx::types::Json(links))
    .bind(sqlx::types::Json(credits))
    .execute(db)
    .await?;
    Ok(())
}

fn note(recording: Option<&Recording>) -> Option<String> {
    recording
        .and_then(|r| r.disambiguation.as_deref())
        .and_then(clean)
}

/// Stores an edition's tracks. Those already stored by a full lookup, which also knows the
/// composers, only gain the recordings' notes. Video discs are not music anyone could be missing.
pub async fn tracks(db: &mut PgConnection, release: &Release) -> Result<(), sqlx::Error> {
    let known: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mb_tracks WHERE release_id = $1)")
            .bind(&release.id)
            .fetch_one(&mut *db)
            .await?;
    if known {
        for (index, medium) in release.media.iter().enumerate() {
            let number = medium.position.unwrap_or(index as i32 + 1);
            for track in medium.pregap.iter().chain(&medium.tracks) {
                sqlx::query(
                    "UPDATE mb_tracks SET note = $4 \
                     WHERE release_id = $1 AND medium = $2 AND position = $3",
                )
                .bind(&release.id)
                .bind(number)
                .bind(track.position)
                .bind(note(track.recording.as_ref()))
                .execute(&mut *db)
                .await?;
            }
        }
        return Ok(());
    }
    for (index, medium) in release.media.iter().enumerate() {
        if matches!(
            medium.format.as_deref(),
            Some("DVD" | "DVD-Video" | "Blu-ray" | "VHS" | "LaserDisc" | "Data CD" | "CD-ROM")
        ) {
            continue;
        }
        let number = medium.position.unwrap_or(index as i32 + 1);
        for track in medium.pregap.iter().chain(&medium.tracks) {
            if track.recording.as_ref().is_some_and(|r| r.video) {
                continue;
            }
            sqlx::query(
                "INSERT INTO mb_tracks \
                   (release_id, medium, position, recording_id, title, length_ms, note) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING",
            )
            .bind(&release.id)
            .bind(number)
            .bind(track.position)
            .bind(track.recording.as_ref().map(|r| r.id.as_str()))
            .bind(text(&track.title))
            .bind(track.length)
            .bind(note(track.recording.as_ref()))
            .execute(&mut *db)
            .await?;
        }
    }
    Ok(())
}

/// Stores a release looked up in full. It must belong to a release group.
pub async fn full_release(db: &PgPool, release: &Release) -> Result<(), sqlx::Error> {
    let Some(group) = &release.release_group else {
        return Err(sqlx::Error::Protocol("release without a group".into()));
    };
    let mut tx = db.begin().await?;
    let artist = text(&credit_name(&release.artist_credit));
    release_group(&mut tx, group, &artist).await?;
    edition(&mut tx, release, &group.id).await?;
    sqlx::query("DELETE FROM mb_tracks WHERE release_id = $1")
        .bind(&release.id)
        .execute(&mut *tx)
        .await?;
    for (index, medium) in release.media.iter().enumerate() {
        let number = medium.position.unwrap_or(index as i32 + 1);
        for track in medium.pregap.iter().chain(&medium.tracks) {
            sqlx::query(
                "INSERT INTO mb_tracks \
                   (release_id, medium, position, recording_id, title, length_ms, composers, note) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT DO NOTHING",
            )
            .bind(&release.id)
            .bind(number)
            .bind(track.position)
            .bind(track.recording.as_ref().map(|r| r.id.as_str()))
            .bind(text(&track.title))
            .bind(track.length)
            .bind(
                track
                    .recording
                    .as_ref()
                    .and_then(|r| r.composers())
                    .and_then(|c| clean(&c)),
            )
            .bind(note(track.recording.as_ref()))
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await
}

/// Stores a release as a search gives it, leaving alone what is already known about its group.
/// The full lookup that follows adds the tracks, and the date the group first came out.
pub async fn summary(db: &PgPool, release: &Release) -> Result<(), sqlx::Error> {
    let Some(group) = &release.release_group else {
        return Err(sqlx::Error::Protocol("release without a group".into()));
    };
    let mut tx = db.begin().await?;
    let secondary: Vec<String> = group.secondary_types.iter().map(|s| text(s)).collect();
    sqlx::query(
        "INSERT INTO mb_release_groups (id, title, artist_credit, primary_type, secondary_types) \
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (id) DO NOTHING",
    )
    .bind(&group.id)
    .bind(text(&group.title))
    .bind(text(&credit_name(&release.artist_credit)))
    .bind(optional(group.primary_type.as_deref()))
    .bind(secondary)
    .execute(&mut *tx)
    .await?;
    edition(&mut tx, release, &group.id).await?;
    tx.commit().await
}

/// Gives the album's artist their MusicBrainz ID when the release clearly names them.
pub async fn identify_artist(
    db: &PgPool,
    album_id: i64,
    release: &Release,
) -> Result<(), sqlx::Error> {
    let [credit] = release.artist_credit.as_slice() else {
        return Ok(());
    };
    sqlx::query(
        "UPDATE artists SET mbid = $1 \
         WHERE id = (SELECT album_artist_id FROM albums WHERE id = $2) \
           AND mbid IS NULL AND name_key = ANY($3) \
           AND NOT EXISTS (SELECT 1 FROM artists WHERE mbid = $1)",
    )
    .bind(&credit.artist.id)
    .bind(album_id)
    .bind([name_key(&credit.artist.name), name_key(&credit.name)])
    .execute(db)
    .await?;
    Ok(())
}
