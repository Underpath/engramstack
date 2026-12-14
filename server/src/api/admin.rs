//! Accounts, libraries, instance settings and scan control.

use std::path::{Component, Path as FsPath};

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::{
    AppState, auth,
    auth::{Admin, User},
    error::{ApiError, ApiResult},
    scan, subsonic,
};

type Empty = ApiResult<Json<serde_json::Value>>;

fn done() -> Empty {
    Ok(Json(serde_json::json!({})))
}

#[derive(Serialize, FromRow)]
pub struct Account {
    id: i64,
    username: String,
    is_admin: bool,
}

pub async fn users(_: Admin, State(state): State<AppState>) -> ApiResult<Json<Vec<Account>>> {
    Ok(Json(
        sqlx::query_as("SELECT id, username, is_admin FROM users ORDER BY lower(username)")
            .fetch_all(&state.db)
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct NewAccount {
    username: String,
    password: String,
    #[serde(default)]
    is_admin: bool,
}

pub async fn create_user(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<NewAccount>,
) -> Empty {
    let username = super::account::validate(&body.username, &body.password)?;
    let hash = auth::hash_password(body.password).await?;
    let inserted = sqlx::query(
        "INSERT INTO users (username, password_hash, is_admin) VALUES ($1, $2, $3) \
         ON CONFLICT DO NOTHING",
    )
    .bind(username)
    .bind(hash)
    .bind(body.is_admin)
    .execute(&state.db)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(ApiError::Conflict("That name is taken.".into()));
    }
    done()
}

pub async fn delete_user(
    Admin(me): Admin,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Empty {
    if id == me.id {
        return Err(ApiError::BadRequest(
            "You cannot delete your own account.".into(),
        ));
    }
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    done()
}

/// A path relative to the music root, made of plain folder names only.
fn relative(path: &str) -> ApiResult<String> {
    let mut parts = Vec::new();
    for c in FsPath::new(path.trim()).components() {
        match c {
            Component::Normal(p) => parts.push(p.to_string_lossy().into_owned()),
            Component::CurDir | Component::RootDir => {}
            _ => {
                return Err(ApiError::BadRequest(
                    "Choose a folder inside the music directory.".into(),
                ));
            }
        }
    }
    Ok(parts.join("/"))
}

#[derive(Deserialize)]
pub struct FolderQuery {
    #[serde(default)]
    path: String,
}

/// The subfolders of one folder, for choosing a library.
pub async fn folders(
    _: Admin,
    State(state): State<AppState>,
    Query(q): Query<FolderQuery>,
) -> ApiResult<Json<Vec<String>>> {
    let rel = relative(&q.path)?;
    let dir = scan::library_root(&state.cfg.music_root, &rel).map_err(ApiError::BadRequest)?;
    let names = tokio::task::spawn_blocking(move || {
        let mut names: Vec<String> = std::fs::read_dir(dir)?
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.') && n != "@eaDir" && n != "#recycle")
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        std::io::Result::Ok(names)
    })
    .await
    .map_err(anyhow::Error::from)?
    .map_err(anyhow::Error::from)?;
    Ok(Json(names))
}

#[derive(Serialize, FromRow)]
pub struct Settings {
    max_image_side: i32,
    max_image_bytes: i64,
    scan_interval_minutes: i32,
    max_vanished_percent: i32,
}

#[derive(Deserialize)]
pub struct SettingsInput {
    max_image_side: i32,
    max_image_bytes: i64,
    scan_interval_minutes: i32,
    max_vanished_percent: i32,
}

const SELECT_SETTINGS: &str = "SELECT max_image_side, max_image_bytes, scan_interval_minutes, \
                               max_vanished_percent FROM instance_settings";

pub async fn settings(_: Admin, State(state): State<AppState>) -> ApiResult<Json<Settings>> {
    Ok(Json(
        sqlx::query_as(SELECT_SETTINGS).fetch_one(&state.db).await?,
    ))
}

pub async fn save_settings(
    _: Admin,
    State(state): State<AppState>,
    Json(s): Json<SettingsInput>,
) -> Empty {
    let bad = |m: &str| Err(ApiError::BadRequest(m.into()));
    if !(100..=12_000).contains(&s.max_image_side) {
        return bad("The pixel limit must be between 100 and 12000.");
    }
    if !(102_400..=104_857_600).contains(&s.max_image_bytes) {
        return bad("The size limit must be between 0.1 and 100 MB.");
    }
    if s.scan_interval_minutes != 0 && !(5..=43_200).contains(&s.scan_interval_minutes) {
        return bad("Scan every 5 minutes to 30 days, or 0 to turn scheduled scans off.");
    }
    if !(1..=100).contains(&s.max_vanished_percent) {
        return bad("The removal limit must be between 1 and 100 percent.");
    }
    let old: Settings = sqlx::query_as(SELECT_SETTINGS).fetch_one(&state.db).await?;
    sqlx::query(
        "UPDATE instance_settings SET max_image_side = $1, max_image_bytes = $2, \
         scan_interval_minutes = $3, max_vanished_percent = $4",
    )
    .bind(s.max_image_side)
    .bind(s.max_image_bytes)
    .bind(s.scan_interval_minutes)
    .bind(s.max_vanished_percent)
    .execute(&state.db)
    .await?;
    // Images rejected under the old limits are looked at again on the next scan.
    if s.max_image_side > old.max_image_side || s.max_image_bytes > old.max_image_bytes {
        sqlx::query("UPDATE files SET size = -1 WHERE cover_error IS NOT NULL")
            .execute(&state.db)
            .await?;
        sqlx::query("DELETE FROM cover_files WHERE error IS NOT NULL")
            .execute(&state.db)
            .await?;
        sqlx::query("UPDATE album_matches SET cover_checked_at = NULL WHERE cover_id IS NULL")
            .execute(&state.db)
            .await?;
    }
    state.scan_wake.notify_one();
    done()
}

#[derive(Serialize, FromRow)]
pub struct Scan {
    status: String,
    files_seen: i32,
    files_checked: i32,
    files_read: i32,
    files_removed: i32,
    message: Option<String>,
    finished_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct Library {
    id: i64,
    name: String,
    kind: String,
    /// Only admins see where a library lives and who else is in it.
    path: Option<String>,
    /// The server account, shown to its owner only.
    url: Option<String>,
    username: Option<String>,
    members: Vec<i64>,
    albums: i64,
    issues: i64,
    scan: Option<Scan>,
}

const ISSUE_ROWS: &str = "SELECT rel_path AS path, error AS reason FROM files \
        WHERE library_id = $1 AND error IS NOT NULL \
    UNION ALL SELECT rel_path, 'Embedded cover: ' || cover_error FROM files \
        WHERE library_id = $1 AND cover_error IS NOT NULL \
    UNION ALL SELECT rel_path, error FROM cover_files WHERE library_id = $1 AND error IS NOT NULL \
    UNION ALL SELECT '', unnest(skipped) FROM (SELECT skipped FROM scan_runs \
        WHERE library_id = $1 AND status <> 'queued' ORDER BY id DESC LIMIT 1) last";

#[derive(FromRow)]
struct LibraryRow {
    id: i64,
    name: String,
    kind: String,
    path: Option<String>,
    url: Option<String>,
    username: Option<String>,
    albums: i64,
}

pub async fn libraries(user: User, State(state): State<AppState>) -> ApiResult<Json<Vec<Library>>> {
    // Server accounts are personal: not even an admin sees another person's.
    let rows: Vec<LibraryRow> = sqlx::query_as(
        "SELECT l.id, l.name, l.kind, l.path, l.url, l.username, \
           (SELECT count(*) FROM albums a WHERE a.library_id = l.id AND a.missing_since IS NULL) \
             AS albums \
         FROM libraries l \
         WHERE ($2 AND l.kind = 'folder') OR EXISTS (SELECT 1 FROM library_members m \
                             WHERE m.library_id = l.id AND m.user_id = $1) \
         ORDER BY lower(l.name), l.id",
    )
    .bind(user.id)
    .bind(user.is_admin)
    .fetch_all(&state.db)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for LibraryRow {
        id,
        name,
        kind,
        path,
        url,
        username,
        albums,
    } in rows
    {
        let members: Vec<i64> =
            sqlx::query_scalar("SELECT user_id FROM library_members WHERE library_id = $1")
                .bind(id)
                .fetch_all(&state.db)
                .await?;
        let scan: Option<Scan> = sqlx::query_as(
            "SELECT status, files_seen, files_checked, files_read, files_removed, message, finished_at \
             FROM scan_runs WHERE library_id = $1 ORDER BY id DESC LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
        // File names are personal: an admin who is not a member does not see them.
        let is_member = members.contains(&user.id);
        let issues: i64 = if is_member {
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT count(*) FROM ({ISSUE_ROWS}) issues"
            )))
            .bind(id)
            .fetch_one(&state.db)
            .await?
        } else {
            0
        };
        out.push(Library {
            id,
            name,
            path: path.filter(|_| user.is_admin),
            url,
            username,
            kind,
            members: if user.is_admin {
                members
            } else {
                vec![user.id]
            },
            albums,
            issues,
            scan,
        });
    }
    Ok(Json(out))
}

async fn require_member(state: &AppState, user: &User, library_id: i64) -> ApiResult<()> {
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM library_members WHERE library_id = $1 AND user_id = $2)",
    )
    .bind(library_id)
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;
    if ok { Ok(()) } else { Err(ApiError::NotFound) }
}

