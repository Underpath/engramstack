//! A Subsonic (or OpenSubsonic) server as a source of albums. Read-only: the only calls made
//! list albums, list their songs and fetch cover pictures. Audio is never requested.
//!
//! Everything the server returns is treated like a tag or file from disk: hostile until
//! cleaned and bounded.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use md5::{Digest, Md5};
use reqwest::{Url, redirect};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::Sha256;

use crate::{
    AppState, images,
    scan::{self, Outcome, tags::Tags, tags::clean, walk::Stat},
};

const PAGE: usize = 500;
const MAX_ALBUMS: usize = 100_000;
const MAX_JSON: u64 = 20 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    /// The server refused the name or password.
    Refused,
    NotFound,
    /// Unreachable, or an answer that makes no sense.
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused => f.write_str("The server did not accept that name and password."),
            Self::NotFound => f.write_str("The server no longer has that item."),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// The server address as typed, checked and tidied.
pub fn server_url(input: &str) -> Result<String, String> {
    let url = Url::parse(input.trim())
        .map_err(|_| "Enter the server address, such as http://music.lan:4747".to_string())?;
    let plain = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if !plain {
        return Err("Enter an http or https address, without a name, password or query.".into());
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(rename = "subsonic-response")]
    response: Response<T>,
}

#[derive(Deserialize)]
struct Response<T> {
    status: String,
    error: Option<ServerError>,
    #[serde(flatten)]
    body: Option<T>,
}

#[derive(Deserialize)]
struct ServerError {
    #[serde(default)]
    code: i32,
}

#[derive(Deserialize)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlbumList {
    album_list2: Albums,
}

#[derive(Deserialize)]
struct Albums {
    #[serde(default)]
    album: Vec<Album>,
}

#[derive(Deserialize)]
struct OneAlbum {
    album: Album,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub id: String,
    name: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    year: Option<i32>,
    cover_art: Option<String>,
    created: Option<String>,
    music_brainz_id: Option<String>,
    #[serde(default)]
    is_compilation: bool,
    #[serde(default)]
    release_types: Vec<String>,
    #[serde(default)]
    song: Vec<Song>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Song {
    id: String,
    title: Option<String>,
    artist: Option<String>,
    display_artist: Option<String>,
    display_composer: Option<String>,
    track: Option<i32>,
    disc_number: Option<i32>,
    year: Option<i32>,
    duration: Option<i64>,
    suffix: Option<String>,
    music_brainz_id: Option<String>,
}

pub struct Server {
    http: reqwest::Client,
    url: String,
    username: String,
    password: String,
}

impl Server {
    pub fn new(url: &str, username: &str, password: &str) -> anyhow::Result<Self> {
        Ok(Self {
            // A redirect could send the signed request somewhere else.
            http: reqwest::Client::builder()
                .redirect(redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(60))
                .build()?,
            url: url.to_string(),
            username: username.to_string(),
            password: password.to_string(),
        })
    }

    async fn request(
        &self,
        method: &str,
        query: &[(&str, &str)],
        limit: u64,
    ) -> Result<(bool, Vec<u8>), Error> {
        let salt: String = rand::random::<[u8; 8]>()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let token: String = Md5::digest(format!("{}{salt}", self.password))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        // The address holds the signature, so it is left out of every error.
        let unreachable = |e: reqwest::Error| {
            Error::Failed(format!("Cannot reach the server: {}.", e.without_url()))
        };
        let mut response = self
            .http
            .get(format!("{}/rest/{method}", self.url))
            .query(&[
                ("u", self.username.as_str()),
                ("t", &token),
                ("s", &salt),
                ("v", "1.16.1"),
                ("c", "engramstack"),
                ("f", "json"),
            ])
            .query(query)
            .send()
            .await
            .map_err(unreachable)?;
        if !response.status().is_success() {
            return Err(Error::Failed(format!(
                "The server answered {}. Is the address right?",
                response.status()
            )));
        }
        let json = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("json"));
        let too_large = || Error::Failed("The server's answer is too large.".into());
        if response.content_length().is_some_and(|n| n > limit) {
            return Err(too_large());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(unreachable)? {
            if (body.len() + chunk.len()) as u64 > limit {
                return Err(too_large());
            }
            body.extend_from_slice(&chunk);
        }
        Ok((json, body))
    }

    fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<Option<T>, Error> {
        let envelope: Envelope<T> = serde_json::from_slice(body)
            .map_err(|_| Error::Failed("This does not look like a Subsonic server.".into()))?;
        let response = envelope.response;
        if response.status == "ok" {
            return Ok(response.body);
        }
        Err(match response.error.map(|e| e.code) {
            Some(40 | 41 | 44 | 50) => Error::Refused,
            Some(70) => Error::NotFound,
            code => Error::Failed(format!(
                "The server reported error {}.",
                code.unwrap_or_default()
            )),
        })
    }

