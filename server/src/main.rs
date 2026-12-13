use engramstack::{AppState, MIGRATOR, api, config::Config, identity, images, mb, notify, scan};
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    // The image worker is handled before any runtime, logging or configuration exists.
    if args.get(1).map(String::as_str) == Some("image-worker") {
        std::process::exit(images::worker_main(&args[2..]));
    }
    // Before any thread or file exists, so that nothing is left running or owned as root.
    identity::drop_root()?;
    serve()
}

#[tokio::main]
async fn serve() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let cfg = Config::from_env()?;
    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect_with(cfg.database.clone())
        .await?;
    MIGRATOR.run(&db).await?;
    tokio::fs::create_dir_all(cfg.cache_dir.join("images")).await?;

    let bind = cfg.bind.clone();
    let state = AppState::new(db, cfg)?;
    tokio::spawn(scan::worker(state.clone()));
    tokio::spawn(notify::worker(state.clone()));
    // Albums scanned before matching existed are picked up here.
    mb::enqueue_new(&state.db).await?;
    if state.mb.is_some() {
        let wake = state.mb_wake.clone();
        tokio::spawn(mb::worker(state.clone(), mb::MATCHING, wake));
        let wake = state.cover_wake.clone();
        tokio::spawn(mb::worker(state.clone(), mb::COVERS, wake));
    } else {
        tracing::warn!("MUSICBRAINZ_CONTACT is not set, so albums are not matched online");
    }

    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!("listening on {bind}");
    axum::serve(listener, api::router(state))
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("signal handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}
