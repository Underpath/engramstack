//! Reading audio tags. Tag content is untrusted: it is cleaned and bounded here.

use std::path::Path;

use lofty::{
    config::ParseOptions,
    file::{AudioFile, TaggedFileExt},
    probe::Probe,
    tag::{ItemKey, Tag},
};

const MAX_TEXT: usize = 500;

#[derive(Default, Debug)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub album_artist_mbid: Option<String>,
    pub composer: Option<String>,
    pub release_mbid: Option<String>,
    pub release_group_mbid: Option<String>,
    pub recording_mbid: Option<String>,
    pub release_type: Option<String>,
    pub compilation: bool,
    pub year: Option<i32>,
    pub track_no: Option<i32>,
    pub disc_no: Option<i32>,
    pub duration_ms: i64,
    pub format: String,
    pub picture: Option<Vec<u8>>,
}

/// Removes control characters and caps the length.
pub fn clean(s: &str) -> Option<String> {
    let out: String = s
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect();
    let out = out.trim().to_string();
    (!out.is_empty()).then_some(out)
}

fn text(tag: &Tag, key: ItemKey) -> Option<String> {
    tag.get_string(key).and_then(clean)
}

fn joined(tag: &Tag, key: ItemKey) -> Option<String> {
    let values: Vec<&str> = tag.get_strings(key).collect();
    clean(&values.join(", "))
}

pub fn is_mbid(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn mbid(tag: &Tag, key: ItemKey) -> Option<String> {
    text(tag, key)
        .filter(|s| is_mbid(s))
        .map(|s| s.to_ascii_lowercase())
}

/// The leading number of values such as `3/12` or `1997-05-21`.
fn leading_number(s: &str) -> Option<i32> {
    let digits: String = s.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|n| (1..=9999).contains(n))
}

pub fn read(path: &Path) -> Result<Tags, String> {
    let file = Probe::open(path)
        .map_err(|e| format!("Cannot open the file: {e}"))?
        .options(ParseOptions::new())
        .guess_file_type()
        .map_err(|e| format!("Cannot read the file: {e}"))?
        .read()
        .map_err(|e| format!("Cannot read the tags: {e}"))?;

    let mut out = Tags {
        duration_ms: i64::try_from(file.properties().duration().as_millis()).unwrap_or(0),
        format: path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_uppercase())
            .unwrap_or_default(),
        ..Tags::default()
    };
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
        return Ok(out);
    };
    out.title = text(tag, ItemKey::TrackTitle);
    out.artist = joined(tag, ItemKey::TrackArtist);
    out.album = text(tag, ItemKey::AlbumTitle);
    out.album_artist = joined(tag, ItemKey::AlbumArtist);
    let artist_ids: Vec<&str> = tag
        .get_strings(ItemKey::MusicBrainzReleaseArtistId)
        .flat_map(|v| v.split(['/', ';']))
        .collect();
    // Only a single ID identifies a single artist.
    if let [one] = artist_ids.as_slice() {
        out.album_artist_mbid = clean(one)
            .filter(|s| is_mbid(s))
            .map(|s| s.to_ascii_lowercase());
    }
    out.composer = joined(tag, ItemKey::Composer);
    out.release_mbid = mbid(tag, ItemKey::MusicBrainzReleaseId);
    out.release_group_mbid = mbid(tag, ItemKey::MusicBrainzReleaseGroupId);
    out.recording_mbid = mbid(tag, ItemKey::MusicBrainzRecordingId);
    out.release_type = joined(tag, ItemKey::MusicBrainzReleaseType).map(|s| s.to_lowercase());
    out.compilation = matches!(tag.get_string(ItemKey::FlagCompilation), Some("1"));
    out.year = [
        ItemKey::OriginalReleaseDate,
        ItemKey::RecordingDate,
        ItemKey::Year,
        ItemKey::ReleaseDate,
    ]
    .into_iter()
    .find_map(|k| tag.get_string(k).and_then(leading_number))
    .filter(|y| *y >= 1000);
    out.track_no = tag
        .get_string(ItemKey::TrackNumber)
        .and_then(leading_number);
    out.disc_no = tag.get_string(ItemKey::DiscNumber).and_then(leading_number);
    // Prefer the front cover, else the first picture.
    let pictures = tag.pictures();
    out.picture = pictures
        .iter()
        .find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront)
        .or_else(|| pictures.first())
        .map(|p| p.data().to_vec());
    Ok(out)
}
