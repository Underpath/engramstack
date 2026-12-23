//! What a person wants to hear about: which artists are tracked for them, which kinds of
//! release they care about, and what counts as new.

use serde::{Deserialize, Serialize};
use sqlx::PgPool;

pub const TYPES: [&str; 3] = ["album", "ep", "single"];
pub const EXTRAS: [&str; 10] = [
    "compilation",
    "soundtrack",
    "remix",
    "demo",
    "dj-mix",
    "mixtape/street",
    "spokenword",
    "interview",
    "audiobook",
    "field recording",
];

/// The settings in force for one person and artist.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Prefs {
    pub types: Vec<String>,
    pub extras: Vec<String>,
    pub studio: bool,
    pub live: bool,
    pub follow: bool,
    pub notify: bool,
    pub upgrades: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            types: vec!["album".into()],
            extras: Vec::new(),
            studio: true,
            live: false,
            follow: true,
            notify: true,
            upgrades: true,
        }
    }
}

/// What one level changes. Anything absent comes from the level above.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct Overrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extras: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notify: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upgrades: Option<bool>,
}

impl Overrides {
    /// Drops values that name no known release type.
    pub fn tidy(mut self) -> Self {
        if let Some(t) = &mut self.types {
            t.retain(|v| TYPES.contains(&v.as_str()));
        }
        if let Some(t) = &mut self.extras {
            t.retain(|v| EXTRAS.contains(&v.as_str()));
        }
        self
    }

    /// Only what differs from the usual settings, so that a switch put back leaves no trace.
    pub fn differing(mut self, usual: &Prefs) -> Self {
        let same = |a: &[String], b: &[String]| {
            a.iter().all(|v| b.contains(v)) && b.iter().all(|v| a.contains(v))
        };
        self.types = self.types.filter(|v| !same(v, &usual.types));
        self.extras = self.extras.filter(|v| !same(v, &usual.extras));
        self.studio = self.studio.filter(|v| *v != usual.studio);
        self.live = self.live.filter(|v| *v != usual.live);
        self.follow = self.follow.filter(|v| *v != usual.follow);
        self.notify = self.notify.filter(|v| *v != usual.notify);
        self.upgrades = self.upgrades.filter(|v| *v != usual.upgrades);
        self
    }
}

impl Overrides {
    /// As `differing`, except that for an artist set aside, following is kept when it is on: it
    /// is the one way to say that the artist is still followed.
    pub fn differing_aside(self, usual: &Prefs, aside: bool) -> Self {
        let follow = self.follow;
        let mut out = self.differing(usual);
        if aside {
            out.follow = follow.filter(|f| *f);
        }
        out
    }
}

impl Prefs {
    pub fn with(&self, o: &Overrides) -> Self {
        Self {
            types: o.types.clone().unwrap_or_else(|| self.types.clone()),
            extras: o.extras.clone().unwrap_or_else(|| self.extras.clone()),
            studio: o.studio.unwrap_or(self.studio),
            live: o.live.unwrap_or(self.live),
            follow: o.follow.unwrap_or(self.follow),
            notify: o.notify.unwrap_or(self.notify),
            upgrades: o.upgrades.unwrap_or(self.upgrades),
        }
    }

    /// Whether a release group of these MusicBrainz types is one this person wants to see.
    pub fn shows(&self, primary: Option<&str>, secondary: &[String]) -> bool {
        let primary = primary.unwrap_or_default().to_lowercase();
        if !self.types.contains(&primary) {
            return false;
        }
        let secondary: Vec<String> = secondary.iter().map(|s| s.to_lowercase()).collect();
        let live = secondary.iter().any(|s| s == "live");
        if (live && !self.live) || (!live && !self.studio) {
            return false;
        }
        secondary
            .iter()
            .all(|s| s == "live" || self.extras.contains(s))
    }
}

/// MusicBrainz dates may be a year or a month only; the missing parts count as the first.
pub fn full_date(date: &str) -> String {
    match date.len() {
        4 => format!("{date}-01-01"),
        7 => format!("{date}-01"),
        _ => date.to_string(),
    }
}

/// Starts tracking the album artists of everyone's collections. "Various Artists" never is.
pub async fn track_artists(db: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO user_artists (user_id, artist_id) \
         SELECT DISTINCT m.user_id, ar.id FROM albums a \
           JOIN library_members m ON m.library_id = a.library_id \
           JOIN album_artists aa ON aa.album_id = a.id \
           JOIN artists ar ON ar.id = aa.artist_id \
         WHERE ar.name_key NOT IN ('various artists', 'unknown artist') \
           AND ar.mbid IS DISTINCT FROM '89ad4ac3-39f7-470e-963a-56509c546377' \
         ON CONFLICT DO NOTHING",
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Forgets artists with no album, unless someone added them by name.
pub const FORGET_ARTISTS: &str = "\
DELETE FROM artists a WHERE NOT EXISTS (SELECT 1 FROM albums WHERE album_artist_id = a.id) \
  AND NOT EXISTS (SELECT 1 FROM album_artists WHERE artist_id = a.id) \
  AND NOT EXISTS (SELECT 1 FROM user_artists u WHERE u.artist_id = a.id AND u.added)";

/// Takes albums that have turned up in a collection off that person's wishlist.
pub async fn clear_wishlist(db: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "WITH got AS ( \
           UPDATE release_group_state s SET wishlisted = false \
           WHERE s.wishlisted AND NOT s.wished_owned AND EXISTS ( \
             SELECT 1 FROM albums a \
               JOIN library_members lm ON lm.library_id = a.library_id AND lm.user_id = s.user_id \
               JOIN album_matches m ON m.album_id = a.id \
             WHERE a.missing_since IS NULL AND m.release_group_id = s.release_group_id) \
           RETURNING s.user_id, s.release_group_id) \
         INSERT INTO state_events (user_id, release_group_id, what) \
         SELECT user_id, release_group_id, 'Added to your collection and taken off the wishlist' \
         FROM got",
    )
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secondary(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn levels_override_one_another() {
        let person = Prefs::default().with(&Overrides {
            types: Some(vec!["album".into(), "ep".into()]),
            notify: Some(false),
            ..Overrides::default()
        });
        let artist = person.with(&Overrides {
            notify: Some(true),
            live: Some(true),
            ..Overrides::default()
        });
        assert_eq!(artist.types, ["album", "ep"]);
        assert!(artist.notify && artist.live && artist.follow && !person.live);
    }

    #[test]
    fn release_types_are_filtered() {
        let p = Prefs::default();
        assert!(p.shows(Some("Album"), &[]));
        assert!(!p.shows(Some("EP"), &[]));
        assert!(!p.shows(None, &[]));
        assert!(!p.shows(Some("Album"), &secondary(&["Live"])));
        assert!(!p.shows(Some("Album"), &secondary(&["Compilation"])));
        let live = p.with(&Overrides {
            live: Some(true),
            studio: Some(false),
            ..Overrides::default()
        });
        assert!(live.shows(Some("Album"), &secondary(&["Live"])));
        assert!(!live.shows(Some("Album"), &[]));
        assert!(!live.shows(Some("Album"), &secondary(&["Live", "Compilation"])));
    }

    #[test]
    fn partial_dates_count_from_the_first() {
        assert_eq!(full_date("2027"), "2027-01-01");
        assert_eq!(full_date("2027-03"), "2027-03-01");
        assert_eq!(full_date("2027-03-09"), "2027-03-09");
    }
}
