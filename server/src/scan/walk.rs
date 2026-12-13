//! Listing a library folder. Symlinks are never followed, so a scan cannot leave the folder.

use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    time::UNIX_EPOCH,
};

use super::albums::{album_dir, parent};

const AUDIO: &[&str] = &[
    "flac", "mp3", "m4a", "m4b", "mp4", "aac", "ogg", "oga", "opus", "spx", "wav", "aif", "aiff",
    "wv", "ape", "mpc", "dsf", "dff",
];
const COVER_STEMS: &[&str] = &["cover", "folder", "front"];
const COVER_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stat {
    pub size: i64,
    pub mtime_ns: i64,
}

#[derive(Default)]
pub struct Walk {
    pub audio: BTreeMap<String, Stat>,
    pub covers: BTreeMap<String, Stat>,
    pub skipped: Vec<String>,
    /// Directories or entries that could not be read.
    pub errors: usize,
}

/// Lower is better; `None` if the file is not a folder cover.
pub fn cover_rank(rel_path: &str) -> Option<usize> {
    let name = rel_path.rsplit('/').next()?.to_ascii_lowercase();
    let (stem, ext) = name.rsplit_once('.')?;
    if !COVER_EXTS.contains(&ext) {
        return None;
    }
    COVER_STEMS.iter().position(|s| *s == stem)
}

pub fn walk(root: &Path) -> Walk {
    let mut out = Walk::default();
    let note = |list: &mut Vec<String>, text: String| {
        if list.len() < 200 {
            list.push(text);
        }
    };
    let entries = walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        // Hidden and NAS housekeeping folders hold no music.
        .filter_entry(|e| {
            e.depth() == 0 || {
                let n = e.file_name().to_string_lossy();
                !(n.starts_with('.') || n == "@eaDir" || n == "#recycle")
            }
        });
    for entry in entries {
        let Ok(entry) = entry else {
            out.errors += 1;
            continue;
        };
        if entry.file_type().is_dir() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        if entry.file_type().is_symlink() {
            note(
                &mut out.skipped,
                format!("{}: symlinks are not followed", rel.display()),
            );
            continue;
        }
        let Some(rel) = rel.to_str() else {
            note(
                &mut out.skipped,
                format!("{}: the file name is not valid UTF-8", rel.display()),
            );
            continue;
        };
        let ext = rel
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        let is_audio = AUDIO.contains(&ext.as_str());
        if !is_audio && cover_rank(rel).is_none() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            out.errors += 1;
            continue;
        };
        let stat = Stat {
            size: i64::try_from(meta.len()).unwrap_or(i64::MAX),
            mtime_ns: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_nanos()).ok())
                .unwrap_or(0),
        };
        let target = if is_audio {
            &mut out.audio
        } else {
            &mut out.covers
        };
        target.insert(rel.to_string(), stat);
    }
    // A cover sits with its tracks, or above its disc folders. A `front.png` anywhere else,
    // among the booklet scans say, can never be used, so it is not read or complained about.
    let albums: HashSet<&str> = out
        .audio
        .keys()
        .flat_map(|p| [parent(p), album_dir(p)])
        .collect();
    out.covers.retain(|p, _| albums.contains(parent(p)));
    out
}