    async fn get<T: DeserializeOwned>(
        &self,
        method: &str,
        query: &[(&str, &str)],
    ) -> Result<T, Error> {
        let (_, body) = self.request(method, query, MAX_JSON).await?;
        Self::parse(&body)?
            .ok_or_else(|| Error::Failed("The server's answer is incomplete.".into()))
    }

    /// Checks the address, name and password.
    pub async fn ping(&self) -> Result<(), Error> {
        let (_, body) = self.request("ping", &[], MAX_JSON).await?;
        Self::parse::<Nothing>(&body).map(|_| ())
    }

    async fn albums(&self) -> Result<Vec<Album>, Error> {
        let mut all = Vec::new();
        while all.len() < MAX_ALBUMS {
            let offset = all.len().to_string();
            let page: AlbumList = self
                .get(
                    "getAlbumList2",
                    &[
                        ("type", "alphabeticalByName"),
                        ("size", &PAGE.to_string()),
                        ("offset", &offset),
                    ],
                )
                .await?;
            let count = page.album_list2.album.len();
            all.extend(page.album_list2.album);
            if count < PAGE {
                return Ok(all);
            }
        }
        Err(Error::Failed("The server lists too many albums.".into()))
    }

    async fn album(&self, id: &str) -> Result<Album, Error> {
        Ok(self.get::<OneAlbum>("getAlbum", &[("id", id)]).await?.album)
    }

