//! MoDL server entry point: `modl-server`.

use std::io::{self, IsTerminal, Write};
use std::net::SocketAddr;

use modl_server::{build_router, config, settings, AppConfig, AppState};
use tracing_subscriber::prelude::*;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    if std::env::args().nth(1).as_deref() == Some("reset-web-auth") {
        if let Err(error) = reset_web_auth().await {
            eprintln!("modl-server reset-web-auth: {error}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(error) = run().await {
        eprintln!("modl-server: fatal: {error}");
        std::process::exit(1);
    }
}

/// Restore the local admin password. Password input is hidden by the fnOS wrapper script.
/// This path never starts HTTP or the aria2 engine, and it must be run only while stopped.
async fn reset_web_auth() -> Result<(), Box<dyn std::error::Error>> {
    use modl_server::auth::password::PasswordService;
    use modl_server::auth::reset::{reset_admin_password, ResetError};
    use modl_server::clock::{Clock, SystemClock};

    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("请在 NAS 本机交互终端运行 reset-web-auth，不支持管道或重定向。".into());
    }
    let config = AppConfig::from_env()?;
    // Defense in depth: the shell wrapper also checks the PID file. Do not write while serving.
    if let Ok(pid_text) = std::fs::read_to_string(config.data_dir.join("modl.pid")) {
        let pid = pid_text.trim();
        if !pid.is_empty() && pid.chars().all(|c| c.is_ascii_digit()) {
            #[cfg(target_os = "linux")]
            if std::path::Path::new("/proc").join(pid).exists() {
                return Err(
                    format!("MoDL 仍在运行（PID {pid}），请先停止应用后再重置密码。").into(),
                );
            }
            let _ = pid;
        }
    }

    let db = modl_server::db::connect_and_migrate(&config.db_path).await?;
    let configured: Option<i64> = sqlx::query_scalar("SELECT 1 FROM admins WHERE id = 1")
        .fetch_optional(&db)
        .await?;
    if configured.is_none() {
        db.close().await;
        return Err("管理员密码尚未初始化，请先启动应用并完成初始化。".into());
    }

    let first = read_reset_password("请输入新的管理密码（至少 8 位）: ")?;
    let second = read_reset_password("请再次输入新的管理密码: ")?;
    if first != second {
        db.close().await;
        return Err("两次输入的密码不一致，未做任何修改。".into());
    }
    let passwords = PasswordService::new(config.argon2);
    match reset_admin_password(&db, &passwords, &first, SystemClock.now_unix()).await {
        Ok(()) => {
            db.close().await;
            println!("Web 管理密码已重置。旧登录会话已全部失效；下载任务、设置、RPC Token 与下载文件均保留。");
            println!("请重新启动 MoDL，并使用新密码登录。");
            Ok(())
        }
        Err(ResetError::InvalidPassword(message)) => {
            db.close().await;
            Err(format!("新密码不符合要求：{message}").into())
        }
        Err(error) => {
            db.close().await;
            Err(Box::new(error))
        }
    }
}

fn read_reset_password(prompt: &str) -> io::Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("modl_server=info,tower_http=warn,warn"));
    // Same stdout formatter as before, plus an in-memory capture layer for /api/diagnostics.
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(false))
        .with(modl_server::debug_logs::DebugLogLayer::new())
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
    let authorized_dirs = state.authorized_dirs();
    let saved = settings::load_settings(&state.db, &authorized_dirs, config.listen.port()).await;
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
        authorized_dirs = state.authorized_dirs().len(),
        "modl-server listening (no cookies; Bearer access JWT + rotating refresh token)"
    );

    // On SIGTERM: close every SSE stream immediately (open SSE responses otherwise block
    // axum graceful shutdown until fnOS SIGKILLs the server) and stop the aria2 sidecar in a
    // separate task, so saveSession + shutdown still run even if HTTP draining is slow.
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    let signal_tx = shutdown_tx.clone();
    let signal_state = state.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        signal_state.hub.begin_shutdown();
        let _ = signal_tx.send(true);
    });
    let engine_state = state.clone();
    let mut engine_rx = shutdown_rx.clone();
    let engine_shutdown = tokio::spawn(async move {
        let _ = engine_rx.changed().await;
        engine_state.engine.shutdown().await;
        tracing::info!("engine shutdown complete");
    });
    let serve_result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = shutdown_rx.changed().await;
    })
    .await;
    // If the HTTP server ended without a signal (e.g. accept error), still stop the sidecar.
    let _ = shutdown_tx.send(true);
    state.hub.begin_shutdown();
    if tokio::time::timeout(std::time::Duration::from_secs(16), engine_shutdown)
        .await
        .is_err()
    {
        tracing::warn!("engine shutdown did not finish within 16s; exiting");
    }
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