#[derive(Serialize, FromRow)]
pub struct Issue {
    path: String,
    reason: String,
}

pub async fn issues(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<Issue>>> {
    require_member(&state, &user, id).await?;
    Ok(Json(
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT path, reason FROM ({ISSUE_ROWS}) issues ORDER BY path LIMIT 500"
        )))
        .bind(id)
        .fetch_all(&state.db)
        .await?,
    ))
}

#[derive(Deserialize)]
pub struct LibraryInput {
    name: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    members: Vec<i64>,
}

fn library_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::BadRequest(
            "Give the library a name of up to 80 characters.".into(),
        ));
    }
    Ok(name.to_string())
}

async fn set_members(
    tx: &mut sqlx::PgConnection,
    library_id: i64,
    members: &[i64],
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM library_members WHERE library_id = $1")
        .bind(library_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO library_members (library_id, user_id) \
         SELECT $1, id FROM users WHERE id = ANY($2)",
    )
    .bind(library_id)
    .bind(members)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

pub async fn create_library(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<LibraryInput>,
) -> Empty {
    let name = library_name(&body.name)?;
    let path = relative(&body.path)?;
    scan::library_root(&state.cfg.music_root, &path).map_err(ApiError::BadRequest)?;
    let mut tx = state.db.begin().await?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO libraries (name, path) VALUES ($1, $2) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(name)
    .bind(path)
    .fetch_optional(&mut *tx)
    .await?;
    let id = id.ok_or_else(|| ApiError::Conflict("That folder is already a library.".into()))?;
    set_members(&mut tx, id, &body.members).await?;
    tx.commit().await?;
    scan::enqueue(&state, id, false).await?;
    Ok(Json(serde_json::json!({ "id": id })))
}

/// Changes the name and members. The folder of a library is fixed.
pub async fn update_library(
    _: Admin,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<LibraryInput>,
) -> Empty {
    let name = library_name(&body.name)?;
    let mut tx = state.db.begin().await?;
    let found = sqlx::query("UPDATE libraries SET name = $2 WHERE id = $1 AND kind = 'folder'")
        .bind(id)
        .bind(name)
        .execute(&mut *tx)
        .await?;
    if found.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    set_members(&mut tx, id, &body.members).await?;
    tx.commit().await?;
    crate::discovery::track_artists(&state.db).await?;
    done()
}

/// The library's kind, if this person may manage it: admins look after folders, and only the
/// person who connected a server account can touch it.
async fn require_manager(state: &AppState, user: &User, id: i64) -> ApiResult<String> {
    let found: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT kind, owner_id FROM libraries WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    match found {
        Some((kind, owner)) if kind == "subsonic" && owner == Some(user.id) => Ok(kind),
        Some((kind, _)) if kind == "folder" && user.is_admin => Ok(kind),
        Some((kind, _)) if kind == "folder" => Err(ApiError::Forbidden),
        _ => Err(ApiError::NotFound),
    }
}

/// Forgets a library. Nothing on disk or on the server is touched.
pub async fn delete_library(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Empty {
    require_manager(&state, &user, id).await?;
    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM libraries WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(crate::discovery::FORGET_ARTISTS)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    done()
}

#[derive(Deserialize)]
pub struct ServerInput {
    name: String,
    url: String,
    username: String,
    /// Left empty when editing, to keep the saved one.
    #[serde(default)]
    password: String,
}

/// Signs in to the server with what was entered, before anything is saved.
async fn check_server(url: &str, username: &str, password: &str) -> ApiResult<()> {
    subsonic::Server::new(url, username, password)?
        .ping()
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))
}

