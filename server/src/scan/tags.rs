//! Reading audio tags. Tag content is untrusted: it is cleaned and bounded here.

use std::path::Path;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};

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
    /// The file has a moving picture as well as sound.
    pub video: bool,
}

/// Whether an MP4 file holds a track of pictures, going by the handlers its tracks name.
fn has_picture_track(path: &Path) -> std::io::Result<bool> {
    fn look(file: &mut File, from: u64, to: u64, depth: u8) -> std::io::Result<bool> {
        let mut at = from;
        while at.saturating_add(8) <= to {
            file.seek(SeekFrom::Start(at))?;
            let mut head = [0; 8];
            file.read_exact(&mut head)?;
            let mut size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
            let mut start = 8;
            if size == 1 {
                let mut long = [0; 8];
                file.read_exact(&mut long)?;
                size = u64::from_be_bytes(long);
                start = 16;
            } else if size == 0 {
                size = to - at;
            }
            if size < start || size > to - at {
                break;
            }
            match &head[4..] {
                b"moov" | b"trak" | b"mdia" if depth < 3 => {
                    if look(file, at + start, at + size, depth + 1)? {
                        return Ok(true);
                    }
                }
                b"hdlr" if depth == 3 => {
                    let mut body = [0; 12];
                    file.read_exact(&mut body)?;
                    if &body[8..] == b"vide" {
                        return Ok(true);
                    }
                }
                _ => {}
            }
            at += size;
        }
        Ok(false)
    }
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    look(&mut file, 0, length, 0)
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

/// Every value of a field, once each. Taggers often write one under two names, such as
/// `ALBUMARTIST` and `ALBUM ARTIST`, which would otherwise read as the name said twice.
fn joined(tag: &Tag, key: ItemKey) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let values: Vec<String> = tag
        .get_strings(key)
        .filter_map(clean)
        .filter(|v| seen.insert(v.to_lowercase()))
        .collect();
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
    // Only `mp4` is asked: some `m4a` audiobooks carry pictures for their chapters.
    out.video = out.format == "MP4" && has_picture_track(path).unwrap_or(false);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_mp4_is_a_video_when_a_track_holds_pictures() {
        fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let size = (body.len() as u32 + 8).to_be_bytes();
            [&size[..], kind, body].concat()
        }
        let movie = |handlers: &[&[u8; 4]]| {
            let tracks: Vec<u8> = handlers
                .iter()
                .flat_map(|h| {
                    let handler = atom(b"hdlr", &[&[0; 8][..], *h].concat());
                    atom(b"trak", &atom(b"mdia", &handler))
                })
                .collect();
            [atom(b"ftyp", b"mp42"), atom(b"moov", &tracks)].concat()
        };
        let path = std::env::temp_dir().join(format!("engramstack-mp4-{}", std::process::id()));
        for (handlers, video) in [(&[b"soun"][..], false), (&[b"soun", b"vide"][..], true)] {
            std::fs::write(&path, movie(handlers)).unwrap();
            assert_eq!(has_picture_track(&path).unwrap(), video);
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_value_written_twice_is_read_once() {
        let mut tag = Tag::new(lofty::tag::TagType::VorbisComments);
        for name in ["Voodoo Glow Skulls", "voodoo glow skulls ", "Someone Else"] {
            tag.push(lofty::tag::TagItem::new(
                ItemKey::AlbumArtist,
                lofty::tag::ItemValue::Text(name.into()),
            ));
        }
        assert_eq!(
            joined(&tag, ItemKey::AlbumArtist).as_deref(),
            Some("Voodoo Glow Skulls, Someone Else")
        );
    }
}