    async fn cover(&self, id: &str, max_bytes: u64) -> Result<Vec<u8>, Error> {
        // One byte more than allowed, so that "too large" can be told from a failure.
        let (json, body) = self
            .request("getCoverArt", &[("id", id)], max_bytes.saturating_add(1))
            .await?;
        if json {
            Self::parse::<Nothing>(&body)?;
            return Err(Error::NotFound);
        }
        Ok(body)
    }
}

/// An ID from the server, made safe to use as part of a path.
fn part(id: &str) -> String {
    id.chars()
        .filter(|c| !c.is_control())
        .map(|c| if matches!(c, '/' | '\\') { '_' } else { c })
        .take(200)
        .collect()
}

fn text(s: &Option<String>) -> Option<String> {
    s.as_deref().and_then(clean)
}

fn mbid(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .filter(|s| {
            s.len() == 36
                && s.char_indices().all(|(i, c)| match i {
                    8 | 13 | 18 | 23 => c == '-',
                    _ => c.is_ascii_hexdigit(),
                })
        })
        .map(str::to_ascii_lowercase)
}

/// A short fingerprint, used to tell whether something has changed since last time.
fn fingerprint(parts: &[&str]) -> i64 {
    let mut hash = Sha256::new();
    for p in parts {
        hash.update(p.as_bytes());
        hash.update([0]);
    }
    let digest = hash.finalize();
    i64::from_be_bytes(std::array::from_fn(|i| digest[i]))
}

fn tags(album: &Album, song: &Song) -> Tags {
    let positive = |n: Option<i32>| n.filter(|n| (1..=9999).contains(n));
    let types: Vec<&str> = album
        .release_types
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    Tags {
        title: text(&song.title),
        artist: text(&song.display_artist).or_else(|| text(&song.artist)),
        album: text(&album.name).or_else(|| text(&album.title)),
        album_artist: text(&album.artist),
        composer: text(&song.display_composer),
        release_mbid: mbid(&album.music_brainz_id),
        recording_mbid: mbid(&song.music_brainz_id),
        release_type: clean(&types.join(", ").to_lowercase()),
        compilation: album.is_compilation,
        year: positive(album.year.or(song.year)).filter(|y| *y >= 1000),
        track_no: positive(song.track),
        disc_no: positive(song.disc_number),
        duration_ms: song.duration.unwrap_or(0).clamp(0, 1_000_000) * 1000,
        format: text(&song.suffix).unwrap_or_default().to_ascii_uppercase(),
        ..Tags::default()
    }
}

struct Connection {
    url: String,
    username: String,
    password: Vec<u8>,
}

async fn connect(state: &AppState, library_id: i64) -> anyhow::Result<Result<Server, String>> {
    let (url, username, password): (String, String, Vec<u8>) =
        sqlx::query_as("SELECT url, username, password FROM libraries WHERE id = $1")
            .bind(library_id)
            .fetch_one(&state.db)
            .await?;
    let c = Connection {
        url,
        username,
        password,
    };
    let Some(password) = state.secret.open(&c.password) else {
        return Ok(Err(
            "The saved password cannot be read. Enter it again.".into()
        ));
    };
    Ok(Ok(Server::new(&c.url, &c.username, &password)?))
}

/// Brings one server library up to date. An unreachable server changes nothing.
pub async fn sync(
    state: &AppState,
    run_id: i64,
    library_id: i64,
    force: bool,
) -> anyhow::Result<Outcome> {
    let db = &state.db;
    let server = match connect(state, library_id).await? {
        Ok(s) => s,
        Err(why) => return Ok(Outcome::Aborted(why)),
    };
    let stop = |e: Error| Ok(Outcome::Aborted(format!("{e} Nothing was changed.")));
    let listed = match server.albums().await {
        Ok(a) => a,
        Err(e) => return stop(e),
    };

    let known = scan::known_files(db, library_id).await?;
    let (max_side, max_bytes): (i32, i64) =
        sqlx::query_as("SELECT max_image_side, max_image_bytes FROM instance_settings")
            .fetch_one(db)
            .await?;
    let caps = images::Caps {
        max_side: max_side.max(1) as u32,
        max_bytes: max_bytes.max(1) as u64,
    };

    // The whole listing is read before anything changes, so a server that fails halfway
    // cannot make half a collection disappear.
    let mut songs: HashMap<String, (i64, Tags)> = HashMap::new();
    let mut covers: HashMap<String, (i64, String)> = HashMap::new();
    for summary in &listed {
        let album = match server.album(&summary.id).await {
            Ok(a) => a,
            Err(Error::NotFound) => continue,
            Err(e) => return stop(e),
        };
        let dir = part(&album.id);
        for song in &album.song {
            let t = tags(&album, song);
            let stamp = fingerprint(&[&format!("{t:?}")]);
            songs.insert(format!("{dir}/{}", part(&song.id)), (stamp, t));
        }
        if let Some(art) = &album.cover_art {
            let stamp = fingerprint(&[art, album.created.as_deref().unwrap_or("")]);
            covers.insert(format!("{dir}/cover.jpg"), (stamp, art.clone()));
        }
    }

    sqlx::query("UPDATE scan_runs SET files_seen = $2 WHERE id = $1")
        .bind(run_id)
        .bind(songs.len() as i32)
        .execute(db)
        .await?;
    let vanished: Vec<&str> = known
        .keys()
        .filter(|p| !songs.contains_key(*p))
        .map(String::as_str)
        .collect();
    if !force
        && let Some(why) =
            scan::unsafe_removal(db, "tracks", known.len(), songs.len(), vanished.len()).await?
    {
        return Ok(Outcome::Aborted(why));
    }

    let mut read = 0;
    let total = songs.len();
    let mut progress = scan::Progress::new(run_id);
    for (checked, (rel, (stamp, t))) in songs.into_iter().enumerate() {
        progress.report(db, checked, read).await?;
        let stat = Stat {
            size: 0,
            mtime_ns: stamp,
        };
        if known.get(&rel).is_some_and(|(k, _)| *k == stat) {
            continue;
        }
        scan::mark_changed(db, library_id).await?;
        scan::store_file(state, library_id, &rel, stat, t, None, None).await?;
        read += 1;
    }
    progress.finish(db, total, read).await?;

    let known_covers = scan::known_covers(db, library_id).await?;
    for (rel, (stamp, art)) in &covers {
        let mut stat = Stat {
            size: 0,
            mtime_ns: *stamp,
        };
        if known_covers.get(rel) == Some(&stat) {
            continue;
        }
        let result = match server.cover(art, caps.max_bytes).await {
            Ok(bytes) => images::ingest(state, bytes, caps).await?,
            Err(Error::NotFound) => Err("The server has no picture for this album.".into()),
            // Tried again next time.
            Err(e) => {
                stat.size = -1;
                Err(e.to_string())
            }
        };
        scan::mark_changed(db, library_id).await?;
        scan::store_cover(db, library_id, rel, stat, result).await?;
    }
    let gone_covers: Vec<&str> = known_covers
        .keys()
        .filter(|p| !covers.contains_key(*p))
        .map(String::as_str)
        .collect();

    let lost: HashSet<i64> = vanished.iter().filter_map(|p| known[*p].1).collect();
    let removed = scan::apply(db, library_id, &vanished, &gone_covers, &lost).await?;
    sqlx::query("UPDATE scan_runs SET files_read = $2, files_removed = $3 WHERE id = $1")
        .bind(run_id)
        .bind(read)
        .bind(removed as i32)
        .execute(db)
        .await?;
    crate::mb::enqueue_new(db).await?;
    state.mb_wake.notify_one();
    state.cover_wake.notify_one();
    Ok(Outcome::Done)
}
