//! End-to-end tests against a real Postgres (`TEST_DATABASE_URL`, a superuser database).

use std::{
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use engramstack::{AppState, MIGRATOR, api, config::Config, mb, notify, scan};
use http_body_util::BodyExt;
use image::{ImageFormat, Rgb, RgbImage};
use lofty::{
    config::WriteOptions,
    picture::{MimeType, Picture, PictureType},
    tag::{ItemKey, Tag, TagExt, TagType},
};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, postgres::PgPoolOptions};
use tempfile::TempDir;
use tower::ServiceExt;

static DATABASES: AtomicU32 = AtomicU32::new(0);

struct App {
    state: AppState,
    router: Router,
    dir: TempDir,
}

impl App {
    async fn new() -> Self {
        Self::start(None).await
    }

    async fn start(online: Option<&str>) -> Self {
        let base = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL");
        let name = format!(
            "test_{}_{}",
            std::process::id(),
            DATABASES.fetch_add(1, Ordering::SeqCst)
        );
        let admin = PgPoolOptions::new()
            .max_connections(1)
            .connect(&base)
            .await
            .unwrap();
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&admin)
            .await
            .unwrap();
        let url = format!("{}/{name}", base.rsplit_once('/').unwrap().0);
        let db = PgPoolOptions::new()
            .max_connections(5)
            .connect(&url)
            .await
            .unwrap();
        MIGRATOR.run(&db).await.unwrap();
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("music")).unwrap();
        let cfg = Config {
            database: url.parse().expect("database address"),
            music_root: dir.path().join("music"),
            cache_dir: dir.path().join("cache"),
            static_dir: dir.path().join("web"),
            bind: String::new(),
            cookie_secure: false,
            image_worker: PathBuf::from(env!("CARGO_BIN_EXE_engramstack")),
            musicbrainz_contact: online.map(|_| "test".to_string()),
            musicbrainz_url: online.map(|u| format!("{u}/ws/2")).unwrap_or_default(),
            coverart_url: online.map(|u| format!("{u}/caa")).unwrap_or_default(),
            audiodb_url: online.map(|u| format!("{u}/audiodb")).unwrap_or_default(),
            musicbrainz_interval: std::time::Duration::ZERO,
        };
        let state = AppState::new(db, cfg).unwrap();
        Self {
            router: api::router(state.clone()),
            state,
            dir,
        }
    }

    fn music(&self) -> PathBuf {
        self.dir.path().join("music")
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value, String) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("x-engramstack", "1")
            .header(header::COOKIE, cookie);
        if body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = self
            .router
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let set_cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string())
            .unwrap_or_default();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, value, set_cookie)
    }

    async fn get(&self, path: &str, cookie: &str) -> Value {
        let (status, value, _) = self.call("GET", path, cookie, None).await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {value}");
        value
    }

    /// Creates the admin and returns their cookie.
    async fn admin(&self) -> String {
        let (status, _, cookie) = self
            .call(
                "POST",
                "/api/setup",
                "",
                Some(json!({"username": "ada", "password": "correct horse"})),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        cookie
    }

    /// A library over `folder`, owned by user 1, scanned once.
    async fn library(&self, cookie: &str, folder: &str) -> i64 {
        std::fs::create_dir_all(self.music().join(folder)).unwrap();
        let (status, value, _) = self
            .call(
                "POST",
                "/api/libraries",
                cookie,
                Some(json!({"name": folder, "path": folder, "members": [1]})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
        self.run_scans().await;
        value["id"].as_i64().unwrap()
    }

    async fn rescan(&self, library: i64, force: bool) {
        scan::enqueue(&self.state, library, force).await.unwrap();
        self.run_scans().await;
    }

    async fn run_scans(&self) {
        while scan::run_next(&self.state).await.unwrap() {}
    }
}

/// A FLAC stream with a header and no audio frames: enough for tag reading.
fn empty_flac(path: &Path) {
    let mut data = b"fLaC".to_vec();
    data.extend([0x80, 0, 0, 34]);
    data.extend(4096u16.to_be_bytes());
    data.extend(4096u16.to_be_bytes());
    data.extend([0; 6]);
    // 44100 Hz, 2 channels, 16 bits, 88200 samples.
    let packed: u64 = (44_100u64 << 44) | (1 << 41) | (15 << 36) | 88_200;
    data.extend(packed.to_be_bytes());
    data.extend([0; 16]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

fn flac(path: &Path, fields: &[(ItemKey, &str)], picture: Option<&[u8]>) {
    empty_flac(path);
    let mut tag = Tag::new(TagType::VorbisComments);
    for (key, value) in fields {
        assert!(tag.insert_text(*key, value.to_string()));
    }
    if let Some(bytes) = picture {
        tag.push_picture(
            Picture::unchecked(bytes.to_vec())
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Jpeg)
                .build(),
        );
    }
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

fn track<'a>(
    album: &'a str,
    artist: &'a str,
    title: &'a str,
    no: &'a str,
) -> Vec<(ItemKey, &'a str)> {
    vec![
        (ItemKey::AlbumTitle, album),
        (ItemKey::AlbumArtist, artist),
        (ItemKey::TrackArtist, artist),
        (ItemKey::TrackTitle, title),
        (ItemKey::TrackNumber, no),
    ]
}

fn picture(width: u32, height: u32, color: [u8; 3], format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    RgbImage::from_pixel(width, height, Rgb(color))
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

#[tokio::test]
async fn scans_group_albums_and_only_read_changes() {
    let app = App::new().await;
    let admin = app.admin().await;
    let root = app.music().join("mine");
    let art = picture(600, 600, [200, 30, 40], ImageFormat::Jpeg);
    let mut first = track("Ninth", "Sydney Symphony", "Allegro", "1");
    first.push((ItemKey::Composer, "Beethoven"));
    first.push((ItemKey::RecordingDate, "1997-05-21"));
    flac(&root.join("Sydney/Ninth/CD1/01.flac"), &first, Some(&art));
    flac(
        &root.join("Sydney/Ninth/CD2/01.flac"),
        &track("Ninth", "Sydney Symphony", "Presto", "1"),
        Some(&art),
    );
    // No album artist and differing artists: a compilation.
    for (no, who) in [("1", "A"), ("2", "B")] {
        flac(
            &root.join(format!("Mix/{no}.flac")),
            &[(ItemKey::AlbumTitle, "Mixed"), (ItemKey::TrackArtist, who)],
            None,
        );
    }
    // Control characters in tags are removed; markup stays as plain text.
    flac(
        &root.join("Odd/1.flac"),
        &track("<script>\u{7}x", "The Odd", "t", "1"),
        None,
    );
    let library = app.library(&admin, "mine").await;

    let page = app.get("/api/albums?sort=title", &admin).await;
    let titles: Vec<&str> = page["albums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["<script>x", "Mixed", "Ninth"]);
    // Letter dividers, with names that start with no letter first, and jumping to one.
    assert_eq!(page["letters"], json!(["#", "M", "N"]));
    assert_eq!(page["albums"][0]["group"], "#");
    let later = app.get("/api/albums?sort=title&from=M", &admin).await;
    assert_eq!(later["albums"][0]["title"], "Mixed");
    assert_eq!(later["letters"], page["letters"]);
    // The whole list in one go, whatever size a page is.
    let whole = app
        .get("/api/albums?sort=title&limit=1&all=true", &admin)
        .await;
    assert_eq!(whole["albums"].as_array().unwrap().len(), 3);
    assert!(whole["next"].is_null());
    let ninth = &page["albums"][2];
    assert_eq!(ninth["artist"], "Sydney Symphony");
    assert_eq!(ninth["year"], 1997);
    assert_eq!(page["albums"][1]["artist"], "Various Artists");

    let detail = app
        .get(&format!("/api/albums/{}", ninth["id"]), &admin)
        .await;
    assert_eq!(detail["tracks"].as_array().unwrap().len(), 2);
    assert_eq!(detail["tracks"][0]["composer"], "Beethoven");
    assert!(detail["color"].as_str().unwrap().starts_with('#'));
    let found = app.get("/api/albums?q=beethoven", &admin).await;
    assert_eq!(found["total"], 1);

    // The same embedded picture is stored once.
    let images: i64 = sqlx::query_scalar("SELECT count(*) FROM images")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(images, 1);

    // Paging by cursor visits every album once.
    let mut seen = Vec::new();
    let mut url = "/api/albums?limit=1".to_string();
    loop {
        let page = app.get(&url, &admin).await;
        seen.extend(
            page["albums"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["id"].as_i64().unwrap()),
        );
        let next = &page["next"];
        if next.is_null() {
            break;
        }
        let key: String = next["after_key"]
            .as_str()
            .unwrap()
            .bytes()
            .map(|b| format!("%{b:02x}"))
            .collect();
        url = format!(
            "/api/albums?limit=1&after_key={key}&after_id={}",
            next["after_id"].as_str().unwrap()
        );
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 3);

    app.rescan(library, false).await;
    let libs = app.get("/api/libraries", &admin).await;
    assert_eq!(libs[0]["scan"]["status"], "done");
    assert_eq!(libs[0]["scan"]["files_read"], 0);
    // Unchanged files count as progress through the scan.
    assert_eq!(
        libs[0]["scan"]["files_checked"],
        libs[0]["scan"]["files_seen"]
    );
    assert_ne!(libs[0]["scan"]["files_checked"], 0);
    assert_eq!(libs[0]["albums"], 3);

    // Retagging replaces the album instead of leaving a missing ghost behind.
    flac(
        &root.join("Odd/1.flac"),
        &track("Renamed", "The Odd", "t", "1"),
        None,
    );
    app.rescan(library, false).await;
    let missing = app.get("/api/albums?missing=true", &admin).await;
    assert_eq!(missing["total"], 0);
    assert_eq!(app.get("/api/albums", &admin).await["total"], 3);
}

#[tokio::test]
async fn a_dropped_mount_removes_nothing() {
    let app = App::new().await;
    let admin = app.admin().await;
    let root = app.music().join("mine");
    for i in 0..30 {
        flac(
            &root.join(format!("A{i}/1.flac")),
            &track(&format!("Album {i}"), "X", "t", "1"),
            None,
        );
    }
    let library = app.library(&admin, "mine").await;
    let status = async || app.get("/api/libraries", &admin).await[0]["scan"]["status"].clone();
    let total = async |q: &str| app.get(&format!("/api/albums{q}"), &admin).await["total"].clone();

    // An unmounted share looks like an empty folder.
    let aside = app.dir.path().join("aside");
    std::fs::rename(&root, &aside).unwrap();
    std::fs::create_dir(&root).unwrap();
    app.rescan(library, false).await;
    assert_eq!(status().await, "aborted");
    assert_eq!(total("").await, 30);

    // Or the folder is gone altogether.
    std::fs::remove_dir(&root).unwrap();
    app.rescan(library, false).await;
    assert_eq!(status().await, "aborted");
    std::fs::rename(&aside, &root).unwrap();

    // Too many files gone at once also stops the scan, until accepted.
    for i in 0..10 {
        std::fs::remove_dir_all(root.join(format!("A{i}"))).unwrap();
    }
    app.rescan(library, false).await;
    assert_eq!(status().await, "aborted");
    assert_eq!(total("").await, 30);
    app.rescan(library, true).await;
    assert_eq!(status().await, "done");
    assert_eq!(total("").await, 20);
    assert_eq!(total("?missing=true").await, 10);
}

#[tokio::test]
async fn hostile_files_are_reported_and_contained() {
    let app = App::new().await;
    let admin = app.admin().await;
    let root = app.music().join("mine");
    let outside = app.dir.path().join("outside");
    flac(
        &outside.join("secret.flac"),
        &track("Secret", "S", "t", "1"),
        None,
    );

    let wide = picture(5001, 2, [1, 2, 3], ImageFormat::Png);
    let mut truncated = picture(400, 400, [9, 9, 9], ImageFormat::Png);
    truncated.truncate(60);
    let cases: [(&str, &[u8]); 5] = [
        ("wide", &wide),
        ("truncated", &truncated),
        (
            "svg",
            b"<svg xmlns='http://www.w3.org/2000/svg' onload='alert(1)'/>",
        ),
        ("huge", &vec![0xff; 6 * 1024 * 1024]),
        ("gif", b"GIF89a\x01\0\x01\0\0\0\0;"),
    ];
    for (name, bytes) in cases {
        flac(
            &root.join(format!("{name}/1.flac")),
            &track(name, "X", "t", "1"),
            None,
        );
        std::fs::write(root.join(format!("{name}/cover.jpg")), bytes).unwrap();
    }
    flac(
        &root.join("good/1.flac"),
        &track("good", "X", "t", "1"),
        None,
    );
    // Embedded art over the limit is dropped, but the track is still in the collection.
    flac(
        &root.join("heavy/1.flac"),
        &track("heavy", "X", "t", "1"),
        Some(&vec![0xff; 6 * 1024 * 1024]),
    );
    std::fs::write(
        root.join("good/folder.jpg"),
        picture(2000, 1000, [20, 90, 200], ImageFormat::WebP),
    )
    .unwrap();
    // Booklet scans are not covers, whatever they are called, so their size is nobody's business.
    std::fs::create_dir_all(root.join("good/Scans")).unwrap();
    std::fs::write(
        root.join("good/Scans/front.jpg"),
        vec![0xff; 6 * 1024 * 1024],
    )
    .unwrap();
    std::fs::write(root.join("good/broken.flac"), b"fLaC but not really").unwrap();
    std::fs::write(root.join("good/noise.mp3"), [0u8; 64]).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.flac"), root.join("good/link.flac")).unwrap();

    let library = app.library(&admin, "mine").await;
    let libs = app.get("/api/libraries", &admin).await;
    assert_eq!(libs[0]["scan"]["status"], "done");

    let page = app.get("/api/albums?sort=title", &admin).await;
    let albums = page["albums"].as_array().unwrap();
    assert!(albums.iter().all(|a| a["title"] != "Secret"));
    let with_cover: Vec<&Value> = albums.iter().filter(|a| !a["cover_id"].is_null()).collect();
    assert_eq!(with_cover.len(), 1);
    assert_eq!(with_cover[0]["title"], "good");

    let issues = app
        .get(&format!("/api/libraries/{library}/issues"), &admin)
        .await;
    let text = issues.to_string();
    for expected in [
        "wide/cover.jpg",
        "5001 x 2",
        "truncated/cover.jpg",
        "svg/cover.jpg",
        "Not a JPEG, PNG or WebP",
        "huge/cover.jpg",
        "6.0 MB",
        "gif/cover.jpg",
        "heavy/1.flac",
        "Embedded cover: Image is 6.0 MB",
        "broken.flac",
        "symlinks are not followed",
    ] {
        assert!(text.contains(expected), "missing {expected} in {text}");
    }
    assert!(!text.contains("Scans"), "{text}");

    // Served covers are re-encoded JPEG at the requested size.
    let url = format!("/api/images/{}/250", with_cover[0]["cover_id"]);
    let res = app
        .router
        .clone()
        .oneshot(
            Request::get(&url)
                .header(header::COOKIE, &admin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "image/jpeg");
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let served = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg).unwrap();
    assert_eq!((served.width(), served.height()), (250, 125));

    // Raising the limit looks at rejected images again.
    let (status, _, _) = app
        .call(
            "PUT",
            "/api/settings",
            &admin,
            Some(json!({"max_image_side": 6000, "max_image_bytes": 5242880,
                        "scan_interval_minutes": 0, "max_vanished_percent": 20})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    app.rescan(library, false).await;
    let page = app.get("/api/albums?q=wide", &admin).await;
    assert!(!page["albums"][0]["cover_id"].is_null());
}

#[tokio::test]
async fn people_only_see_their_own_collection() {
    let app = App::new().await;
    let admin = app.admin().await;
    let art = picture(300, 300, [0, 120, 60], ImageFormat::Jpeg);
    flac(
        &app.music().join("mine/a/1.flac"),
        &track("Private", "X", "t", "1"),
        Some(&art),
    );
    let library = app.library(&admin, "mine").await;
    let page = app.get("/api/albums", &admin).await;
    let album = &page["albums"][0];

    let new_user = json!({"username": "bo", "password": "another password"});
    let (status, _, _) = app
        .call("POST", "/api/users", &admin, Some(new_user.clone()))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, bo) = app.call("POST", "/api/login", "", Some(new_user)).await;

    let wall = app.get("/api/wall", &admin).await;
    assert_eq!(wall, json!([album["cover_id"]]));
    // Search finds the track, album and artist, and nothing of it for anyone else.
    let found = app.get("/api/search?q=t", &admin).await;
    assert_eq!(found["tracks"][0]["title"], "t", "{found}");
    let found = app.get("/api/search?q=priv", &admin).await;
    assert_eq!(found["albums"][0]["title"], "Private", "{found}");
    assert_eq!(
        app.get("/api/search?q=x", &admin).await["artists"][0]["name"],
        "X"
    );
    for q in ["t", "priv", "x"] {
        assert_eq!(
            app.get(&format!("/api/search?q={q}"), &bo).await,
            json!({"artists": [], "albums": [], "tracks": []})
        );
    }
    assert_eq!(app.get("/api/wall", &bo).await, json!([]));

    assert_eq!(app.get("/api/albums", &bo).await["total"], 0);
    assert_eq!(app.get("/api/artists", &bo).await, json!([]));
    assert_eq!(app.get("/api/libraries", &bo).await, json!([]));
    for path in [
        format!("/api/albums/{}", album["id"]),
        format!("/api/artists/{}", album["artist_id"]),
        format!("/api/images/{}/250", album["cover_id"]),
        format!("/api/libraries/{library}/issues"),
    ] {
        let (status, _, _) = app.call("GET", &path, &bo, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (status, _, _) = app
        .call(
            "POST",
            &format!("/api/libraries/{library}/scan"),
            &bo,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for path in ["/api/users", "/api/settings", "/api/folders"] {
        let (status, _, _) = app.call("GET", path, &bo, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn accounts_are_protected() {
    let app = App::new().await;
    let admin = app.admin().await;
    let again = json!({"username": "eve", "password": "eve password"});
    let (status, _, _) = app.call("POST", "/api/setup", "", Some(again)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _, _) = app.call("GET", "/api/albums", "", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // The version is for people who are signed in.
    assert!(app.get("/api/session", &admin).await["version"].is_string());
    assert!(app.get("/api/session", "").await["version"].is_null());

    // A request another site could forge lacks the custom header.
    let res = app
        .router
        .clone()
        .oneshot(
            Request::post("/api/logout")
                .header(header::COOKIE, &admin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Paths cannot leave the music directory.
    for path in ["..", "a/../.."] {
        let (status, _, _) = app
            .call(
                "POST",
                "/api/libraries",
                &admin,
                Some(json!({"name": "x", "path": path})),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }

    let wrong = json!({"username": "ada", "password": "wrong password"});
    for _ in 0..5 {
        let (status, _, _) = app
            .call("POST", "/api/login", "", Some(wrong.clone()))
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let right = json!({"username": "ada", "password": "correct horse"});
    let (status, _, _) = app.call("POST", "/api/login", "", Some(right)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

/// A stand-in for MusicBrainz and the Cover Art Archive that remembers what was asked.
mod fake {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    use axum::{
        Json, Router,
        extract::{Path, Query, State},
        http::StatusCode,
        response::{IntoResponse, Response},
        routing::get,
    };
    use serde_json::{Value, json};

    #[derive(Default)]
    pub struct Online {
        pub releases: Vec<Value>,
        /// Cover bytes by `release/{id}` or `release-group/{id}`.
        pub covers: HashMap<String, Vec<u8>>,
        /// Release groups by artist ID.
        pub discographies: HashMap<String, Vec<Value>>,
        /// This many requests are answered "server busy" first.
        pub busy: u32,
        pub requests: Vec<String>,
    }

    pub type Shared = Arc<Mutex<Online>>;

    pub fn id(n: u32) -> String {
        format!("{n:08}-1111-2222-3333-444444444444")
    }

    pub fn release(n: u32, group: u32, title: &str, artist: &str, tracks: &[&str]) -> Value {
        let tracks: Vec<Value> = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                json!({"position": i + 1, "title": t, "length": 2000, "recording": {
                    "id": id(n * 100 + i as u32), "relations": [{"type": "performance", "work": {
                        "relations": [{"type": "composer", "artist":
                            {"id": id(900), "name": "Clara Composer"}}]}}]}})
            })
            .collect();
        json!({
            "id": id(n), "title": title, "date": "1999-03-01", "country": "SE",
            "status": "Official",
            "artist-credit": [{"name": artist, "artist": {"id": id(800 + group), "name": artist}}],
            "release-group": {"id": id(group), "title": title, "primary-type": "Album",
                "secondary-types": [], "first-release-date": "1999"},
            "media": [{"position": 1, "format": "CD", "track-count": tracks.len(),
                "tracks": tracks}],
        })
    }

    fn turn(online: &Shared, what: String) -> Option<Response> {
        let mut online = online.lock().unwrap();
        online.requests.push(what);
        (online.busy > 0).then(|| {
            online.busy -= 1;
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        })
    }

    async fn lookup(State(online): State<Shared>, Path(id): Path<String>) -> Response {
        if let Some(busy) = turn(&online, format!("release {id}")) {
            return busy;
        }
        let online = online.lock().unwrap();
        match online.releases.iter().find(|r| r["id"] == id.as_str()) {
            Some(r) => Json(r.clone()).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        }
    }

    async fn find(
        State(online): State<Shared>,
        Query(q): Query<HashMap<String, String>>,
    ) -> Response {
        let what = match q.get("query") {
            Some(query) => format!("search {query}"),
            None => format!("editions {}", q["release-group"]),
        };
        if let Some(busy) = turn(&online, what) {
            return busy;
        }
        let online = online.lock().unwrap();
        if let Some(query) = q.get("query").filter(|q| q.starts_with("reid:")) {
            // Search results say what a release is, but not what is on it.
            let found: Vec<Value> = online
                .releases
                .iter()
                .filter(|r| query.contains(r["id"].as_str().unwrap()))
                .map(|r| {
                    let mut r = r.clone();
                    for medium in r["media"].as_array_mut().unwrap() {
                        medium.as_object_mut().unwrap().remove("tracks");
                    }
                    r["release-group"]
                        .as_object_mut()
                        .unwrap()
                        .remove("first-release-date");
                    r
                })
                .collect();
            return Json(json!({"releases": found})).into_response();
        }
        let found: Vec<&Value> = online
            .releases
            .iter()
            .filter(|r| match q.get("query") {
                Some(query) => query.contains(&format!("\"{}\"", r["title"].as_str().unwrap())),
                None => r["release-group"]["id"] == q["release-group"].as_str(),
            })
            .collect();
        Json(json!({"releases": found})).into_response()
    }

    async fn find_artists(Query(q): Query<HashMap<String, String>>) -> Response {
        Json(json!({"artists": [
            {"id": super::fake::id(870), "name": q["query"].trim_matches('"'),
             "type": "Group", "country": "SE", "disambiguation": "the Swedish one",
             "begin-area": {"name": "Umeå"}, "life-span": {"begin": "1990", "ended": null},
             "tags": [{"name": "noise", "count": 0}, {"name": "pop", "count": 2},
                 {"name": "rock", "count": 5}],
             "aliases": [{"name": "Newcomers"}, {"name": "The New Ones"}]},
        ]}))
        .into_response()
    }

    /// Only the artist that gets added by name has a picture.
    async fn audiodb(
        headers: axum::http::HeaderMap,
        Query(q): Query<HashMap<String, String>>,
    ) -> Response {
        if q["i"] != super::fake::id(870) {
            return Json(json!({"artists": null})).into_response();
        }
        let host = headers["host"].to_str().unwrap();
        Json(json!({"artists": [
            {"idArtist": "111", "strArtistThumb": format!("http://{host}/picture.png")}]}))
        .into_response()
    }

    async fn picture_file() -> Response {
        super::picture(300, 400, [20, 200, 20], super::ImageFormat::Png).into_response()
    }

    async fn artist(State(online): State<Shared>, Path(id): Path<String>) -> Response {
        if let Some(busy) = turn(&online, format!("artist {id}")) {
            return busy;
        }
        let about = json!({"id": id, "name": "Newcomers", "type": "Group", "country": "SE",
            "life-span": {"begin": "1990", "end": null, "ended": false},
            "relations": [{"type": "official homepage", "url": {"resource": "https://duo.example"}},
                {"type": "official homepage", "url": {"resource": "javascript:alert(1)"}}]});
        Json(about).into_response()
    }

    async fn discography(
        State(online): State<Shared>,
        Query(q): Query<HashMap<String, String>>,
    ) -> Response {
        // A search is for releases from a year on; a list of one is a count.
        let query = q.get("query").cloned().unwrap_or_default();
        let artist = match q.get("artist") {
            Some(a) => a.clone(),
            None => query[5..41].to_string(),
        };
        let since = query
            .split("firstreleasedate:[")
            .nth(1)
            .and_then(|s| s.split(' ').next()?.parse::<u32>().ok());
        let what = match (since, q.get("limit").map(String::as_str)) {
            (Some(year), _) => format!("since {artist} {year}"),
            (None, Some("1")) => format!("count {artist}"),
            _ => format!("discography {artist}"),
        };
        if let Some(busy) = turn(&online, what) {
            return busy;
        }
        let online = online.lock().unwrap();
        let groups = online
            .discographies
            .get(&artist)
            .cloned()
            .unwrap_or_default();
        if let Some(year) = since {
            let found: Vec<Value> = groups
                .into_iter()
                .filter(|g| {
                    g["first-release-date"]
                        .as_str()
                        .and_then(|d| d.get(..4)?.parse::<u32>().ok())
                        .is_some_and(|y| y >= year)
                })
                .collect();
            return Json(json!({"count": found.len(), "release-groups": found})).into_response();
        }
        let shown: Vec<Value> = match q.get("limit").map(String::as_str) {
            Some("1") => groups.iter().take(1).cloned().collect(),
            _ => groups.clone(),
        };
        Json(json!({"release-group-count": groups.len(), "release-groups": shown})).into_response()
    }

    async fn cover(
        State(online): State<Shared>,
        Path((kind, id)): Path<(String, String)>,
    ) -> Response {
        let online = online.lock().unwrap();
        match online.covers.get(&format!("{kind}/{id}")) {
            Some(bytes) => bytes.clone().into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        }
    }

    pub async fn serve(online: Shared) -> String {
        let router = Router::new()
            .route("/ws/2/release", get(find))
            .route("/ws/2/release/{id}", get(lookup))
            .route("/ws/2/artist", get(find_artists))
            .route("/audiodb/artist-mb.php", get(audiodb))
            .route("/picture.png", get(picture_file))
            .route("/ws/2/artist/{id}", get(artist))
            .route("/ws/2/release-group", get(discography))
            .route("/caa/{kind}/{id}/front-1200", get(cover))
            .with_state(online);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }
}

impl App {
    async fn run_jobs(&self) {
        while mb::run_next(&self.state, mb::MATCHING).await.unwrap()
            || mb::run_next(&self.state, mb::COVERS).await.unwrap()
        {}
    }

    async fn album_titled(&self, cookie: &str, title: &str) -> Value {
        let page = self.get("/api/albums?sort=title", cookie).await;
        let id = page["albums"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["title"] == title)
            .unwrap_or_else(|| panic!("no album {title}: {page}"))["id"]
            .clone();
        self.get(&format!("/api/albums/{id}"), cookie).await
    }

    async fn match_of(&self, cookie: &str, album: &Value) -> Value {
        self.get(&format!("/api/albums/{}/match", album["id"]), cookie)
            .await
    }
}

fn album_files(root: &Path, album: &str, artist: &str, tracks: &[&str], extra: &[(ItemKey, &str)]) {
    for (i, title) in tracks.iter().enumerate() {
        let no = (i + 1).to_string();
        let mut fields = track(album, artist, title, &no);
        fields.extend_from_slice(extra);
        flac(&root.join(format!("{album}/{no}.flac")), &fields, None);
    }
}

#[tokio::test]
async fn tagged_albums_match_without_help() {
    let online = fake::Shared::default();
    let release = fake::id(1);
    {
        let mut o = online.lock().unwrap();
        let songs = ["Dawn", "Dusk"];
        o.releases
            .push(fake::release(1, 50, "Tagged", "The Band", &songs));
        o.releases
            .push(fake::release(2, 50, "Tagged", "The Band", &songs));
        o.covers.insert(
            format!("release-group/{}", fake::id(50)),
            picture(700, 700, [10, 120, 60], ImageFormat::Png),
        );
        // A busy service is only a delay.
        o.busy = 2;
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    album_files(
        &app.music().join("mine"),
        "Tagged",
        "The Band",
        &["Dawn", "Dusk"],
        &[(ItemKey::MusicBrainzReleaseId, &release)],
    );
    let library = app.library(&admin, "mine").await;
    app.run_jobs().await;

    let album = app.album_titled(&admin, "Tagged").await;
    let found = app.match_of(&admin, &album).await;
    assert_eq!(found["state"], "matched");
    assert_eq!(found["source"], "tags");
    assert_eq!(found["release_id"], release.as_str());
    assert_eq!(found["editions"].as_array().unwrap().len(), 2);
    assert_eq!(album["release_type"], "album");
    assert_eq!(album["tracks"][0]["composer"], "Clara Composer");
    assert_eq!(app.get("/api/albums?q=clara", &admin).await["total"], 1);
    // Accents neither have to be typed nor get in the way.
    assert_eq!(
        app.get("/api/albums?q=cl%C3%A1ra", &admin).await["total"],
        1
    );

    // No cover on disk, so the archive's is fetched, processed and served.
    let cover = album["cover_id"].as_i64().expect("an online cover");
    let (status, _, _) = app
        .call("GET", &format!("/api/images/{cover}/250"), &admin, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let mbid: Option<String> = sqlx::query_scalar("SELECT mbid FROM artists")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(mbid.as_deref(), Some(fake::id(850).as_str()));
    assert!(
        !online
            .lock()
            .unwrap()
            .requests
            .iter()
            .any(|r| r.starts_with("search"))
    );

    // A rescan asks nothing again and keeps the cover.
    let asked = online.lock().unwrap().requests.len();
    app.rescan(library, false).await;
    app.run_jobs().await;
    assert_eq!(online.lock().unwrap().requests.len(), asked);
    assert_eq!(app.album_titled(&admin, "Tagged").await["cover_id"], cover);
}

#[tokio::test]
async fn many_tagged_albums_are_matched_in_one_request() {
    let online = fake::Shared::default();
    {
        let mut o = online.lock().unwrap();
        o.releases
            .push(fake::release(1, 50, "First", "The Band", &["Dawn"]));
        o.releases
            .push(fake::release(2, 51, "Second", "The Band", &["Dusk"]));
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    // The third names a release MusicBrainz does not have.
    for (title, song, n) in [
        ("First", "Dawn", 1),
        ("Second", "Dusk", 2),
        ("Third", "Noon", 3),
    ] {
        album_files(
            &app.music().join("mine").join(title),
            title,
            "The Band",
            &[song],
            &[(ItemKey::MusicBrainzReleaseId, &fake::id(n))],
        );
    }
    app.library(&admin, "mine").await;
    while scan::run_next(&app.state).await.unwrap() {}
    let asked = || online.lock().unwrap().requests.clone();

    // One step settles both known releases, before any is looked up on its own.
    assert!(mb::run_next(&app.state, mb::MATCHING).await.unwrap());
    assert_eq!(asked().len(), 1);
    assert!(asked()[0].starts_with("search reid:("));
    for title in ["First", "Second"] {
        let album = app.album_titled(&admin, title).await;
        let found = app.match_of(&admin, &album).await;
        assert_eq!(found["state"], "matched");
        assert_eq!(found["source"], "tags");
        assert_eq!(album["release_type"], "album");
        assert_eq!(album["tracks"][0]["composer"], Value::Null);
    }

    app.run_jobs().await;
    for title in ["First", "Second"] {
        let album = app.album_titled(&admin, title).await;
        assert_eq!(album["tracks"][0]["composer"], "Clara Composer");
    }
    let third = app.album_titled(&admin, "Third").await;
    assert_ne!(app.match_of(&admin, &third).await["state"], "matched");
    let lookups = |n: u32| {
        let wanted = format!("release {}", fake::id(n));
        asked().iter().filter(|r| **r == wanted).count()
    };
    assert_eq!((lookups(1), lookups(2), lookups(3)), (1, 1, 1));
    assert_eq!(
        asked().iter().filter(|r| r.contains("reid:")).count(),
        1,
        "{:?}",
        asked()
    );
}

#[tokio::test]
async fn untagged_albums_are_searched_and_doubtful_ones_wait_for_a_person() {
    let online = fake::Shared::default();
    {
        let mut o = online.lock().unwrap();
        o.releases
            .push(fake::release(1, 51, "Sure Thing", "Duo", &["One", "Two"]));
        o.releases
            .push(fake::release(2, 52, "Doubtful", "Duo", &["Alpha", "Omega"]));
        o.releases
            .push(fake::release(3, 53, "Elsewhere", "Duo", &["x", "y"]));
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    let root = app.music().join("mine");
    album_files(&root, "Sure Thing", "Duo", &["One", "Two"], &[]);
    album_files(&root, "Doubtful", "Duo", &["Completely", "Different"], &[]);
    album_files(&root, "Unheard Of", "Nobody", &["a"], &[]);
    app.library(&admin, "mine").await;
    app.run_jobs().await;

    let sure = app.album_titled(&admin, "Sure Thing").await;
    let found = app.match_of(&admin, &sure).await;
    assert_eq!(found["state"], "matched");
    assert_eq!(found["source"], "search");

    let doubtful = app.album_titled(&admin, "Doubtful").await;
    let found = app.match_of(&admin, &doubtful).await;
    assert_eq!(found["state"], "review");
    assert_eq!(found["candidates"][0]["release_id"], fake::id(2).as_str());

    let status = app.get("/api/matching", &admin).await;
    assert_eq!(
        (&status["matched"], &status["review"], &status["unmatched"]),
        (&json!(1), &json!(1), &json!(1))
    );
    let waiting = app.get("/api/matching/attention", &admin).await;
    assert_eq!(waiting.as_array().unwrap().len(), 2);

    // Someone else sees none of it and cannot decide anything.
    let new_user = json!({"username": "bo", "password": "another password"});
    app.call("POST", "/api/users", &admin, Some(new_user.clone()))
        .await;
    let (_, _, bo) = app.call("POST", "/api/login", "", Some(new_user)).await;
    assert_eq!(app.get("/api/matching/attention", &bo).await, json!([]));
    let path = format!("/api/albums/{}/match", doubtful["id"]);
    for (method, body) in [("GET", None), ("POST", Some(json!({"action": "reject"})))] {
        let (status, _, _) = app.call(method, &path, &bo, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    // A person picks a release by pasting its address; rescans leave it alone.
    let pick = json!({"action": "use",
        "release": format!("https://musicbrainz.org/release/{}", fake::id(3))});
    let (status, _, _) = app.call("POST", &path, &admin, Some(pick)).await;
    assert_eq!(status, StatusCode::OK);
    app.run_jobs().await;
    let found = app.match_of(&admin, &doubtful).await;
    assert_eq!(found["state"], "matched");
    assert_eq!(found["source"], "manual");
    assert_eq!(found["release_id"], fake::id(3).as_str());

    album_files(
        &root,
        "Doubtful",
        "Duo",
        &["Completely", "Different", "More"],
        &[],
    );
    let library: i64 = sqlx::query_scalar("SELECT id FROM libraries")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    app.rescan(library, false).await;
    app.run_jobs().await;
    assert_eq!(app.match_of(&admin, &doubtful).await["source"], "manual");

    let (status, _, _) = app
        .call("POST", &path, &admin, Some(json!({"action": "reject"})))
        .await;
    assert_eq!(status, StatusCode::OK);
    let found = app.match_of(&admin, &doubtful).await;
    assert_eq!(found["state"], "rejected");
    assert!(found["release_id"].is_null());
    // An album left unmatched leaves the review list.
    let waiting = app.get("/api/matching/attention", &admin).await;
    assert_eq!(waiting.as_array().unwrap().len(), 1);

    let (status, _, _) = app
        .call(
            "POST",
            &path,
            &admin,
            Some(json!({"action": "use", "release": "nonsense"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// A stand-in for a Subsonic server. It refuses anything but the listing calls and covers.
mod fake_subsonic {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    use axum::{
        Json, Router,
        extract::{Path, Query, State},
        response::{IntoResponse, Response},
        routing::get,
    };
    use md5::{Digest, Md5};
    use serde_json::{Value, json};

    #[derive(Default)]
    pub struct Online {
        pub albums: Vec<Value>,
        pub cover: Vec<u8>,
        /// Every call, by method name.
        pub requests: Vec<String>,
        /// Answer every call with an error page.
        pub broken: bool,
    }

    pub type Shared = Arc<Mutex<Online>>;

    pub fn album(id: &str, title: &str, artist: &str, tracks: &[&str]) -> Value {
        let songs: Vec<Value> = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                json!({"id": format!("{id}-{i}"), "title": t, "artist": artist, "track": i + 1,
                    "duration": 100, "suffix": "opus", "displayComposer": "Server Composer"})
            })
            .collect();
        json!({"id": id, "name": title, "artist": artist, "year": 2003, "coverArt": id,
            "created": "2026-01-01T00:00:00Z", "song": songs})
    }

    async fn call(
        State(online): State<Shared>,
        Path(method): Path<String>,
        Query(q): Query<HashMap<String, String>>,
    ) -> Response {
        let mut online = online.lock().unwrap();
        online.requests.push(method.clone());
        if online.broken {
            return axum::http::StatusCode::BAD_GATEWAY.into_response();
        }
        let expected: String = Md5::digest(format!("sesame{}", q["s"]))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let answer = |mut body: Value| {
            body["status"] = json!("ok");
            Json(json!({ "subsonic-response": body })).into_response()
        };
        if q["u"] != "ada" || q["t"] != expected {
            return Json(json!({"subsonic-response":
                {"status": "failed", "error": {"code": 40}}}))
            .into_response();
        }
        match method.as_str() {
            "ping" => answer(json!({})),
            "getAlbumList2" => {
                let first = q["offset"] == "0";
                let albums = if first { online.albums.clone() } else { vec![] };
                answer(json!({"albumList2": {"album": albums}}))
            }
            "getAlbum" => match online.albums.iter().find(|a| a["id"] == q["id"].as_str()) {
                Some(a) => answer(json!({"album": a})),
                None => Json(json!({"subsonic-response":
                    {"status": "failed", "error": {"code": 70}}}))
                .into_response(),
            },
            "getCoverArt" => online.cover.clone().into_response(),
            other => panic!("the app must not call {other}"),
        }
    }

    pub async fn serve(online: Shared) -> String {
        let router = Router::new()
            .route("/rest/{method}", get(call))
            .with_state(online);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }
}

#[tokio::test]
async fn a_subsonic_server_is_a_source_of_albums() {
    let online = fake_subsonic::Shared::default();
    {
        let mut o = online.lock().unwrap();
        o.albums.push(fake_subsonic::album(
            "al-1",
            "Both Places",
            "Duo",
            &["a", "b"],
        ));
        o.albums
            .push(fake_subsonic::album("al-2", "Server Only", "Duo", &["c"]));
        o.cover = picture(300, 300, [200, 100, 0], ImageFormat::Jpeg);
    }
    let url = fake_subsonic::serve(online.clone()).await;
    let app = App::new().await;
    let admin = app.admin().await;
    album_files(
        &app.music().join("mine"),
        "Both Places",
        "Duo",
        &["a", "b"],
        &[],
    );
    app.library(&admin, "mine").await;

    let mut account = json!({"name": "My server", "url": url, "username": "ada",
        "password": "wrong"});
    let (status, _, _) = app
        .call("POST", "/api/subsonic", &admin, Some(account.clone()))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    account["password"] = json!("sesame");
    let (status, value, _) = app
        .call("POST", "/api/subsonic", &admin, Some(account.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let library = value["id"].as_i64().unwrap();
    app.run_scans().await;

    // Disk and server copies count once; the server's own album has its cover and composer.
    let page = app.get("/api/albums?sort=title", &admin).await;
    assert_eq!(page["total"], 2, "{page}");
    assert_eq!(app.get("/api/artists", &admin).await[0]["albums"], 2);
    let only = app.album_titled(&admin, "Server Only").await;
    assert_eq!(only["library"], "My server");
    assert_eq!(only["tracks"][0]["composer"], "Server Composer");
    assert_eq!(only["tracks"][0]["format"], "OPUS");
    assert!(only["cover_id"].is_i64());
    assert_eq!(
        app.album_titled(&admin, "Both Places").await["library"],
        "mine"
    );

    // The password is not stored as typed.
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT password FROM libraries WHERE id = $1")
        .bind(library)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(!sealed.windows(6).any(|w| w == b"sesame"));

    // Nothing changed: no covers fetched again, no files rewritten.
    let before = online.lock().unwrap().requests.len();
    app.rescan(library, false).await;
    let asked = online.lock().unwrap().requests.split_off(before);
    assert!(!asked.iter().any(|r| r == "getCoverArt"), "{asked:?}");
    let read: i32 = sqlx::query_scalar(
        "SELECT files_read FROM scan_runs WHERE library_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(library)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(read, 0);

    // A server that is down or empty removes nothing.
    online.lock().unwrap().broken = true;
    app.rescan(library, false).await;
    online.lock().unwrap().broken = false;
    let kept = std::mem::take(&mut online.lock().unwrap().albums);
    app.rescan(library, false).await;
    assert_eq!(app.get("/api/albums", &admin).await["total"], 2);
    let status: String = sqlx::query_scalar(
        "SELECT status FROM scan_runs WHERE library_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(library)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(status, "aborted");

    // An album really deleted on the server is marked missing.
    online.lock().unwrap().albums = kept[..1].to_vec();
    app.rescan(library, false).await;
    assert_eq!(
        app.get("/api/albums?missing=true", &admin).await["total"],
        1
    );

    // A saved password is never sent to a new address.
    let moved = json!({"name": "My server", "url": "http://127.0.0.1:1", "username": "ada",
        "password": ""});
    let path = format!("/api/subsonic/{library}");
    let (status, _, _) = app.call("PATCH", &path, &admin, Some(moved)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn server_accounts_are_private_even_from_admins() {
    let online = fake_subsonic::Shared::default();
    let url = fake_subsonic::serve(online).await;
    let app = App::new().await;
    let admin = app.admin().await;
    let new_user = json!({"username": "bo", "password": "another password"});
    app.call("POST", "/api/users", &admin, Some(new_user.clone()))
        .await;
    let (_, _, bo) = app.call("POST", "/api/login", "", Some(new_user)).await;
    let account = json!({"name": "Bo's", "url": url, "username": "ada", "password": "sesame"});
    let (status, value, _) = app.call("POST", "/api/subsonic", &bo, Some(account)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let library = value["id"].as_i64().unwrap();

    assert_eq!(app.get("/api/libraries", &admin).await, json!([]));
    let take = json!({"name": "mine now", "members": [1]});
    for (method, path, body) in [
        ("PATCH", format!("/api/libraries/{library}"), Some(take)),
        ("DELETE", format!("/api/libraries/{library}"), None),
        (
            "POST",
            format!("/api/libraries/{library}/scan"),
            Some(json!({})),
        ),
    ] {
        let (status, _, _) = app.call(method, &path, &admin, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    // Removing the person removes their saved account.
    app.call("DELETE", "/api/users/2", &admin, None).await;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM libraries")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

fn group(n: u32, title: &str, kind: &str, date: &str, secondary: &[&str]) -> Value {
    json!({"id": fake::id(n), "title": title, "primary-type": kind,
        "first-release-date": date, "secondary-types": secondary})
}

fn titles(list: &Value) -> Vec<&str> {
    let mut titles: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["title"].as_str().unwrap())
        .collect();
    titles.sort_unstable();
    titles
}

#[tokio::test]
async fn new_releases_statuses_and_wishlist_are_personal() {
    let online = fake::Shared::default();
    let today = chrono::Utc::now().date_naive().to_string();
    let artist = fake::id(850);
    {
        let mut o = online.lock().unwrap();
        o.releases
            .push(fake::release(1, 50, "Owned", "Duo", &["a"]));
        // The edition of the new album that turns up in the collection later.
        let mut later = fake::release(7, 52, "New One", "Duo", &["n"]);
        later["artist-credit"][0]["artist"]["id"] = json!(artist);
        o.releases.push(later);
        o.discographies.insert(
            artist.clone(),
            vec![
                group(50, "Owned", "Album", "1999", &[]),
                group(51, "Old One", "Album", "1990-05-01", &[]),
                group(52, "New One", "Album", &today, &[]),
                group(53, "Coming", "Album", "2999-01-01", &[]),
                group(54, "Concert", "Album", &today, &["Live"]),
                group(55, "Short One", "EP", &today, &[]),
            ],
        );
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    let root = app.music().join("mine");
    let owned = fake::id(1);
    album_files(
        &root,
        "Owned",
        "Duo",
        &["a"],
        &[(ItemKey::MusicBrainzReleaseId, &owned)],
    );
    let library = app.library(&admin, "mine").await;
    app.run_jobs().await;

    // Only what came out since the artist was first seen is new.
    let new = app.get("/api/releases/new", &admin).await;
    assert_eq!(titles(&new["releases"]), ["New One"]);
    assert_eq!(titles(&new["upcoming"]), ["Coming"]);

    let album = app.album_titled(&admin, "Owned").await;
    let page = app
        .get(&format!("/api/artists/{}", album["artist_id"]), &admin)
        .await;
    assert_eq!(
        titles(&page["releases"]),
        ["Coming", "New One", "Old One", "Owned"]
    );
    assert_eq!(page["artist"]["kind"], "Group");
    assert_eq!(page["artist"]["links"].as_array().unwrap().len(), 1);

    let statuses = app.get("/api/statuses", &admin).await;
    let listened = statuses[1]["id"].clone();
    let of = |title: &str| {
        page["releases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["title"] == title)
            .unwrap()
            .clone()
    };
    assert_eq!(of("Owned")["status_id"], listened);
    assert!(of("Old One")["status_id"].is_null());

    // Settings for one artist override the person's.
    let prefs = format!("/api/artists/{}/preferences", album["artist_id"]);
    let body = json!({"types": ["album", "ep"], "live": true});
    let (status, _, _) = app.call("PUT", &prefs, &admin, Some(body)).await;
    assert_eq!(status, StatusCode::OK);
    let new = app.get("/api/releases/new", &admin).await;
    assert_eq!(
        titles(&new["releases"]),
        ["Concert", "New One", "Short One"]
    );

    // Unfollowing an artist switches their notifications off; following again restores them.
    let artist = format!("/api/artists/{}", album["artist_id"]);
    let own = json!({"types": ["album", "ep"], "live": true});
    for (follow, notify) in [(false, false), (true, true)] {
        let mut body = app.get(&artist, &admin).await["overrides"].clone();
        body["follow"] = json!(follow);
        let (status, _, _) = app.call("PUT", &prefs, &admin, Some(body)).await;
        assert_eq!(status, StatusCode::OK);
        let page = app.get(&artist, &admin).await;
        assert_eq!(page["prefs"]["follow"], follow);
        assert_eq!(page["prefs"]["notify"], notify);
        // Someone with music here is in the collection whether or not they are followed. They
        // are in one of the lists for following and for not following.
        let list = app.get("/api/artists", &admin).await;
        assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
        for (show, wanted) in [("unfollowed", !follow), ("following", follow)] {
            let list = app.get(&format!("/api/artists?show={show}"), &admin).await;
            assert_eq!(list.as_array().unwrap().len(), usize::from(wanted), "{show}: {list}");
        }
        assert_eq!(app.get("/api/artists?show=aside", &admin).await, json!([]));
    }
    let (status, _, _) = app.call("PUT", &prefs, &admin, Some(own)).await;
    assert_eq!(status, StatusCode::OK);

    // Stopping tracking takes a new release off the list, whatever the settings say, and
    // giving it a status again puts it back.
    let new_one = fake::id(52);
    let state_path = format!("/api/releases/{new_one}/state");
    let unlistened = app.get("/api/statuses", &admin).await[0]["id"].clone();
    for (body, listed) in [
        (json!({"tracked": false}), vec!["Concert", "Short One"]),
        (
            json!({"status_id": unlistened}),
            vec!["Concert", "New One", "Short One"],
        ),
    ] {
        let (status, value, _) = app.call("POST", &state_path, &admin, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let new = app.get("/api/releases/new", &admin).await;
        assert_eq!(titles(&new["releases"]), listed);
        let detail = app.get(&format!("/api/releases/{new_one}"), &admin).await;
        assert_eq!(
            detail["release"]["status_id"].is_null(),
            listed.len() == 2,
            "{detail}"
        );
    }

    // Listening to it records when, and the note.
    // Something not owned cannot just be listened to: it is wanted, or it is set aside.
    let body = json!({"status_id": listened, "note": "Side two is better"});
    let (status, value, _) = app.call("POST", &state_path, &admin, Some(body)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
    let body = json!({"status_id": listened, "set_aside": true, "note": "Side two is better"});
    let (status, value, _) = app.call("POST", &state_path, &admin, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let new = app.get("/api/releases/new", &admin).await;
    assert_eq!(titles(&new["releases"]), ["Concert", "Short One"]);
    let detail = app.get(&format!("/api/releases/{new_one}"), &admin).await;
    assert_eq!(detail["history"][0]["what"], "Marked Listened. Set aside");
    assert_eq!(detail["release"]["set_aside"], true);
    assert_eq!(detail["history"][0]["note"], "Side two is better");
    assert!(detail["history"][0]["at"].is_string());

    app.call(
        "POST",
        &state_path,
        &admin,
        Some(json!({"wishlisted": true})),
    )
    .await;
    assert_eq!(
        titles(&app.get("/api/releases/wishlist", &admin).await),
        ["New One"]
    );
    // Enough to sort by.
    let wished = app.get("/api/releases/wishlist", &admin).await;
    assert!(wished[0]["artist_sort"].is_string());
    assert!(wished[0]["wished_at"].is_string());

    // Someone else sees none of it.
    let new_user = json!({"username": "bo", "password": "another password"});
    app.call("POST", "/api/users", &admin, Some(new_user.clone()))
        .await;
    let (_, _, bo) = app.call("POST", "/api/login", "", Some(new_user)).await;
    assert_eq!(app.get("/api/releases/wishlist", &bo).await, json!([]));
    assert_eq!(
        app.get("/api/releases/new", &bo).await["releases"],
        json!([])
    );
    let theirs = app.get(&format!("/api/releases/{new_one}"), &bo).await;
    assert_eq!(theirs["history"], json!([]));
    assert_eq!(theirs["release"]["wishlisted"], false);
    let (status, _, _) = app
        .call(
            "GET",
            &format!("/api/artists/{}", album["artist_id"]),
            &bo,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = app
        .call(
            "POST",
            &state_path,
            &bo,
            Some(json!({"status_id": listened})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Getting the album takes it off the wishlist and says so.
    let later = fake::id(7);
    album_files(
        &root,
        "New One",
        "Duo",
        &["n"],
        &[(ItemKey::MusicBrainzReleaseId, &later)],
    );
    app.rescan(library, false).await;
    app.run_jobs().await;
    assert_eq!(app.get("/api/releases/wishlist", &admin).await, json!([]));
    let detail = app.get(&format!("/api/releases/{new_one}"), &admin).await;
    assert!(detail["release"]["album_id"].is_i64());
    assert!(
        detail["history"][0]["what"]
            .as_str()
            .unwrap()
            .starts_with("Added to your")
    );

    // Statuses of their own can be added and removed; the built-in ones cannot.
    let (status, _, _) = app
        .call(
            "POST",
            "/api/statuses",
            &admin,
            Some(json!({"name": "Again"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let statuses = app.get("/api/statuses", &admin).await;
    let (status, _, _) = app
        .call("DELETE", &format!("/api/statuses/{listened}"), &admin, None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let path = format!("/api/statuses/{}", statuses[2]["id"]);
    let (status, _, _) = app.call("DELETE", &path, &admin, None).await;
    assert_eq!(status, StatusCode::OK);
}

/// Stands in for ntfy, Discord and a webhook receiver.
mod receiver {
    use std::sync::{Arc, Mutex};

    use axum::{Json, Router, extract::State, http::StatusCode, http::Uri};
    use serde_json::Value;

    #[derive(Default)]
    pub struct Inbox {
        pub got: Vec<(String, Value)>,
        pub refusing: bool,
    }

    pub type Shared = Arc<Mutex<Inbox>>;

    async fn take(State(state): State<Shared>, uri: Uri, Json(body): Json<Value>) -> StatusCode {
        let mut state = state.lock().unwrap();
        if state.refusing {
            return StatusCode::BAD_GATEWAY;
        }
        state.got.push((uri.path().to_string(), body));
        StatusCode::OK
    }

    pub async fn serve(state: Shared) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new()
            .fallback(axum::routing::post(take))
            .with_state(state);
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }
}

#[tokio::test]
async fn new_releases_are_sent_once_and_listed_in_the_feed() {
    let online = fake::Shared::default();
    let today = chrono::Utc::now().date_naive().to_string();
    let artist = fake::id(850);
    {
        let mut o = online.lock().unwrap();
        o.releases
            .push(fake::release(1, 50, "Owned", "Duo", &["a"]));
        o.discographies.insert(
            artist.clone(),
            vec![
                group(50, "Owned", "Album", "1999", &[]),
                group(52, "New @everyone <One>", "Album", &today, &[]),
                group(53, "Coming", "Album", "2999-01-01", &[]),
            ],
        );
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    let owned = fake::id(1);
    album_files(
        &app.music().join("mine"),
        "Owned",
        "Duo",
        &["a"],
        &[(ItemKey::MusicBrainzReleaseId, &owned)],
    );
    app.library(&admin, "mine").await;

    let inbox = receiver::Shared::default();
    let out = receiver::serve(inbox.clone()).await;
    for (kind, path) in [
        ("ntfy", "/music"),
        ("discord", "/hook"),
        ("webhook", "/json"),
    ] {
        let body =
            json!({"kind": kind, "url": format!("{out}{path}"), "base": "http://here:8080/x"});
        let (status, value, _) = app
            .call("POST", "/api/notifications/channels", &admin, Some(body))
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
    }
    let body = json!({"base": "http://here:8080"});
    app.call("POST", "/api/notifications/feed", &admin, Some(body))
        .await;
    app.run_jobs().await;

    // Nothing is delivered while the other end refuses, and nothing is lost.
    inbox.lock().unwrap().refusing = true;
    notify::run_once(&app.state).await.unwrap();
    let overview = app.get("/api/notifications", &admin).await;
    assert_eq!(
        overview["channels"][0]["last_error"],
        "The address answered 502."
    );
    assert_eq!(overview["channels"].as_array().unwrap().len(), 3);
    assert!(
        !overview.to_string().contains("/music"),
        "addresses are not sent back"
    );

    // A working test ends the wait.
    inbox.lock().unwrap().refusing = false;
    for channel in overview["channels"].as_array().unwrap() {
        let path = format!("/api/notifications/channels/{}/test", channel["id"]);
        app.call("POST", &path, &admin, None).await;
    }
    inbox.lock().unwrap().got.clear();
    notify::run_once(&app.state).await.unwrap();
    notify::run_once(&app.state).await.unwrap();
    {
        let got = inbox.lock().unwrap().got.clone();
        assert_eq!(got.len(), 3, "{got:?}");
        let at = |path: &str| got.iter().find(|(p, _)| p == path).unwrap().1.clone();
        let ntfy = at("/");
        assert_eq!(ntfy["topic"], "music");
        assert!(
            ntfy["message"]
                .as_str()
                .unwrap()
                .starts_with("Duo: New @everyone <One>")
        );
        assert_eq!(
            ntfy["click"],
            format!("http://here:8080/releases/{}", fake::id(52))
        );
        assert_eq!(at("/hook")["allowed_mentions"], json!({"parse": []}));
        assert_eq!(at("/json")["releases"].as_array().unwrap().len(), 1);
    }

    // The feed needs no sign-in, only its own address.
    let feed = app.get("/api/notifications", &admin).await["feed"].clone();
    let path = feed
        .as_str()
        .unwrap()
        .strip_prefix("http://here:8080")
        .unwrap()
        .to_string();
    let request = Request::builder().uri(&path).body(Body::empty()).unwrap();
    let res = app.router.clone().oneshot(request).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), 100_000)
        .await
        .unwrap();
    let xml = String::from_utf8(body.to_vec()).unwrap();
    assert!(xml.contains("Duo: New @everyone &lt;One&gt;"), "{xml}");
    assert!(!xml.contains("Coming"));

    let (status, _, _) = app.call("GET", "/api/feed/0000", "", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    app.call("DELETE", "/api/notifications/feed", &admin, None)
        .await;
    let (status, _, _) = app.call("GET", &path, "", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn buying_owning_by_hand_upgrades_and_covers() {
    let online = fake::Shared::default();
    let artist = fake::id(850);
    {
        let mut o = online.lock().unwrap();
        o.releases
            .push(fake::release(1, 50, "Owned", "Duo", &["a", "b"]));
        // A later edition with the same two recordings and one more.
        // It also has a second, different "b", as an edition with a demo does.
        let mut deluxe = fake::release(2, 50, "Owned", "Duo", &["a", "b", "Bonus", "b"]);
        for i in 0..2 {
            deluxe["media"][0]["tracks"][i]["recording"]["id"] = json!(fake::id(100 + i as u32));
        }
        deluxe["media"][0]["tracks"][2]["recording"]["disambiguation"] = json!("live, 2013: New York City, NY, USA");
        deluxe["relations"] = json!([{"type": "purchase for download",
            "url": {"resource": "https://duo.bandcamp.com/album/owned-deluxe"}}]);
        o.releases.push(deluxe);
        // A clean edit: the same songs as other recordings, which is nothing to upgrade to.
        o.releases
            .push(fake::release(3, 50, "Owned", "Duo", &["A", "b!"]));
        // A remaster with one more song: only that song is new, whatever the notes on the others.
        o.releases.push(fake::release(
            7,
            50,
            "Owned",
            "Duo",
            &["a (Remastered)", "b [2022 Remaster]", "c"],
        ));
        // A recording the files carry, though the matched release lists another.
        o.releases
            .push(fake::release(5, 50, "Owned", "Duo", &["a / hidden track"]));
        // The one release in this discography that is not in the collection.
        o.releases
            .push(fake::release(6, 51, "Old One", "Duo", &["x", "y"]));
        for (n, color) in [(1, [200, 0, 0]), (2, [0, 0, 200])] {
            o.covers.insert(
                format!("release/{}", fake::id(n)),
                picture(600, 600, color, ImageFormat::Png),
            );
        }
        o.discographies.insert(
            artist.clone(),
            vec![
                group(50, "Owned", "Album", "1999", &[]),
                group(51, "Old One", "Album", "1990", &[]),
            ],
        );
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    let owned = fake::id(1);
    album_files(
        &app.music().join("mine"),
        "Owned",
        "Duo",
        &["a", "b"],
        &[
            (ItemKey::MusicBrainzReleaseId, &owned),
            (ItemKey::MusicBrainzRecordingId, &fake::id(500)),
        ],
    );
    app.library(&admin, "mine").await;
    app.run_jobs().await;

    let detail = app
        .get(&format!("/api/releases/{}", fake::id(50)), &admin)
        .await;
    assert_eq!(detail["upgrades"].as_array().unwrap().len(), 2, "{detail}");
    assert_eq!(detail["upgrades"][0]["more"], 2);
    assert_eq!(detail["upgrades"][0]["tracks"], json!([{"title": "Bonus", "note": "live"}, {"title": "b", "note": null}]));
    assert_eq!(detail["upgrades"][1]["more"], 1);
    assert_eq!(detail["upgrades"][1]["tracks"], json!([{"title": "c", "note": null}]));
    let upgradable = app.get("/api/releases/upgrades", &admin).await;
    assert_eq!(titles(&upgradable), ["Owned"]);
    assert_eq!(upgradable[0]["editions"][0]["more"], 2);
    assert!(
        !upgradable[0]["buy"].as_array().unwrap().is_empty(),
        "{upgradable}"
    );

    // The check can be turned off for one release, and on again.
    let group = format!("/api/releases/{}", fake::id(50));
    let state = format!("{group}/state");
    app.call("POST", &state, &admin, Some(json!({"upgrades": false})))
        .await;
    assert_eq!(app.get("/api/releases/upgrades", &admin).await, json!([]));
    assert_eq!(app.get(&group, &admin).await["upgrades"], json!([]));
    app.call("POST", &state, &admin, Some(json!({"upgrades": true})))
        .await;
    assert_eq!(
        app.get(&group, &admin).await["upgrades"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Store links are there without wishing for anything.
    let unwished = app
        .get(&format!("/api/releases/{}", fake::id(51)), &admin)
        .await;
    assert_eq!(unwished["release"]["wishlisted"], false);
    assert_eq!(unwished["release"]["buy"][0]["to"], "search", "{unwished}");

    // Wishing for it brings links: the artist has no store page, so a search.
    let old = format!("/api/releases/{}", fake::id(51));
    app.call(
        "POST",
        &format!("{old}/state"),
        &admin,
        Some(json!({"wishlisted": true})),
    )
    .await;
    app.run_jobs().await;
    let wishlist = app.get("/api/releases/wishlist", &admin).await;
    assert_eq!(wishlist[0]["buy"][0]["to"], "search", "{wishlist}");

    // A release not in the collection lists its tracks from MusicBrainz; an owned one has files.
    let listed = app.get(&old, &admin).await;
    assert_eq!(listed["tracks_pending"], false, "{listed}");
    assert_eq!(listed["tracks"][0]["title"], "x", "{listed}");
    assert_eq!(listed["tracks"].as_array().unwrap().len(), 2);
    assert_eq!(app.get(&group, &admin).await["tracks"], json!([]));

    // Owning it on vinyl takes it off the wishlist and keeps the fact.
    let (status, value, _) = app
        .call(
            "POST",
            &format!("{old}/state"),
            &admin,
            Some(json!({"held": "vinyl"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(app.get("/api/releases/wishlist", &admin).await, json!([]));
    // It is in the collection now, listened to, and cannot be untracked.
    let shelf = app.get("/api/albums?sort=title&manual=true", &admin).await;
    assert_eq!(shelf["total"], 1);
    assert_eq!(shelf["albums"][0]["title"], "Old One");
    assert_eq!(shelf["albums"][0]["media"], "vinyl");
    assert!(shelf["albums"][0]["id"].is_null());
    let hits = app.get("/api/search?q=old", &admin).await;
    assert_eq!(hits["albums"][0]["title"], "Old One");
    assert!(hits["albums"][0]["release_group_id"].is_string());
    let owned = app.get("/api/albums?sort=title", &admin).await;
    assert_eq!(owned["total"], 2);
    let first = app.get("/api/albums?sort=title&limit=1", &admin).await;
    let rest = app
        .get(
            &format!(
                "/api/albums?sort=title&limit=9&after_id={}&after_key={}",
                first["next"]["after_id"].as_str().unwrap(),
                first["next"]["after_key"]
                    .as_str()
                    .unwrap()
                    .bytes()
                    .map(|b| format!("%{b:02x}"))
                    .collect::<String>()
            ),
            &admin,
        )
        .await;
    assert_eq!(rest["albums"].as_array().unwrap().len(), 1);
    let detail = app.get(&old, &admin).await;
    assert_eq!(
        detail["release"]["status_id"],
        app.get("/api/statuses", &admin).await[1]["id"]
    );
    let (status, _, _) = app
        .call(
            "POST",
            &format!("{old}/state"),
            &admin,
            Some(json!({"tracked": false})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Search forgives accents, punctuation and a slip of the keys.
    let hit =
        async |q: &str| app.get(&format!("/api/search?q={q}"), &admin).await["albums"].clone();
    assert_eq!(hit("%C3%93ld%20on%C3%A9").await[0]["title"], "Old One");
    assert_eq!(hit("old-one").await[0]["title"], "Old One");
    assert_eq!(hit("olde%20one").await[0]["title"], "Old One");
    assert_eq!(hit("ownd").await[0]["title"], "Owned");
    assert_eq!(hit("zzzz").await, json!([]));
    assert_eq!(app.get("/api/albums?q=ownd", &admin).await["total"], 1);

    // The collection filters by year, status and type.
    let total =
        async |query: &str| app.get(&format!("/api/albums?{query}"), &admin).await["total"].clone();
    let statuses = app.get("/api/statuses", &admin).await;
    assert_eq!(
        total("year_from=1999&year_to=1999").await,
        0,
        "files carry no year"
    );
    assert_eq!(total("type=album").await, 2, "the files and the vinyl");
    assert_eq!(total("type=single").await, 0);
    assert_eq!(total(&format!("status={}", statuses[1]["id"])).await, 2);
    assert_eq!(total(&format!("status={}", statuses[0]["id"])).await, 0);
    assert_eq!(total("wishlisted=true").await, 0);

    // Another edition's cover can be chosen, for this person only.
    let album = app.album_titled(&admin, "Owned").await;
    let covers = format!("/api/albums/{}/covers", album["id"]);
    app.call("POST", &covers, &admin, None).await;
    app.run_jobs().await;
    let found = app.get(&covers, &admin).await;
    assert_eq!(found["searched"], true);
    let option = found["options"].as_array().unwrap().last().unwrap()["image_id"].clone();
    let (status, _, _) = app
        .call("PUT", &covers, &admin, Some(json!({"image_id": option})))
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(app.album_titled(&admin, "Owned").await["cover_id"], option);
    let (status, _, _) = app
        .call("PUT", &covers, &admin, Some(json!({"image_id": 999999})))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = app
        .call(
            "PUT",
            "/api/covers/order",
            &admin,
            Some(json!({"order": "largest"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn an_album_by_several_artists_belongs_to_each() {
    let online = fake::Shared::default();
    {
        let mut o = online.lock().unwrap();
        let mut shared = fake::release(1, 50, "Concertos", "Composer", &["a", "b"]);
        shared["artist-credit"] = json!([
            {"name": "Composer", "joinphrase": "; ",
             "artist": {"id": fake::id(850), "name": "The Composer"}},
            {"name": "Soloist", "artist": {"id": fake::id(851), "name": "Zoë Soloist"}},
        ]);
        o.releases.push(shared);
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    let release = fake::id(1);
    album_files(
        &app.music().join("mine"),
        "Concertos",
        "Composer; Soloist",
        &["a", "b"],
        &[(ItemKey::MusicBrainzReleaseId, &release)],
    );
    let library = app.library(&admin, "mine").await;
    app.run_jobs().await;

    // A rescan rebuilds albums from their files, and has to keep the credits.
    for rescanned in [false, true] {
        if rescanned {
            app.rescan(library, true).await;
            app.run_jobs().await;
        }
        let album = app.album_titled(&admin, "Concertos").await;
        // The line under the cover stays what the files say.
        assert_eq!(album["artist"], "Composer; Soloist");
        let artists = app.get("/api/artists", &admin).await;
        let names: Vec<&str> = artists
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["The Composer", "Zoë Soloist"]);
        assert_eq!(album["artists"][0]["name"], "The Composer", "{album}");
        assert_eq!(album["artists"][1]["name"], "Zoë Soloist");
        for artist in artists.as_array().unwrap() {
            let id = &artist["id"];
            let theirs = app
                .get(&format!("/api/albums?artist_id={id}"), &admin)
                .await;
            assert_eq!(theirs["total"], 1);
            let page = app.get(&format!("/api/artists/{id}"), &admin).await;
            assert_eq!(page["artist"]["tracked"], true, "{page}");
        }
        assert_eq!(app.get("/api/albums?q=zoe", &admin).await["total"], 1);
    }
}

#[tokio::test]
async fn an_artist_can_be_added_by_name_and_removed() {
    let online = fake::Shared::default();
    let mbid = fake::id(870);
    online
        .lock()
        .unwrap()
        .discographies
        .insert(mbid.clone(), vec![group(60, "Debut", "Album", "1999", &[])]);
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    let library = app.library(&admin, "mine").await;

    let found = app.get("/api/artists/search?q=Newcomers", &admin).await;
    assert_eq!(found[0]["mbid"], mbid);
    assert_eq!(found[0]["id"], Value::Null);
    assert_eq!(found[0]["from"], "Umeå");
    assert_eq!(found[0]["began"], "1990");
    assert_eq!(found[0]["genres"], json!(["rock", "pop"]));
    assert_eq!(found[0]["aliases"], json!(["The New Ones"]));
    for wrong in ["../release", "89ad4ac3-39f7-470e-963a-56509c546377"] {
        let body = Some(json!({"mbid": wrong}));
        let (status, _, _) = app.call("POST", "/api/artists", &admin, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
    }

    let body = Some(json!({"mbid": mbid}));
    let (status, added, _) = app.call("POST", "/api/artists", &admin, body).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    // Their page opens before MusicBrainz has been asked how much they released.
    let waiting = app
        .get(&format!("/api/artists/{}", added["id"]), &admin)
        .await;
    assert_eq!(waiting["artist"]["fetching"], false, "{waiting}");
    app.run_jobs().await;
    let artist = format!("/api/artists/{}", added["id"]);
    // A switch put back to how it usually is leaves nothing particular to the artist.
    let preferences = format!("{artist}/preferences");
    for (live, own) in [(true, json!({"live": true})), (false, json!({}))] {
        app.call("PUT", &preferences, &admin, Some(json!({"live": live})))
            .await;
        assert_eq!(app.get(&artist, &admin).await["overrides"], own);
    }
    // Asking again reads them at once, however recently they were read.
    let before = app.get(&artist, &admin).await["artist"].clone();
    assert_eq!(before["refreshing"], false, "{before}");
    let (status, value, _) = app
        .call("POST", &format!("{artist}/refresh"), &admin, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(app.get(&artist, &admin).await["artist"]["refreshing"], true);
    app.run_jobs().await;
    let after = app.get(&artist, &admin).await["artist"].clone();
    assert_eq!(after["refreshing"], false, "{after}");
    assert_ne!(after["fetched_at"], before["fetched_at"]);
    // A scan clears out artists with no albums, but not ones asked for.
    app.rescan(library, true).await;
    let list = app.get("/api/artists?show=following", &admin).await;
    assert_eq!(app.get("/api/artists", &admin).await, json!([]));
    assert_eq!(list[0]["name"], "Newcomers");
    assert_eq!(list[0]["albums"], 0);
    assert_eq!(list[0]["followed"], true);
    let path = format!("/api/artists/{}", added["id"]);
    let page = app.get(&path, &admin).await;
    assert_eq!(page["artist"]["added"], true);
    assert_eq!(page["artist"]["tracked"], true);
    assert_eq!(page["releases"][0]["title"], "Debut", "{page}");
    // Their picture comes from TheAudioDB, which is credited for it.
    assert_eq!(page["artist"]["portrait_credit"], "TheAudioDB");
    let photo = page["artist"]["portrait_id"].as_i64().expect("a photo");
    assert_eq!(
        app.get("/api/artists?show=following", &admin).await[0]["image_id"],
        photo
    );
    let (status, _, _) = app
        .call("GET", &format!("/api/images/{photo}/250"), &admin, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let again = app.get("/api/artists/search?q=Newcomers", &admin).await;
    assert_eq!(again[0]["id"], added["id"]);

    // Following from today leaves what is already out alone.
    let new = app.get("/api/releases/new", &admin).await;
    assert_eq!(new["releases"], json!([]), "{new}");

    let (status, value, _) = app.call("DELETE", &path, &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(app.get("/api/artists", &admin).await, json!([]));
    let (status, _, _) = app.call("GET", &path, &admin, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Following all brings it up as new, though not as something to be notified about.
    for (follow, waiting, followed) in [("all", 1, true), ("none", 0, false)] {
        let body = Some(json!({"mbid": mbid, "follow": follow}));
        let (status, added, _) = app.call("POST", "/api/artists", &admin, body).await;
        assert_eq!(status, StatusCode::OK, "{added}");
        app.run_jobs().await;
        let new = app.get("/api/releases/new", &admin).await;
        assert_eq!(
            new["releases"].as_array().unwrap().len(),
            waiting,
            "{follow}: {new}"
        );
        let path = format!("/api/artists/{}", added["id"]);
        let page = app.get(&path, &admin).await;
        assert_eq!(page["prefs"]["follow"], followed, "{follow}");
        engramstack::notify::run_once(&app.state).await.unwrap();
        let told: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        assert_eq!(told, 0, "{follow}");
        let (status, _, _) = app.call("DELETE", &path, &admin, None).await;
        assert_eq!(status, StatusCode::OK);
    }
}

#[tokio::test]
async fn an_artist_with_too_many_releases_lists_the_newest() {
    let online = fake::Shared::default();
    let artist = fake::id(850);
    {
        let mut o = online.lock().unwrap();
        o.releases
            .push(fake::release(1, 50, "Owned", "Duo", &["a"]));
        let mut groups = vec![group(50, "Owned", "Album", "1999", &[])];
        // Sixty-nine more, one a year, so seventy in all.
        for n in 0..69u32 {
            let date = (1930 + n).to_string();
            groups.push(group(100 + n, &format!("Old {n}"), "Album", &date, &[]));
        }
        o.discographies.insert(artist, groups);
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    album_files(
        &app.music().join("mine"),
        "Owned",
        "Duo",
        &["a"],
        &[(ItemKey::MusicBrainzReleaseId, &fake::id(1))],
    );
    app.library(&admin, "mine").await;
    app.run_jobs().await;

    let album = app.album_titled(&admin, "Owned").await;
    let page = app
        .get(&format!("/api/artists/{}", album["artist_id"]), &admin)
        .await;
    assert_eq!(page["artist"]["release_count"], 70);
    assert_eq!(page["artist"]["fetching"], false);
    assert_eq!(page["page_size"], 50);
    // The owned one, and the newest fifty of the rest: 1998 back to 1949.
    let listed = titles(&page["releases"]);
    assert_eq!(listed.len(), 51, "{listed:?}");
    assert!(listed.contains(&"Owned") && listed.contains(&"Old 68") && listed.contains(&"Old 19"));
    assert!(!listed.contains(&"Old 18") && !listed.contains(&"Old 0"));
    assert_eq!(page["older"], 19);

    // More can be asked for, until there are no more.
    let url = format!("/api/artists/{}", album["artist_id"]);
    let more = app.get(&format!("{url}?limit=100"), &admin).await;
    assert_eq!(more["releases"].as_array().unwrap().len(), 70);
    assert_eq!(more["older"], 0);

    // A search looks through every release, however old.
    let found = app.get(&format!("{url}?q=old%2039"), &admin).await;
    assert_eq!(titles(&found["releases"]), ["Old 39"]);
    assert_eq!(found["older"], 0);
}

#[tokio::test]
async fn a_long_artist_list_is_refreshed_by_asking_for_what_is_new() {
    let online = fake::Shared::default();
    let artist = fake::id(850);
    {
        let mut o = online.lock().unwrap();
        o.releases
            .push(fake::release(1, 50, "Owned", "Duo", &["a"]));
        let mut groups = vec![group(50, "Owned", "Album", "1999", &[])];
        for n in 0..120u32 {
            let date = (1900 + n).to_string();
            groups.push(group(100 + n, &format!("Old {n}"), "Album", &date, &[]));
        }
        o.discographies.insert(artist.clone(), groups);
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    album_files(
        &app.music().join("mine"),
        "Owned",
        "Duo",
        &["a"],
        &[(ItemKey::MusicBrainzReleaseId, &fake::id(1))],
    );
    app.library(&admin, "mine").await;
    app.run_jobs().await;
    let album = app.album_titled(&admin, "Owned").await;
    let url = format!("/api/artists/{}?limit=500", album["artist_id"]);
    let count = async || {
        app.get(&url, &admin).await["releases"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(count().await, 121);
    let asked = |online: &fake::Shared| std::mem::take(&mut online.lock().unwrap().requests);
    let refresh = async || {
        sqlx::query("UPDATE artists SET fetched_at = now() - interval '4 days'")
            .execute(&app.state.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO jobs (kind, ref, priority) SELECT 'artist', id::text, 40 FROM artists WHERE mbid IS NOT NULL ON CONFLICT DO NOTHING")
            .execute(&app.state.db)
            .await
            .unwrap();
        app.run_jobs().await;
    };
    asked(&online);

    // Nothing new: only the count is asked for.
    refresh().await;
    let requests = asked(&online);
    assert!(
        requests.iter().any(|r| r.starts_with("count ")),
        "{requests:?}"
    );
    assert!(
        !requests
            .iter()
            .any(|r| r.starts_with("discography ") || r.starts_with("since "))
    );
    assert_eq!(count().await, 121);

    // Something new: found by asking for releases from the year of the newest one held.
    online
        .lock()
        .unwrap()
        .discographies
        .get_mut(&artist)
        .unwrap()
        .push(group(400, "Brand new", "Album", "2021", &[]));
    refresh().await;
    let requests = asked(&online);
    assert!(
        requests.iter().any(|r| r.ends_with(" 2019")),
        "{requests:?}"
    );
    assert!(!requests.iter().any(|r| r.starts_with("discography ")));
    assert_eq!(count().await, 122);

    // Something added with an old date cannot be found that way, so the whole list is read.
    online
        .lock()
        .unwrap()
        .discographies
        .get_mut(&artist)
        .unwrap()
        .push(group(401, "Found in the attic", "Album", "1950", &[]));
    refresh().await;
    let requests = asked(&online);
    assert!(
        requests.iter().any(|r| r.starts_with("discography ")),
        "{requests:?}"
    );
    assert_eq!(count().await, 123);

    // A month on, the whole list is read in any case.
    sqlx::query("UPDATE artists SET full_at = now() - interval '31 days'")
        .execute(&app.state.db)
        .await
        .unwrap();
    refresh().await;
    assert!(asked(&online).iter().any(|r| r.starts_with("discography ")));
}

#[tokio::test]
async fn artists_with_nothing_released_lately_are_refreshed_less_often() {
    let app = App::start(None).await;
    let admin = app.admin().await;
    let _ = admin;
    let db = &app.state.db;
    let year = chrono::Datelike::year(&chrono::Utc::now());
    // (name, newest release, days since last looked at)
    let artists = [
        ("Lately", Some(year - 4), 4),
        ("Lately but soon", Some(year - 4), 2),
        ("Long ago", Some(year - 6), 4),
        ("Long ago, a fortnight", Some(year - 6), 15),
        ("Nothing listed", None, 4),
    ];
    for (n, (name, newest, days)) in artists.iter().enumerate() {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO artists (name, sort_name, name_key, mbid, fetched_at) \
             VALUES ($1, $1, $1, $2, now() - make_interval(days => $3)) RETURNING id",
        )
        .bind(name)
        .bind(fake::id(700 + n as u32))
        .bind(days)
        .fetch_one(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO user_artists (user_id, artist_id) SELECT id, $1 FROM users LIMIT 1",
        )
        .bind(id)
        .execute(db)
        .await
        .unwrap();
        if let Some(newest) = newest {
            let group = fake::id(750 + n as u32);
            sqlx::query(
                "INSERT INTO mb_release_groups (id, title, artist_credit, first_release_date) \
                 VALUES ($1, 'Album', $2, $3)",
            )
            .bind(&group)
            .bind(name)
            .bind(newest.to_string())
            .execute(db)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO artist_release_groups (artist_id, release_group_id) VALUES ($1, $2)",
            )
            .bind(id)
            .bind(&group)
            .execute(db)
            .await
            .unwrap();
        }
    }
    sqlx::query("DELETE FROM jobs").execute(db).await.unwrap();
    mb::schedule_artists(db).await.unwrap();
    let mut queued: Vec<String> = sqlx::query_scalar(
        "SELECT a.name FROM jobs j JOIN artists a ON a.id::text = j.ref WHERE j.kind = 'artist'",
    )
    .fetch_all(db)
    .await
    .unwrap();
    queued.sort();
    assert_eq!(queued, ["Lately", "Long ago, a fortnight"]);
}

#[tokio::test]
async fn an_album_can_be_of_a_release_group_when_no_edition_is_the_same() {
    let online = fake::Shared::default();
    let artist = fake::id(850);
    {
        let mut o = online.lock().unwrap();
        o.releases
            .push(fake::release(1, 50, "Owned", "Duo", &["a", "b"]));
        o.releases.push(fake::release(
            2,
            50,
            "Owned",
            "Duo",
            &["a", "b", "c", "Bonus"],
        ));
        o.discographies.insert(
            artist.clone(),
            vec![group(50, "Owned", "Album", "1999", &[])],
        );
    }
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    // Three tracks, where the editions have two and four.
    album_files(
        &app.music().join("mine"),
        "Owned",
        "Duo",
        &["a", "b", "c"],
        &[],
    );
    let library = app.library(&admin, "mine").await;
    app.run_jobs().await;

    let album = app.album_titled(&admin, "Owned").await;
    let found = app.match_of(&admin, &album).await;
    assert_eq!(found["state"], "review");
    let release = format!("/api/releases/{}", fake::id(50));

    let path = format!("/api/albums/{}/match", album["id"]);
    let pick = json!({"action": "group", "release": fake::id(1)});
    let (status, _, _) = app.call("POST", &path, &admin, Some(pick)).await;
    assert_eq!(status, StatusCode::OK);
    app.run_jobs().await;

    let found = app.match_of(&admin, &album).await;
    assert_eq!(found["state"], "matched");
    assert_eq!(found["source"], "manual");
    assert!(found["release_id"].is_null(), "{found}");
    assert_eq!(found["release_group_id"], fake::id(50).as_str());
    assert_eq!(found["group_title"], "Owned");
    // Its editions are listed to choose from, and the artist is known from it.
    assert_eq!(found["editions"].as_array().unwrap().len(), 2);
    let artist_mbid: Option<String> = sqlx::query_scalar(
        "SELECT ar.mbid FROM albums a JOIN artists ar ON ar.id = a.album_artist_id WHERE a.id = $1",
    )
    .bind(album["id"].as_i64().unwrap())
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(artist_mbid.as_deref(), Some(artist.as_str()));

    // It is owned, with nothing marking it as partial, and the larger edition is an upgrade.
    let detail = app.get(&release, &admin).await;
    assert_eq!(detail["release"]["album_id"], album["id"], "{detail}");
    assert_eq!(detail["release"]["partial"], false);
    assert_eq!(detail["upgrades"][0]["more"], 1, "{detail}");
    assert_eq!(detail["upgrades"][0]["tracks"], json!([{"title": "Bonus", "note": null}]));
    let shown = app
        .get(&format!("/api/albums/{}", album["id"]), &admin)
        .await;
    assert_eq!(shown["release_group_id"], fake::id(50).as_str());

    // A rescan leaves the choice alone.
    app.rescan(library, true).await;
    app.run_jobs().await;
    let found = app.match_of(&admin, &album).await;
    assert!(
        found["release_id"].is_null() && found["state"] == "matched",
        "{found}"
    );

    // Choosing an edition afterwards gives it one; saying it isn't on MusicBrainz takes the group away.
    let pick = json!({"action": "use", "release": fake::id(2)});
    app.call("POST", &path, &admin, Some(pick)).await;
    app.run_jobs().await;
    let found = app.match_of(&admin, &album).await;
    assert_eq!(found["release_id"], fake::id(2).as_str());
    assert_eq!(found["release_group_id"], fake::id(50).as_str());
    app.call("POST", &path, &admin, Some(json!({"action": "reject"})))
        .await;
    let found = app.match_of(&admin, &album).await;
    assert!(found["release_group_id"].is_null(), "{found}");
    assert!(app.get(&release, &admin).await["release"]["album_id"].is_null());
}

#[tokio::test]
async fn songs_not_on_the_edition_are_extras_until_a_person_says_otherwise() {
    let online = fake::Shared::default();
    online
        .lock()
        .unwrap()
        .releases
        .push(fake::release(1, 50, "Owned", "Duo", &["Alpha", "Omega"]));
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    let owned = fake::id(1);
    album_files(
        &app.music().join("mine"),
        "Owned",
        "Duo",
        &["Alpha", "Omega", "Something Else"],
        &[(ItemKey::MusicBrainzReleaseId, &owned)],
    );
    let library = app.library(&admin, "mine").await;
    app.run_jobs().await;

    let extras = |album: &Value| -> Vec<String> {
        album["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["extra"] == true)
            .map(|t| t["title"].as_str().unwrap().to_string())
            .collect()
    };
    let album = app.album_titled(&admin, "Owned").await;
    assert_eq!(extras(&album), ["Something Else"], "{album}");
    let release = format!("/api/releases/{}", fake::id(50));
    assert_eq!(app.get(&release, &admin).await["release"]["partial"], false);

    // Moving it back holds against later scans.
    let song = album["tracks"][2]["id"].clone();
    let path = format!("/api/albums/{}/files/{song}/extra", album["id"]);
    let (status, _, _) = app
        .call("POST", &path, &admin, Some(json!({"extra": false})))
        .await;
    assert_eq!(status, StatusCode::OK);
    app.rescan(library, true).await;
    app.run_jobs().await;
    let album = app.album_titled(&admin, "Owned").await;
    assert!(extras(&album).is_empty(), "{album}");
    assert_eq!(album["tracks"][2]["moved"], true);

    // With the album known but not which edition, every song is a track.
    let path = format!("/api/albums/{}/match", album["id"]);
    let (status, _, _) = app
        .call(
            "POST",
            &path,
            &admin,
            Some(json!({"action": "group", "release": owned})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let path = format!("/api/albums/{}/files/{song}/extra", album["id"]);
    app.call("POST", &path, &admin, Some(json!({"extra": true})))
        .await;
    app.call("POST", &path, &admin, Some(json!({"extra": false})))
        .await;
    let album = app.album_titled(&admin, "Owned").await;
    assert!(extras(&album).is_empty(), "{album}");

    // With the release no longer known, every song is a track.
    let first = album["tracks"][0]["id"].clone();
    let path = format!("/api/albums/{}/files/{first}/extra", album["id"]);
    app.call("POST", &path, &admin, Some(json!({"extra": true})))
        .await;
    let path = format!("/api/albums/{}/match", album["id"]);
    app.call("POST", &path, &admin, Some(json!({"action": "reject"})))
        .await;
    let album = app.album_titled(&admin, "Owned").await;
    assert_eq!(
        extras(&album),
        ["Alpha"],
        "only what a person moved: {album}"
    );
}

#[tokio::test]
async fn an_artist_whose_listened_albums_are_all_set_aside_is_not_followed() {
    let online = fake::Shared::default();
    let mbid = fake::id(870);
    online.lock().unwrap().discographies.insert(
        mbid.clone(),
        vec![
            group(60, "First", "Album", "1999", &[]),
            group(61, "Second", "Album", "2003", &[]),
        ],
    );
    let app = App::start(Some(&fake::serve(online.clone()).await)).await;
    let admin = app.admin().await;
    let body = Some(json!({"mbid": mbid}));
    let (status, added, _) = app.call("POST", "/api/artists", &admin, body).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    app.run_jobs().await;
    let artist = format!("/api/artists/{}", added["id"]);
    let statuses = app.get("/api/statuses", &admin).await;
    let (unlistened, listened) = (statuses[0]["id"].clone(), statuses[1]["id"].clone());
    let state = |n: u32| format!("/api/releases/{}/state", fake::id(n));
    let post = |path: String, body: Value| {
        let admin = admin.clone();
        let app = &app;
        async move { app.call("POST", &path, &admin, Some(body)).await }
    };
    let stale = || async {
        sqlx::query("UPDATE artists SET fetched_at = now() - interval '90 days'")
            .execute(&app.state.db)
            .await
            .unwrap();
        sqlx::query("DELETE FROM jobs").execute(&app.state.db).await.unwrap();
        mb::schedule_artists(&app.state.db).await.unwrap();
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs WHERE kind = 'artist'")
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    assert_eq!(stale().await, 1, "followed, so read again");

    // Setting aside follows listening, and listening ends in a choice.
    let (status, _, _) = post(state(60), json!({"set_aside": true})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = post(state(60), json!({"status_id": listened})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let body = json!({"status_id": listened, "set_aside": true});
    let (status, value, _) = post(state(60), body).await;
    assert_eq!(status, StatusCode::OK, "{value}");

    let page = app.get(&artist, &admin).await;
    assert_eq!(page["artist"]["set_aside"], true, "{page}");
    assert_eq!(page["prefs"]["follow"], false);
    assert_eq!(page["overrides"], json!({}));
    let first = page["releases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["title"] == "First")
        .unwrap();
    assert_eq!(first["set_aside"], true);
    assert_eq!(stale().await, 0, "set aside, so left alone");

    // Hidden from the collection and the artist list, until asked for.
    assert_eq!(app.get("/api/artists", &admin).await, json!([]));
    for show in ["aside", "all"] {
        let list = app.get(&format!("/api/artists?show={show}"), &admin).await;
        assert_eq!(list[0]["name"], "Newcomers", "{show}");
        assert_eq!(list[0]["set_aside"], true);
        assert_eq!(list[0]["followed"], false);
    }
    assert_eq!(app.get("/api/albums?sort=artist", &admin).await["total"], 0);
    for show in ["aside", "all"] {
        let albums = app
            .get(&format!("/api/albums?sort=artist&show={show}"), &admin)
            .await;
        assert_eq!(albums["total"], 1, "{show}");
        assert_eq!(albums["albums"][0]["title"], "First");
        assert_eq!(albums["albums"][0]["set_aside"], true);
    }

    // Following anyway is the person's to say, and saying it is kept.
    let preferences = format!("{artist}/preferences");
    app.call("PUT", &preferences, &admin, Some(json!({"follow": true})))
        .await;
    let page = app.get(&artist, &admin).await;
    assert_eq!(page["prefs"]["follow"], true);
    assert_eq!(page["overrides"], json!({"follow": true}));
    assert_eq!(stale().await, 1);
    app.call("PUT", &preferences, &admin, Some(json!({}))).await;
    let page = app.get(&artist, &admin).await;
    assert_eq!(page["prefs"]["follow"], false);
    assert_eq!(page["overrides"], json!({}), "{page}");

    // Wishing for that album takes it off the set aside, and with it the reason not to follow.
    let (status, value, _) = post(state(60), json!({"wishlisted": true})).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let page = app.get(&artist, &admin).await;
    assert_eq!(page["artist"]["set_aside"], false);
    assert_eq!(page["prefs"]["follow"], true);
    let everything = app.get("/api/artists?show=all", &admin).await;
    assert_eq!(everything[0]["followed"], true);
    assert_eq!(stale().await, 1);

    // Marking it unlistened undoes a decision, and an owned album is never set aside.
    let body = json!({"status_id": listened, "set_aside": true});
    post(state(61), body).await;
    assert_eq!(app.get(&artist, &admin).await["artist"]["set_aside"], true);
    post(state(61), json!({"status_id": unlistened})).await;
    let page = app.get(&artist, &admin).await;
    let second = page["releases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["title"] == "Second")
        .unwrap();
    assert_eq!(second["set_aside"], false);
    let (status, _, _) = post(state(61), json!({"set_aside": true, "held": "cd"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_artist_is_shown_under_the_name_on_their_newest_album_unless_one_is_chosen() {
    let app = App::new().await;
    let admin = app.admin().await;
    let who = fake::id(880);
    let root = app.music().join("mine");
    for (album, name, year) in [
        ("Old", "Me First and the Gimme Gimmes", "2014"),
        ("Middle", "Me First and the Gimme Gimmes", "2017"),
        ("New", "Spike and the Gimme Gimmes", "2026"),
    ] {
        album_files(
            &root,
            album,
            name,
            &["One", "Two"],
            &[
                (ItemKey::MusicBrainzReleaseArtistId, &who),
                (ItemKey::RecordingDate, year),
            ],
        );
    }
    let library = app.library(&admin, "mine").await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM artists")
        .fetch_one(&app.state.db)
        .await
        .expect("one artist, not two");
    let path = format!("/api/artists/{id}");
    let page = app.get(&path, &admin).await;
    assert_eq!(page["artist"]["name"], "Spike and the Gimme Gimmes");
    assert_eq!(page["names"]["choice"], Value::Null);
    assert_eq!(page["names"]["latest"][1], "New");
    let options = page["names"]["options"].as_array().unwrap();
    assert_eq!(options.len(), 2);
    assert_eq!(options[0]["name"], "Spike and the Gimme Gimmes");
    assert_eq!(options[1]["albums"], 2);

    // MusicBrainz's own names are offered too, once they are known.
    sqlx::query("UPDATE artists SET mb_name = $1, aliases = $2")
        .bind("Me First and the Gimme Gimmes")
        .bind(json!(["Me First & the Gimme Gimmes"]))
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = app.get(&path, &admin).await;
    let options = page["names"]["options"].as_array().unwrap();
    assert_eq!(options.len(), 3);
    assert_eq!(options[1]["official"], true);
    assert_eq!(options[2]["alias"], true);

    let put = |name: Value| {
        let (app, admin, path) = (&app, admin.clone(), format!("{path}/name"));
        async move {
            app.call("PUT", &path, &admin, Some(json!({ "name": name })))
                .await
        }
    };
    let (status, _, _) = put(json!("Somebody Else")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = put(json!("Me First & the Gimme Gimmes")).await;
    assert_eq!(status, StatusCode::OK);
    let page = app.get(&path, &admin).await;
    assert_eq!(page["artist"]["name"], "Me First & the Gimme Gimmes");
    assert_eq!(page["names"]["choice"], "Me First & the Gimme Gimmes");

    // A choice survives the albums being read again.
    app.rescan(library, true).await;
    let page = app.get(&path, &admin).await;
    assert_eq!(page["artist"]["name"], "Me First & the Gimme Gimmes");

    // Without one, the newest album decides again, and tracks it when it goes.
    let (status, _, _) = put(Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        app.get(&path, &admin).await["artist"]["name"],
        "Spike and the Gimme Gimmes"
    );
    std::fs::remove_dir_all(root.join("New")).unwrap();
    app.rescan(library, false).await;
    assert_eq!(
        app.get(&path, &admin).await["artist"]["name"],
        "Me First and the Gimme Gimmes"
    );
}
