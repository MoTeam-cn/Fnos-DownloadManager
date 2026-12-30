//! Real-subprocess test: a saved settings.listen_port wins over MODL_LISTEN on restart, and the
//! actual bound port is written to <data_dir>/listen_port for the cmd/main readiness probe.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use sqlx::sqlite::SqliteConnectOptions;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral probe");
    let port = listener.local_addr().expect("probe addr").port();
    drop(listener);
    port
}

struct ServerProcess {
    child: Child,
    log_path: PathBuf,
}

impl ServerProcess {
    fn spawn(data_dir: &Path, listen: &str, log_path: &Path) -> Self {
        let log = std::fs::File::create(log_path).expect("create server log");
        let err_log = log.try_clone().expect("clone log handle");
        let child = Command::new(env!("CARGO_BIN_EXE_modl-server"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env_remove("TRIM_DATA_ACCESSIBLE_PATHS")
            .env_remove("MODL_ARIA2_BIN")
            .env_remove("MODL_WEB_DIR")
            .env_remove("MODL_FRAME_ANCESTORS")
            .env_remove("MODL_DB_PATH")
            .env_remove("MODL_JWT_KEY_PATH")
            .env_remove("MODL_ALLOWED_ORIGINS")
            .env("MODL_DATA_DIR", data_dir)
            .env("MODL_LISTEN", listen)
            .env("RUST_LOG", "modl_server=debug")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(err_log))
            .spawn()
            .expect("spawn modl-server binary");
        Self {
            child,
            log_path: log_path.to_path_buf(),
        }
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn log_tail(&self) -> String {
        let text = std::fs::read_to_string(&self.log_path).unwrap_or_default();
        let start = text.len().saturating_sub(4_000);
        text[start..].to_string()
    }
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_for_marker(
    path: &Path,
    expected: Option<u16>,
    timeout: Duration,
    process: &ServerProcess,
) -> u16 {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Ok(port) = text.trim().parse::<u16>() {
                if expected.map(|wanted| wanted == port).unwrap_or(true) {
                    return port;
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timed out waiting for {:?} (expected {:?}); server log:\n{}",
                path,
                expected,
                process.log_tail()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn http_get(port: u16, path: &str) -> std::io::Result<String> {
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("loopback addr");
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )?;
    let mut text = String::new();
    stream.read_to_string(&mut text)?;
    Ok(text)
}

fn wait_for_http(port: u16, path: &str, timeout: Duration, process: &ServerProcess) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(response) = http_get(port, path) {
            if response.starts_with("HTTP/1.1 200") {
                return response;
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timed out waiting for HTTP {path} on port {port}; server log:\n{}",
                process.log_tail()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[tokio::test]
async fn saved_listen_port_wins_over_modl_listen_and_marker_holds_actual_port() {
    let temp = tempfile::tempdir().expect("tempdir");
    let data_dir = temp.path().join("data"); // created by AppState::initialize
    let marker = data_dir.join("listen_port");
    let log1 = temp.path().join("server-1.log");
    let log2 = temp.path().join("server-2.log");

    // 1) First run: no settings row -> MODL_LISTEN seeds the initial default (ephemeral port 0).
    let mut first = ServerProcess::spawn(&data_dir, "127.0.0.1:0", &log1);
    let first_port = wait_for_marker(&marker, None, Duration::from_secs(15), &first);
    assert!(first_port > 0, "ephemeral first-run port must be real");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!("{first_port}\n"),
        "marker must hold the actual bound port, one line"
    );
    let setup = wait_for_http(first_port, "/api/setup", Duration::from_secs(10), &first);
    assert!(
        setup.contains("\"needsSetup\":true"),
        "unexpected /api/setup response: {setup}"
    );
    first.stop();

    // 2) Persist a different settings.listen_port in app_settings (the UI would PATCH it; the
    // unit/integration suite covers PATCH; here we write the same row the PATCH would save).
    let new_port = loop {
        let candidate = free_port();
        if candidate != first_port {
            break candidate;
        }
    };
    let db_path = data_dir.join("modl.db");
    let pool = sqlx::SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(false),
    )
    .await
    .expect("open app DB");
    let mut saved = modl_server::settings::load_settings(&pool, &[], 16800).await;
    saved.listen_port = new_port;
    modl_server::settings::save_settings(&pool, &saved)
        .await
        .expect("save settings.listen_port");
    pool.close().await;

    // 3) Restart while MODL_LISTEN is still set (to port 0): the SAVED port must win.
    let mut second = ServerProcess::spawn(&data_dir, "127.0.0.1:0", &log2);
    let second_port = wait_for_marker(&marker, Some(new_port), Duration::from_secs(15), &second);
    assert_eq!(second_port, new_port);
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!("{new_port}\n"),
        "marker must be overwritten with the new actual bound port"
    );
    let setup = wait_for_http(new_port, "/api/setup", Duration::from_secs(10), &second);
    assert!(
        setup.contains("\"needsSetup\":"),
        "server not serving on the saved port: {setup}"
    );
    // The previous ephemeral listener is gone after its process stopped.
    let old_addr: SocketAddr = format!("127.0.0.1:{first_port}").parse().expect("old addr");
    assert!(
        TcpStream::connect_timeout(&old_addr, Duration::from_millis(400)).is_err(),
        "old port {first_port} should not accept connections after restart"
    );
    second.stop();
}
