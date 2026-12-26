//! The only code that talks to MusicBrainz and the Cover Art Archive.
//!
//! MusicBrainz allows one request a second per address and asks every application to identify
//! itself, so all requests go through one paced client.

use std::time::Duration;

use reqwest::{StatusCode, redirect};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::{sync::Mutex, time::Instant};

pub const MUSICBRAINZ: &str = "https://musicbrainz.org/ws/2";
/// `123` is TheAudioDB's published key for free use.
pub const AUDIODB: &str = "https://www.theaudiodb.com/api/v1/json/123";
pub const COVER_ART: &str = "https://coverartarchive.org";
/// More editions than this add nothing worth the requests.
const MAX_EDITIONS: usize = 300;
/// A release with every recording and work on it can be large, but not this large.
const MAX_JSON: u64 = 20 * 1024 * 1024;
const BUSY_PAUSE: Duration = Duration::from_secs(3);

#[derive(Debug)]
pub enum FetchError {
    NotFound,
    /// The service asked us to slow down. Always worth trying again.
    Busy,
    TooLarge,
    Failed(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("Not found."),
            Self::Busy => f.write_str("The service is busy."),
            Self::TooLarge => f.write_str("The response is too large."),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

#[derive(Deserialize, Default)]
pub struct ArtistRef {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
pub struct Credit {
    pub name: String,
    #[serde(default)]
    pub joinphrase: String,
    pub artist: ArtistRef,
}

pub fn credit_name(credits: &[Credit]) -> String {
    credits
        .iter()
        .map(|c| format!("{}{}", c.name, c.joinphrase))
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ReleaseGroup {
    pub id: String,
    pub title: String,
    pub primary_type: Option<String>,
    #[serde(default)]
    pub secondary_types: Vec<String>,
    pub first_release_date: Option<String>,
}

#[derive(Deserialize)]
pub struct Relation {
    #[serde(rename = "type")]
    pub kind: String,
    pub artist: Option<ArtistRef>,
    pub work: Option<Work>,
}

#[derive(Deserialize)]
pub struct Work {
    #[serde(default)]
    pub relations: Vec<Relation>,
}

#[derive(Deserialize)]
pub struct Recording {
    #[serde(default)]
    pub video: bool,
    pub id: String,
    /// What tells this recording from others of the same song, such as "live" or "demo".
    pub disambiguation: Option<String>,
    #[serde(default)]
    pub relations: Vec<Relation>,
}

impl Recording {
    /// Whoever wrote the works this recording performs.
    pub fn composers(&self) -> Option<String> {
        let mut names: Vec<&str> = Vec::new();
        for work in self.relations.iter().filter_map(|r| r.work.as_ref()) {
            for r in &work.relations {
                if (r.kind == "composer" || r.kind == "writer")
                    && let Some(a) = &r.artist
                    && !names.contains(&a.name.as_str())
                {
                    names.push(&a.name);
                }
            }
        }
        (!names.is_empty()).then(|| names.join(", "))
    }
}

#[derive(Deserialize)]
pub struct Track {
    pub position: i32,
    pub title: String,
    pub length: Option<i64>,
    pub recording: Option<Recording>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Medium {
    pub position: Option<i32>,
    pub format: Option<String>,
    #[serde(default)]
    pub track_count: i32,
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// A hidden track before the first one, which the track count leaves out.
    pub pregap: Option<Track>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Release {
    pub id: String,
    pub title: String,
    pub date: Option<String>,
    pub country: Option<String>,
    pub status: Option<String>,
    pub disambiguation: Option<String>,
    #[serde(default)]
    pub artist_credit: Vec<Credit>,
    pub release_group: Option<ReleaseGroup>,
    #[serde(default)]
    pub media: Vec<Medium>,
    #[serde(default)]
    pub relations: Vec<Link>,
}

impl Release {
    pub fn track_count(&self) -> i32 {
        self.media.iter().map(|m| m.track_count).sum()
    }

    pub fn format(&self) -> Option<String> {
        let mut formats: Vec<&str> = self
            .media
            .iter()
            .filter_map(|m| m.format.as_deref())
            .collect();
        formats.dedup();
        (!formats.is_empty()).then(|| formats.join(" + "))
    }
}

#[derive(Deserialize)]
pub struct LifeSpan {
    pub begin: Option<String>,
    pub end: Option<String>,
    pub ended: Option<bool>,
}

#[derive(Deserialize)]
pub struct Url {
    pub resource: String,
}

#[derive(Deserialize)]
pub struct Link {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: Option<Url>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Artist {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// What tells apart artists of the same name.
    pub disambiguation: Option<String>,
    pub gender: Option<String>,
    pub area: Option<Named>,
    pub begin_area: Option<Named>,
    #[serde(default)]
    pub tags: Vec<Tag>,
    #[serde(default)]
    pub aliases: Vec<Named>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub country: Option<String>,
    pub life_span: Option<LifeSpan>,
    #[serde(default)]
    pub relations: Vec<Link>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Discography {
    #[serde(default)]
    pub release_groups: Vec<ReleaseGroup>,
    /// Called `count` in a search.
    #[serde(default, alias = "count")]
    pub release_group_count: i32,
}

#[derive(Deserialize)]
pub struct Named {
    pub name: String,
}

/// A genre or other word listeners have attached, with their votes for it.
#[derive(Deserialize)]
pub struct Tag {
    pub name: String,
    #[serde(default)]
    pub count: i32,
}

#[derive(Deserialize)]
struct Artists {
    #[serde(default)]
    artists: Vec<Artist>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Releases {
    #[serde(default)]
    release_count: usize,
    #[serde(default)]
    releases: Vec<Release>,
}

pub struct Client {
    http: reqwest::Client,
    api: String,
    covers: String,
    audiodb: String,
    /// TheAudioDB allows half as many requests as MusicBrainz.
    audiodb_next: Mutex<Instant>,
    interval: Duration,
    /// When the next MusicBrainz request may start.
    next: Mutex<Instant>,
}

impl Client {
    pub fn new(
        contact: &str,
        api: &str,
        covers: &str,
        audiodb: &str,
        interval: Duration,
    ) -> anyhow::Result<Self> {
        let contact: String = contact
            .chars()
            .filter(|c| c.is_ascii_graphic() && !matches!(c, '(' | ')'))
            .collect();
        anyhow::ensure!(!contact.is_empty(), "the MusicBrainz contact is empty");
        // Covers redirect to archive.org. Nothing else may be followed.
        let allowed: Vec<String> = [api, covers]
            .iter()
            .filter_map(|u| reqwest::Url::parse(u).ok()?.host_str().map(str::to_string))
            .collect();
        let policy = redirect::Policy::custom(move |attempt| {
            let url = attempt.url();
            let ok = url.host_str().is_some_and(|h| {
                allowed.iter().any(|a| a == h)
                    || (url.scheme() == "https"
                        && (h == "archive.org" || h.ends_with(".archive.org")))
            });
            if ok && attempt.previous().len() < 5 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        let http = reqwest::Client::builder()
            .user_agent(format!(
                "Engramstack/{} ( {contact} )",
                env!("CARGO_PKG_VERSION")
            ))
            .redirect(policy)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            http,
            api: api.trim_end_matches('/').to_string(),
            covers: covers.trim_end_matches('/').to_string(),
            audiodb: audiodb.trim_end_matches('/').to_string(),
            audiodb_next: Mutex::new(Instant::now()),
            interval,
            next: Mutex::new(Instant::now()),
        })
    }

    async fn wait_turn(&self) {
        let mut next = self.next.lock().await;
        tokio::time::sleep_until(*next).await;
        *next = Instant::now() + self.interval;
    }

    async fn pause(&self) {
        let mut next = self.next.lock().await;
        *next = (*next).max(Instant::now() + self.interval.min(BUSY_PAUSE) * 3);
    }

    async fn read(mut response: reqwest::Response, limit: u64) -> Result<Vec<u8>, FetchError> {
        let too_large = || FetchError::TooLarge;
        if response.content_length().is_some_and(|n| n > limit) {
            return Err(too_large());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(network)? {
            if (body.len() + chunk.len()) as u64 > limit {
                return Err(too_large());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, FetchError> {
        // "Server busy" answers are common well within the limit, so try a few times.
        for attempt in 1..=3 {
            self.wait_turn().await;
            let response = self
                .http
                .get(format!("{}{path}", self.api))
                .query(query)
                .query(&[("fmt", "json")])
                .send()
                .await
                .map_err(network)?;
            match response.status() {
                StatusCode::OK => {
                    let body = Self::read(response, MAX_JSON).await?;
                    return serde_json::from_slice(&body).map_err(|e| {
                        FetchError::Failed(format!("MusicBrainz sent an unexpected answer: {e}"))
                    });
                }
                StatusCode::NOT_FOUND => return Err(FetchError::NotFound),
                StatusCode::SERVICE_UNAVAILABLE | StatusCode::TOO_MANY_REQUESTS => {
                    self.pause().await;
                    if attempt == 3 {
                        break;
                    }
                }
                other => {
                    return Err(FetchError::Failed(format!("MusicBrainz answered {other}.")));
                }
            }
        }
        Err(FetchError::Busy)
    }

    /// One release with its tracks and who wrote them.
    pub async fn release(&self, id: &str) -> Result<Release, FetchError> {
        self.get(
            &format!("/release/{id}"),
            &[(
                "inc",
                "artist-credits+release-groups+media+recordings+recording-level-rels\
                 +work-rels+work-level-rels+artist-rels+url-rels",
            )],
        )
        .await
    }

    /// Several releases at once, as a search by ID gives them: enough to say what an album is,
    /// without tracks, credits or links. IDs it does not know are simply left out.
    pub async fn releases_by_id(&self, ids: &[&str]) -> Result<Vec<Release>, FetchError> {
        let query = format!("reid:({})", ids.join(" OR "));
        let found: Releases = self
            .get("/release", &[("query", &query), ("limit", "100")])
            .await?;
        Ok(found.releases)
    }

    /// The official editions of a release group, with their tracks and store links.
    pub async fn editions(&self, release_group: &str) -> Result<Vec<Release>, FetchError> {
        let mut releases = Vec::new();
        loop {
            let found: Releases = self
                .get(
                    "/release",
                    &[
                        ("release-group", release_group),
                        ("status", "official"),
                        ("inc", "media+artist-credits+recordings+url-rels"),
                        ("limit", "100"),
                        ("offset", &releases.len().to_string()),
                    ],
                )
                .await?;
            // Pages with tracks can hold fewer releases than asked for.
            let got = found.releases.len();
            releases.extend(found.releases);
            if got == 0 || releases.len() >= found.release_count || releases.len() >= MAX_EDITIONS {
                return Ok(releases);
            }
        }
    }

    pub async fn artist(&self, id: &str) -> Result<Artist, FetchError> {
        self.get(&format!("/artist/{id}"), &[("inc", "url-rels+aliases")])
            .await
    }

    pub async fn find_artists(&self, name: &str) -> Result<Vec<Artist>, FetchError> {
        let found: Artists = self
            .get("/artist", &[("query", &quoted(name)), ("limit", "15")])
            .await?;
        Ok(found.artists)
    }

    /// One page of an artist's release groups, without bootlegs and promos.
    pub async fn discography(
        &self,
        artist: &str,
        offset: usize,
    ) -> Result<Discography, FetchError> {
        self.get(
            "/release-group",
            &[
                ("artist", artist),
                ("release-group-status", "website-default"),
                ("limit", "100"),
                ("offset", &offset.to_string()),
            ],
        )
        .await
    }

    /// How many release groups an artist has, for the price of a single small request.
    pub async fn discography_count(&self, artist: &str) -> Result<i32, FetchError> {
        let found: Discography = self
            .get(
                "/release-group",
                &[
                    ("artist", artist),
                    ("release-group-status", "website-default"),
                    ("limit", "1"),
                ],
            )
            .await?;
        Ok(found.release_group_count)
    }

    /// One page of an artist's release groups first released in `year` or later. A search can
    /// filter by date, which a plain list cannot.
    pub async fn discography_since(
        &self,
        artist: &str,
        year: i32,
        offset: usize,
    ) -> Result<Discography, FetchError> {
        let query = format!("arid:{artist} AND firstreleasedate:[{year} TO *]");
        self.get(
            "/release-group",
            &[
                ("query", &query),
                ("limit", "100"),
                ("offset", &offset.to_string()),
            ],
        )
        .await
    }

    pub async fn search(
        &self,
        title: &str,
        artist: Option<&str>,
    ) -> Result<Vec<Release>, FetchError> {
        let mut query = format!("release:{}", quoted(title));
        if let Some(artist) = artist {
            query.push_str(&format!(" AND artist:{}", quoted(artist)));
        }
        let found: Releases = self
            .get("/release", &[("query", &query), ("limit", "25")])
            .await?;
        Ok(found.releases)
    }

    async fn json(&self, request: reqwest::RequestBuilder) -> Result<Value, FetchError> {
        let response = request.send().await.map_err(network)?;
        match response.status() {
            StatusCode::OK => {
                let body = Self::read(response, MAX_JSON).await?;
                serde_json::from_slice(&body)
                    .map_err(|e| FetchError::Failed(format!("An unexpected answer: {e}")))
            }
            StatusCode::NOT_FOUND => Err(FetchError::NotFound),
            StatusCode::SERVICE_UNAVAILABLE | StatusCode::TOO_MANY_REQUESTS => {
                Err(FetchError::Busy)
            }
            other => Err(FetchError::Failed(format!("The service answered {other}."))),
        }
    }

    pub async fn audiodb_artist(&self, mbid: &str) -> Result<Value, FetchError> {
        {
            let mut next = self.audiodb_next.lock().await;
            tokio::time::sleep_until(*next).await;
            *next = Instant::now() + self.interval * 2;
        }
        let url = format!("{}/artist-mb.php", self.audiodb);
        self.json(self.http.get(url).query(&[("i", mbid)])).await
    }

    /// A picture file, only from where TheAudioDB keeps them.
    pub async fn picture_file(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, FetchError> {
        let origin = |u: &str| Some(reqwest::Url::parse(u).ok()?.origin());
        let allowed = [
            "https://r2.theaudiodb.com/",
            "https://www.theaudiodb.com/",
            &self.audiodb,
        ]
        .iter()
        .any(|a| origin(url).is_some() && origin(url) == origin(a));
        if !allowed {
            return Err(FetchError::Failed("A picture from somewhere else.".into()));
        }
        let response = self.http.get(url).send().await.map_err(network)?;
        match response.status() {
            StatusCode::OK => Self::read(response, max_bytes).await,
            StatusCode::NOT_FOUND => Err(FetchError::NotFound),
            StatusCode::SERVICE_UNAVAILABLE | StatusCode::TOO_MANY_REQUESTS => {
                Err(FetchError::Busy)
            }
            other => Err(FetchError::Failed(format!(
                "The picture host answered {other}."
            ))),
        }
    }

    /// The front cover at `/release/{id}` or `/release-group/{id}`. The archive has no rate limit.
    pub async fn cover(&self, path: &str, max_bytes: u64) -> Result<Vec<u8>, FetchError> {
        let response = self
            .http
            .get(format!("{}/{path}/front-1200", self.covers))
            .send()
            .await
            .map_err(network)?;
        match response.status() {
            StatusCode::OK => Self::read(response, max_bytes).await,
            StatusCode::NOT_FOUND => Err(FetchError::NotFound),
            StatusCode::SERVICE_UNAVAILABLE | StatusCode::TOO_MANY_REQUESTS => {
                Err(FetchError::Busy)
            }
            other => Err(FetchError::Failed(format!(
                "The cover archive answered {other}."
            ))),
        }
    }
}

fn network(e: reqwest::Error) -> FetchError {
    FetchError::Failed(format!("Cannot reach the service: {}", e.without_url()))
}

/// A Lucene phrase.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}
