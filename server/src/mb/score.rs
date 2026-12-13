//! Deciding how well a MusicBrainz release fits the files on disk.

use super::client::{Release, credit_name};
use crate::scan::albums::{VARIOUS, name_key};

const EDITION_WORDS: [&str; 9] = [
    "remaster",
    "edition",
    "deluxe",
    "expanded",
    "anniversary",
    "version",
    "bonus",
    "disc",
    "cd ",
];

/// Drops endings such as "(Deluxe Edition)" or "[2011 Remaster]".
pub fn plain_title(title: &str) -> &str {
    let trimmed = title.trim_end();
    let open = match trimmed.chars().last() {
        Some(')') => '(',
        Some(']') => '[',
        _ => return trimmed,
    };
    let Some(at) = trimmed.rfind(open) else {
        return trimmed;
    };
    let inside = trimmed[at..].to_lowercase();
    let rest = trimmed[..at].trim_end();
    if !rest.is_empty() && EDITION_WORDS.iter().any(|w| inside.contains(w)) {
        plain_title(rest)
    } else {
        trimmed
    }
}

fn normalise(s: &str) -> String {
    let spaced: String = plain_title(s)
        .to_lowercase()
        .replace('&', " and ")
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '‘' | '`'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let out = name_key(&spaced);
    // Titles such as "()" or "+" would otherwise all look alike.
    if out.is_empty() { name_key(s) } else { out }
}

/// 1 for the same text, falling towards 0 with the number of edits between them.
pub fn similarity(a: &str, b: &str) -> f64 {
    let a: Vec<char> = normalise(a).chars().take(200).collect();
    let b: Vec<char> = normalise(b).chars().take(200).collect();
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 1.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let substitute = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(diagonal + 1);
        }
    }
    1.0 - row[b.len()] as f64 / longest as f64
}

pub struct Local {
    pub title: String,
    pub artist: String,
    /// In playing order.
    pub tracks: Vec<String>,
}

impl Local {
    /// The artist to search for, when the files name one.
    pub fn searchable_artist(&self) -> Option<&str> {
        (self.artist != "Unknown artist").then_some(self.artist.as_str())
    }
}

/// How well the title, artist and number of tracks agree, from 0 to 1.
pub fn summary_score(local: &Local, release: &Release) -> f64 {
    let title = similarity(&local.title, &release.title);
    let artist = artist_similarity(local, release);
    let have = local.tracks.len() as f64;
    let count = (1.0 - (f64::from(release.track_count()) - have).abs() / have.max(1.0)).max(0.0);
    0.4 * title + 0.3 * artist + 0.3 * count
}

fn artist_similarity(local: &Local, release: &Release) -> f64 {
    let credit = credit_name(&release.artist_credit);
    let mut best = similarity(&local.artist, &credit);
    // Files often name only the first of several credited artists.
    if let Some(first) = release.artist_credit.first() {
        best = best.max(similarity(&local.artist, &first.name));
    }
    best
}

/// True when a release is certain enough to accept without asking anyone.
pub fn certain(local: &Local, release: &Release) -> bool {
    let tracks: Vec<&str> = release
        .media
        .iter()
        .flat_map(|m| m.tracks.iter().map(|t| t.title.as_str()))
        .collect();
    if local.artist == VARIOUS && local.tracks.len() < 3 {
        return false;
    }
    if tracks.len() != local.tracks.len() || tracks.is_empty() {
        return false;
    }
    let mean = local
        .tracks
        .iter()
        .zip(&tracks)
        .map(|(a, b)| similarity(a, b))
        .sum::<f64>()
        / tracks.len() as f64;
    similarity(&local.title, &release.title) >= 0.92
        && artist_similarity(local, release) >= 0.9
        && mean >= 0.85
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edition_endings_and_punctuation_are_ignored() {
        assert_eq!(plain_title("OK Computer (Deluxe Edition)"), "OK Computer");
        assert_eq!(plain_title("Heroes [2017 Remaster]"), "Heroes");
        assert_eq!(plain_title("Sign (O) the Times"), "Sign (O) the Times");
        assert_eq!(
            plain_title("(What's the Story) Morning Glory?"),
            "(What's the Story) Morning Glory?"
        );
        assert_eq!(similarity("Don’t Stop & Go", "Dont Stop and Go"), 1.0);
        assert!(similarity("Kid A", "Amnesiac") < 0.5);
        assert!(similarity("()", "+") < 1.0);
    }
}