fn server_fields(body: &ServerInput) -> ApiResult<(String, String, String)> {
    let name = library_name(&body.name)?;
    let url = subsonic::server_url(&body.url).map_err(ApiError::BadRequest)?;
    let username = body.username.trim();
    if username.is_empty() || username.len() > 200 || body.password.len() > 500 {
        return Err(ApiError::BadRequest("Enter the server user name.".into()));
    }
    Ok((name, url, username.to_string()))
}

pub async fn connect_server(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<ServerInput>,
) -> Empty {
    let (name, url, username) = server_fields(&body)?;
    check_server(&url, &username, &body.password).await?;
    let mut tx = state.db.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO libraries (name, kind, owner_id, url, username, password) \
         VALUES ($1, 'subsonic', $2, $3, $4, $5) RETURNING id",
    )
    .bind(name)
    .bind(user.id)
    .bind(url)
    .bind(username)
    .bind(state.secret.seal(&body.password)?)
    .fetch_one(&mut *tx)
    .await?;
    set_members(&mut tx, id, &[user.id]).await?;
    tx.commit().await?;
    scan::enqueue(&state, id, false).await?;
    Ok(Json(serde_json::json!({ "id": id })))
}

pub async fn update_server(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ServerInput>,
) -> Empty {
    if require_manager(&state, &user, id).await? != "subsonic" {
        return Err(ApiError::NotFound);
    }
    let (name, url, username) = server_fields(&body)?;
    let (old_url, sealed): (String, Vec<u8>) =
        sqlx::query_as("SELECT url, password FROM libraries WHERE id = $1")
            .bind(id)
            .fetch_one(&state.db)
            .await?;
    let password = if body.password.is_empty() {
        // The saved password only ever goes to the server it was entered for.
        if url != old_url {
            return Err(ApiError::BadRequest(
                "Enter the password again for a new address.".into(),
            ));
        }
        state.secret.open(&sealed).unwrap_or_default()
    } else {
        body.password
    };
    check_server(&url, &username, &password).await?;
    sqlx::query(
        "UPDATE libraries SET name = $2, url = $3, username = $4, password = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(url)
    .bind(username)
    .bind(state.secret.seal(&password)?)
    .execute(&state.db)
    .await?;
    scan::enqueue(&state, id, false).await?;
    done()
}

#[derive(Deserialize)]
pub struct ScanRequest {
    /// Accept removals that the safety checks would otherwise stop.
    #[serde(default)]
    force: bool,
}

pub async fn scan_library(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ScanRequest>,
) -> Empty {
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM libraries WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    let kind = kind.ok_or(ApiError::NotFound)?;
    // Members can scan; an admin can also scan any folder.
    if !(user.is_admin && kind == "folder") {
        require_member(&state, &user, id).await?;
    }
    scan::enqueue(&state, id, body.force).await?;
    done()
}
