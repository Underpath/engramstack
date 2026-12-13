use std::{env, path::PathBuf, time::Duration};

use crate::mb::client;

pub struct Config {
    pub database_url: String,
    pub music_root: PathBuf,
    pub cache_dir: PathBuf,
    pub static_dir: PathBuf,
    pub bind: String,
    pub cookie_secure: bool,
    /// Executable started to decode untrusted images (normally this program).
    pub image_worker: PathBuf,
    /// How MusicBrainz can reach whoever runs this. Matching is off without it.
    pub musicbrainz_contact: Option<String>,
    pub musicbrainz_url: String,
    pub coverart_url: String,
    pub audiodb_url: String,
    /// Time between MusicBrainz requests. Their limit is one a second.
    pub musicbrainz_interval: Duration,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let var = |name: &str, default: &str| env::var(name).unwrap_or_else(|_| default.into());
        let database_url =
            env::var("DATABASE_URL").map_err(|_| anyhow::anyhow!("DATABASE_URL is not set"))?;
        Ok(Self {
            database_url,
            music_root: var("MUSIC_ROOT", "/music").into(),
            cache_dir: var("CACHE_DIR", "/cache").into(),
            static_dir: var("STATIC_DIR", "/app/web").into(),
            bind: var("BIND", "0.0.0.0:8080"),
            cookie_secure: var("COOKIE_SECURE", "false") == "true",
            image_worker: env::current_exe()?,
            musicbrainz_contact: env::var("MUSICBRAINZ_CONTACT")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            musicbrainz_url: var("MUSICBRAINZ_URL", client::MUSICBRAINZ),
            coverart_url: var("COVERART_URL", client::COVER_ART),
            audiodb_url: var("AUDIODB_URL", client::AUDIODB),
            musicbrainz_interval: Duration::from_millis(1100),
        })
    }
}
