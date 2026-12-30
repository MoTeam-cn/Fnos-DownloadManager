//! MoDL server entry point: `modl-server`.

use std::net::SocketAddr;

use modl_server::{build_router, config, settings, AppConfig, AppState};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("modl-server: fatal: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("modl_server=info,tower_http=warn,warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    let config = AppConfig::from_env()?;
    let state = AppState::initialize(config.clone()).await?;

    // Log only non-secret readiness facts; never the signing key, password hashes or tokens.
    let admin_configured: Option<i64> = sqlx::query_scalar("SELECT 1 FROM admins WHERE id = 1")
        .fetch_optional(&state.db)
        .await?;
    if admin_configured.is_none() {
        tracing::info!("admin password is not configured yet; POST /api/setup to initialize");
    }
    let engine = state.engine.engine_info();
    tracing::info!(
        engine_status = %engine.status,
        engine_version = engine.version.as_deref().unwrap_or("-"),
        "aria2 engine state"
    );

    // The saved settings.listen_port always wins on startup, even when MODL_LISTEN is set (the
    // FPK cmd/main sets it). MODL_LISTEN only seeds the initial default when no settings row exists
    // (passed to load_settings below); PATCH /api/settings sets restart_required and the next start
    // binds the saved port.
    let saved = settings::load_settings(
        &state.db,
        &state.config.authorized_dirs,
        config.listen.port(),
    )
    .await;
    let mut bind_addr = config.listen;
    bind_addr.set_port(saved.listen_port);

    let app = build_router(state.clone());
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    let local_addr = listener.local_addr()?;
    state.set_listen_port(local_addr.port());
    // Actual bound port for the cmd/main readiness probe (not a configuration source; a failure
    // to write it only warns and never stops the server).
    match config::write_listen_port_marker(&config.data_dir, local_addr.port()) {
        Ok(path) => tracing::debug!(marker = %path.display(), "wrote listen_port marker"),
        Err(error) => tracing::warn!(
            %error,
            path = %config::listen_port_marker_path(&config.data_dir).display(),
            "failed to write listen_port marker (continuing anyway)"
        ),
    }
    tracing::info!(
        address = %local_addr,
        db = %config.db_path.display(),
        authorized_dirs = state.config.authorized_dirs.len(),
        "modl-server listening (no cookies; Bearer access JWT + rotating refresh token)"
    );

    let serve_result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await;
    // Graceful sidecar shutdown: aria2.saveSession + aria2.shutdown, then wait for exit.
    state.engine.shutdown().await;
    serve_result?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "failed to install Ctrl+C handler");
        }
    };

    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let terminate = async {
            match signal(SignalKind::terminate()) {
                Ok(mut stream) => {
                    stream.recv().await;
                }
                Err(error) => {
                    tracing::error!(%error, "failed to install SIGTERM handler");
                }
            }
        };
        tokio::select! {
            _ = ctrl_c => {},
            _ = terminate => {},
        }
    }
    #[cfg(not(unix))]
    {
        ctrl_c.await;
    }
    tracing::info!("shutdown signal received");
}
