pub mod api;
pub mod auth;
pub mod config;
pub mod discovery;
pub mod error;
pub mod identity;
pub mod images;
pub mod mb;
pub mod notify;
pub mod scan;
pub mod secret;
pub mod stores;
pub mod subsonic;

use std::{collections::HashMap, sync::Arc};

use sqlx::PgPool;
use tokio::sync::{Mutex, Notify};

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub cfg: Arc<config::Config>,
    pub secret: Arc<secret::Secret>,
    pub logins: Arc<Mutex<HashMap<String, auth::Attempts>>>,
    pub scan_wake: Arc<Notify>,
    /// Absent when no contact address is set.
    pub mb: Option<Arc<mb::client::Client>>,
    pub mb_wake: Arc<Notify>,
    pub cover_wake: Arc<Notify>,
}

impl AppState {
    pub fn new(db: PgPool, cfg: config::Config) -> anyhow::Result<Self> {
        let mb = match &cfg.musicbrainz_contact {
            Some(contact) => Some(Arc::new(mb::client::Client::new(
                contact,
                &cfg.musicbrainz_url,
                &cfg.coverart_url,
                &cfg.audiodb_url,
                cfg.musicbrainz_interval,
            )?)),
            None => None,
        };
        let secret = secret::Secret::load_or_create(&cfg.cache_dir.join("secret.key"))?;
        Ok(Self {
            mb,
            secret: Arc::new(secret),
            mb_wake: Default::default(),
            cover_wake: Default::default(),
            db,
            cfg: Arc::new(cfg),
            logins: Default::default(),
            scan_wake: Default::default(),
        })
    }
}

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");
