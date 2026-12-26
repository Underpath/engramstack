mod account;
mod admin;
mod artists;
mod browse;
mod covers;
mod discovery;
mod matching;
mod notifications;
mod search;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderName, HeaderValue, Method, header},
    middleware::{self, Next},
    response::Response,
    routing::{delete, get, patch, post, put},
};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
    trace::TraceLayer,
};

use crate::{
    AppState,
    error::{ApiError, ApiResult},
};

pub(crate) use discovery::announceable;

/// Browsers cannot add this header cross-origin without a preflight we never approve.
pub const CSRF_HEADER: &str = "x-engramstack";

const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; \
                   object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

async fn require_csrf_header(req: Request, next: Next) -> Result<Response, ApiError> {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD);
    if !safe && !req.headers().contains_key(CSRF_HEADER) {
        return Err(ApiError::BadRequest("Missing request header.".into()));
    }
    Ok(next.run(req).await)
}

async fn health(State(state): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    sqlx::query("SELECT 1").execute(&state.db).await?;
    Ok(Json(serde_json::json!({ "status": "ok" })))
}

/// Built assets carry a hash in their name and never change. The page that names them must be
/// checked every time, or an upgrade leaves browsers on the old app.
async fn web_caching(req: Request, next: Next) -> Response {
    let asset = req.uri().path().starts_with("/assets/");
    let mut res = next.run(req).await;
    let value = if asset && res.status().is_success() {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    res.headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static(value));
    res
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/session", get(account::session))
        .route("/setup", post(account::setup))
        .route("/login", post(account::login))
        .route("/logout", post(account::logout))
        .route("/account/password", post(account::change_password))
        .route("/users", get(admin::users).post(admin::create_user))
        .route("/users/{id}", delete(admin::delete_user))
        .route("/folders", get(admin::folders))
        .route("/settings", get(admin::settings).put(admin::save_settings))
        .route(
            "/libraries",
            get(admin::libraries).post(admin::create_library),
        )
        .route(
            "/libraries/{id}",
            patch(admin::update_library).delete(admin::delete_library),
        )
        .route("/subsonic", post(admin::connect_server))
        .route("/subsonic/{id}", patch(admin::update_server))
        .route("/libraries/{id}/scan", post(admin::scan_library))
        .route("/libraries/{id}/issues", get(admin::issues))
        .route("/albums", get(browse::albums))
        .route("/wall", get(browse::wall))
        .route("/search", get(search::search))
        .route("/albums/{id}", get(browse::album))
        .route("/albums/{id}/files/{file}/extra", post(matching::move_file))
        .route("/matching", get(matching::status))
        .route("/matching/attention", get(matching::attention))
        .route(
            "/albums/{id}/match",
            get(matching::show).post(matching::decide),
        )
        .route("/albums/{id}/match/search", get(matching::search))
        .route("/artists", get(browse::artists).post(artists::add))
        .route("/artists/search", get(artists::search))
        .route(
            "/artists/{id}",
            get(discovery::artist).delete(artists::remove),
        )
        .route("/artists/{id}/refresh", post(discovery::refresh_artist))
        .route(
            "/artists/{id}/preferences",
            put(discovery::save_artist_preferences),
        )
        .route("/artists/{id}/name", put(discovery::save_artist_name))
        .route("/releases/new", get(discovery::new_releases))
        .route("/releases/wishlist", get(discovery::wishlist))
        .route("/releases/upgrades", get(discovery::upgradable))
        .route("/releases/{id}", get(discovery::release_group))
        .route("/releases/{id}/state", post(discovery::set_state))
        .route(
            "/statuses",
            get(discovery::statuses).post(discovery::add_status),
        )
        .route("/statuses/{id}", delete(discovery::remove_status))
        .route(
            "/preferences",
            get(discovery::preferences).put(discovery::save_preferences),
        )
        .route(
            "/albums/{id}/covers",
            get(covers::show).post(covers::find).put(covers::choose),
        )
        .route("/covers/order", get(covers::order).put(covers::save_order))
        .route("/notifications", get(notifications::overview))
        .route(
            "/notifications/feed",
            post(notifications::create_feed).delete(notifications::remove_feed),
        )
        .route("/notifications/channels", post(notifications::add_channel))
        .route(
            "/notifications/channels/{id}",
            delete(notifications::remove_channel),
        )
        .route(
            "/notifications/channels/{id}/test",
            post(notifications::test_channel),
        )
        .route("/feed/{token}", get(notifications::feed))
        .route("/images/{id}/{size}", get(browse::image))
        .fallback(async || ApiError::NotFound)
        .layer(middleware::from_fn(require_csrf_header))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ));

    let dir = state.cfg.static_dir.clone();
    // Unknown paths get the app shell, which does its own routing.
    let web = ServeDir::new(&dir).fallback(ServeFile::new(dir.join("index.html")));

    Router::new()
        .nest("/api", api)
        .fallback_service(
            Router::new()
                .fallback_service(web)
                .layer(middleware::from_fn(web_caching)),
        )
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("referrer-policy"),
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
