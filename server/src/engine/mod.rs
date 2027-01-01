//! aria2 sidecar lifecycle + engine info shared by `/api/system`, snapshots and SSE.
//!
//! `MODL_ARIA2_BIN` points at aria2c. When unset/missing the engine is simply `not_configured`
//! (no crash, no spawn). When set, a supervisor task writes a 0600 runtime conf file with a
//! random loopback port + random `rpc-secret`, spawns `aria2c --conf-path <conf>` (so the secret
//! and port never appear in argv or logs), waits for `aria2.getVersion`, and watches the child:
//! crashes are restarted with exponential backoff while EngineInfo reports status/restarting/
//! restartCount/lastError. On shutdown it calls `aria2.saveSession` + `aria2.shutdown`.

pub mod rpc;

use std::fs::OpenOptions;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::process::{Child, Command};
use tokio::sync::Notify;

use crate::auth::jwt::random_token;
use crate::settings::{self, AppSettings};

pub use rpc::{Endpoint, EngineError};

const READY_TIMEOUT: Duration = Duration::from_secs(20);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const RESTART_BASE_MS: u64 = 500;
const RESTART_MAX_MS: u64 = 30_000;
#[cfg(windows)]
const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Matches web/src/types/api.ts EngineInfo (extra UI fields are camelCase).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EngineInfo {
    pub name: String,
    pub version: Option<String>,
    pub available: bool,
    /// running | starting | restarting | error | stopped | not_configured
    pub status: String,
    pub restarting: bool,
    #[serde(rename = "restartCount")]
    pub restart_count: u32,
    #[serde(rename = "lastError")]
    pub last_error: Option<String>,
}

impl EngineInfo {
    pub fn not_configured(last_error: Option<String>) -> Self {
        Self {
            name: "aria2".to_string(),
            version: None,
            available: false,
            status: "not_configured".to_string(),
            restarting: false,
            restart_count: 0,
            last_error,
        }
    }
}

#[derive(Debug, Clone)]
struct EngineState {
    version: Option<String>,
    available: bool,
    status: String,
    restarting: bool,
    restart_count: u32,
    last_error: Option<String>,
}

impl EngineState {
    fn info(&self) -> EngineInfo {
        EngineInfo {
            name: "aria2".to_string(),
            version: self.version.clone(),
            available: self.available,
            status: self.status.clone(),
            restarting: self.restarting,
            restart_count: self.restart_count,
            last_error: self.last_error.clone(),
        }
    }
}

pub struct Aria2Manager {
    inner: Arc<Aria2Inner>,
}

struct Aria2Inner {
    bin: Option<PathBuf>,
    conf_path: PathBuf,
    session_path: PathBuf,
    http: reqwest::Client,
    db: SqlitePool,
    authorized_dirs: Arc<RwLock<Vec<PathBuf>>>,
    default_listen_port: u16,
    state: RwLock<EngineState>,
    endpoint: RwLock<Option<Endpoint>>,
    shutdown: Notify,
    stop_requested: AtomicBool,
    supervisor: Mutex<Option<tokio::task::JoinHandle<()>>>,
    started: AtomicBool,
}

impl Aria2Manager {
    pub fn new(
        config: &crate::config::AppConfig,
        db: SqlitePool,
        authorized_dirs: Arc<RwLock<Vec<PathBuf>>>,
    ) -> Arc<Self> {
        // A configured-but-missing binary is not a crash: report not_configured with a hint.
        let (bin, bin_error) = match &config.aria2_bin {
            Some(path) if path.is_file() => (Some(path.clone()), None),
            Some(path) => (
                None,
                Some(format!("aria2 可执行文件不存在：{}", path.display())),
            ),
            None => (None, None),
        };
        let initial_state = if bin.is_some() {
            EngineState {
                version: None,
                available: false,
                status: "starting".to_string(),
                restarting: false,
                restart_count: 0,
                last_error: None,
            }
        } else {
            let info = EngineInfo::not_configured(bin_error);
            EngineState {
                version: info.version,
                available: info.available,
                status: info.status,
                restarting: info.restarting,
                restart_count: info.restart_count,
                last_error: info.last_error,
            }
        };
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let data_dir = config.data_dir.clone();
        let conf_path = data_dir.join("aria2.conf");
        let session_path = data_dir.join("aria2.session");
        Arc::new(Self {
            inner: Arc::new(Aria2Inner {
                bin,
                conf_path,
                session_path,
                http,
                db,
                authorized_dirs,
                default_listen_port: config.listen.port(),
                state: RwLock::new(initial_state),
                endpoint: RwLock::new(None),
                shutdown: Notify::new(),
                stop_requested: AtomicBool::new(false),
                supervisor: Mutex::new(None),
                started: AtomicBool::new(false),
            }),
        })
    }

    pub fn engine_info(&self) -> EngineInfo {
        self.inner
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .info()
    }

    pub fn is_configured(&self) -> bool {
        self.inner.bin.is_some()
    }

    /// True while an aria2 RPC endpoint is attached (running or attached external test engine).
    pub fn has_endpoint(&self) -> bool {
        self.inner
            .endpoint
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    /// Start the supervisor task. No-op when not configured or already started.
    pub fn start(self: &Arc<Self>) {
        if self.inner.bin.is_none() {
            return;
        }
        if self.inner.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let manager = self.clone();
        let handle = tokio::spawn(async move {
            manager.supervise().await;
        });
        *self
            .inner
            .supervisor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
    }

    /// Stop the sidecar: request shutdown, then wait for saveSession + shutdown + exit.
    pub async fn shutdown(&self) {
        self.inner.stop_requested.store(true, Ordering::SeqCst);
        self.inner.shutdown.notify_one();
        let handle = self
            .inner
            .supervisor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = handle {
            if tokio::time::timeout(Duration::from_secs(18), handle)
                .await
                .is_err()
            {
                tracing::warn!("aria2 supervisor did not stop in time; aborting it");
            }
        }
    }

    fn endpoint(&self) -> Option<Endpoint> {
        self.inner
            .endpoint
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn update_state(&self, update: impl FnOnce(&mut EngineState)) {
        let mut state = self
            .inner
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        update(&mut state);
    }

    /// Internal RPC call. The internal secret is added inside `call_raw`; never logged.
    pub async fn call(&self, method: &str, params: Vec<Value>) -> Result<Value, EngineError> {
        let Some(endpoint) = self.endpoint() else {
            return Err(EngineError::NotRunning);
        };
        rpc::call_raw(&self.inner.http, &endpoint, method, params, CALL_TIMEOUT).await
    }

    /// Attach an already-running aria2-compatible JSON-RPC endpoint. Used by integration tests
    /// (fake engine) and advanced embedding; the normal product path is the sidecar supervisor.
    #[doc(hidden)]
    pub fn attach_external_rpc(&self, url: String, secret: String, version: Option<String>) {
        *self
            .inner
            .endpoint
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Endpoint { url, secret });
        self.update_state(|state| {
            state.available = true;
            state.status = "running".to_string();
            state.restarting = false;
            state.version = version.or_else(|| Some("test".to_string()));
            state.last_error = None;
        });
    }

    /// Detach an external endpoint (test cleanup).
    #[doc(hidden)]
    pub fn detach_external_rpc(&self) {
        *self
            .inner
            .endpoint
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.update_state(|state| {
            state.available = false;
            state.status = "stopped".to_string();
            state.restarting = false;
            state.version = None;
        });
    }

    fn mark_failure(&self, message: String) {
        tracing::warn!(error = %message, "aria2 engine failure; scheduling restart");
        self.update_state(|state| {
            state.available = false;
            state.status = "restarting".to_string();
            state.restarting = true;
            state.version = None;
            state.restart_count = state.restart_count.saturating_add(1);
            state.last_error = Some(message);
        });
    }

    fn set_running(&self, version: String) {
        self.update_state(|state| {
            state.available = true;
            state.status = "running".to_string();
            state.restarting = false;
            state.version = Some(version);
            state.last_error = None;
        });
    }

    fn set_stopped(&self) {
        *self
            .inner
            .endpoint
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.update_state(|state| {
            state.available = false;
            state.status = "stopped".to_string();
            state.restarting = false;
            state.version = None;
        });
    }

    async fn sleep_backoff(&self, backoff_ms: &mut u64) -> bool {
        let wait = Duration::from_millis(*backoff_ms);
        *backoff_ms = (*backoff_ms).saturating_mul(2).min(RESTART_MAX_MS);
        tokio::select! {
            _ = tokio::time::sleep(wait) => self.inner.stop_requested.load(Ordering::SeqCst),
            _ = self.inner.shutdown.notified() => true,
        }
    }

    async fn supervise(self: Arc<Self>) {
        let mut backoff_ms = RESTART_BASE_MS;
        loop {
            if self.inner.stop_requested.load(Ordering::SeqCst) {
                break;
            }
            let Some(bin) = self.inner.bin.clone() else {
                break;
            };
            let authorized_dirs = self
                .inner
                .authorized_dirs
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let settings = settings::load_settings(
                &self.inner.db,
                &authorized_dirs,
                self.inner.default_listen_port,
            )
            .await;
            let port = match pick_free_loopback_port() {
                Ok(port) => port,
                Err(error) => {
                    self.mark_failure(format!("无法分配 aria2 RPC 端口：{error}"));
                    if self.sleep_backoff(&mut backoff_ms).await {
                        break;
                    }
                    continue;
                }
            };
            let secret = random_token(32);
            if let Err(error) = ensure_session_file(&self.inner.session_path) {
                self.mark_failure(format!("无法创建 aria2 session 文件：{error}"));
                if self.sleep_backoff(&mut backoff_ms).await {
                    break;
                }
                continue;
            }
            let state_dir = aria2_state_dir(&self.inner.session_path);
            if let Err(error) = ensure_state_dir(&state_dir) {
                self.mark_failure(format!("无法创建 aria2 状态目录：{error}"));
                if self.sleep_backoff(&mut backoff_ms).await {
                    break;
                }
                continue;
            }
            let conf = build_conf(
                &settings,
                &self.inner.session_path,
                &state_dir,
                port,
                &secret,
            );
            if let Err(error) = write_conf_file(&self.inner.conf_path, &conf) {
                self.mark_failure(format!("无法写入 aria2 运行时配置：{error}"));
                if self.sleep_backoff(&mut backoff_ms).await {
                    break;
                }
                continue;
            }
            let endpoint = Endpoint {
                url: format!("http://127.0.0.1:{port}/jsonrpc"),
                secret,
            };

            let mut command = Command::new(&bin);
            command.arg("--conf-path").arg(&self.inner.conf_path);
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            #[cfg(windows)]
            {
                command.creation_flags(WINDOWS_CREATE_NO_WINDOW);
            }
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(error) => {
                    self.mark_failure(format!("启动 aria2 失败：{error}"));
                    if self.sleep_backoff(&mut backoff_ms).await {
                        break;
                    }
                    continue;
                }
            };

            match self.wait_ready(&endpoint, &mut child).await {
                ReadyOutcome::Shutdown => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    self.set_stopped();
                    break;
                }
                ReadyOutcome::Failed(message) => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    self.mark_failure(message);
                    if self.sleep_backoff(&mut backoff_ms).await {
                        break;
                    }
                    continue;
                }
                ReadyOutcome::Ready(version) => {
                    *self
                        .inner
                        .endpoint
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(endpoint.clone());
                    self.set_running(version);
                    backoff_ms = RESTART_BASE_MS;

                    // Running: wait for unexpected exit or a shutdown request.
                    let crash: Option<String> = loop {
                        tokio::select! {
                            _ = self.inner.shutdown.notified() => {
                                if self.inner.stop_requested.load(Ordering::SeqCst) {
                                    self.graceful_stop(&endpoint, &mut child).await;
                                    break None;
                                }
                            }
                            status = child.wait() => {
                                break Some(match status {
                                    Ok(status) => format!("aria2 意外退出（{status}）"),
                                    Err(error) => format!("等待 aria2 进程失败：{error}"),
                                });
                            }
                        }
                    };
                    *self
                        .inner
                        .endpoint
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
                    if self.inner.stop_requested.load(Ordering::SeqCst) {
                        self.set_stopped();
                        break;
                    }
                    if let Some(message) = crash {
                        self.mark_failure(message);
                        if self.sleep_backoff(&mut backoff_ms).await {
                            break;
                        }
                        continue;
                    }
                    break;
                }
            }
        }
        self.set_stopped();
    }

    async fn wait_ready(&self, endpoint: &Endpoint, child: &mut Child) -> ReadyOutcome {
        let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
        loop {
            if self.inner.stop_requested.load(Ordering::SeqCst) {
                return ReadyOutcome::Shutdown;
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    return ReadyOutcome::Failed(format!("aria2 在就绪前退出（{status}）"));
                }
                Ok(None) => {}
                Err(error) => return ReadyOutcome::Failed(format!("检测 aria2 进程失败：{error}")),
            }
            let probe = tokio::time::timeout(
                Duration::from_millis(900),
                rpc::call_raw(
                    &self.inner.http,
                    endpoint,
                    "aria2.getVersion",
                    Vec::new(),
                    Duration::from_millis(900),
                ),
            )
            .await;
            if let Ok(Ok(value)) = probe {
                let version = value
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                return ReadyOutcome::Ready(version);
            }
            if tokio::time::Instant::now() >= deadline {
                return ReadyOutcome::Failed("aria2 未在 20 秒内就绪".to_string());
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(150)) => {}
                _ = self.inner.shutdown.notified() => {
                    if self.inner.stop_requested.load(Ordering::SeqCst) {
                        return ReadyOutcome::Shutdown;
                    }
                }
            }
        }
    }

    async fn graceful_stop(&self, endpoint: &Endpoint, child: &mut Child) {
        let _ = rpc::call_raw(
            &self.inner.http,
            endpoint,
            "aria2.saveSession",
            Vec::new(),
            Duration::from_secs(3),
        )
        .await;
        let _ = rpc::call_raw(
            &self.inner.http,
            endpoint,
            "aria2.shutdown",
            Vec::new(),
            Duration::from_secs(3),
        )
        .await;
        match tokio::time::timeout(Duration::from_secs(6), child.wait()).await {
            Ok(_) => {}
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
        }
    }
}

enum ReadyOutcome {
    Ready(String),
    Failed(String),
    Shutdown,
}

fn pick_free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| error.to_string())
}

fn ensure_session_file(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if !path.exists() {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
    }
    Ok(())
}

/// Aria2 Next keeps resume and stream-recovery state under `state-dir`, not in
/// `.aria2` files next to the payload. Keep it inside MODL_DATA_DIR so the fnOS app
/// user always owns a writable directory (the service's HOME may be unset/read-only).
fn aria2_state_dir(session_path: &Path) -> PathBuf {
    session_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("aria2-state")
}

fn ensure_state_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Convert a path for use inside an aria2 conf value (forward slashes work on Windows too).
fn aria2_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Runtime aria2 config: only the conf file carries the RPC secret and loopback port.
fn build_conf(
    settings: &AppSettings,
    session_path: &Path,
    state_dir: &Path,
    port: u16,
    secret: &str,
) -> String {
    let session = aria2_path(session_path);
    let state = aria2_path(state_dir);
    let mut lines = vec![
        "enable-rpc=true".to_string(),
        "rpc-listen-all=false".to_string(),
        format!("rpc-listen-port={port}"),
        format!("rpc-secret={secret}"),
        "continue=true".to_string(),
        "save-session-interval=30".to_string(),
        // aria2's save-session writes only unfinished tasks by default. force-save also
        // keeps completed results in the session so tellStopped can return them after
        // the app/engine restarts (the design promises stopped tasks stay visible).
        "force-save=true".to_string(),
        format!("save-session={session}"),
        format!("input-file={session}"),
        format!("state-dir={state}"),
        format!("max-concurrent-downloads={}", settings.max_concurrent),
        format!(
            "max-overall-download-limit={}",
            settings.global_download_limit.saturating_mul(1024)
        ),
        format!("split={}", settings.split),
        format!(
            "max-connection-per-server={}",
            settings.max_connection_per_server
        ),
        "max-download-result=1000".to_string(),
        "auto-file-renaming=false".to_string(),
        // Configurable via settings (default `falloc`): preallocate the full file before
        // concurrent HTTP writes, matching Motrix; `none` allocates as data arrives
        // (aria2-next's default). Old rows without the field fall back to `falloc` in
        // load_settings.
        format!("file-allocation={}", settings.file_allocation),
        // 503 retry profile aligned with Motrix's aria2.conf: max-tries=0 removes aria2-next's
        // default 5-attempt cap so HTTP 503 is retried every 10s until the remote recovers;
        // max-file-not-found=10 still bounds missing-file (404) retries.
        "max-tries=0".to_string(),
        "retry-wait=10".to_string(),
        "max-file-not-found=10".to_string(),
    ];
    if !settings.default_dir.is_empty() {
        lines.push(format!(
            "dir={}",
            aria2_path(Path::new(&settings.default_dir))
        ));
    }
    let mut conf = lines.join("\n");
    conf.push('\n');
    conf
}

fn write_conf_file(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_has_required_options_and_contains_no_argv_secret() {
        let settings = AppSettings {
            default_dir: "/vol1/1000/Downloads".to_string(),
            max_concurrent: 5,
            global_download_limit: 0,
            split: 5,
            max_connection_per_server: 5,
            file_allocation: "falloc".to_string(),
            listen_port: 16800,
            allowed_origins: Vec::new(),
        };
        let conf = build_conf(
            &settings,
            Path::new("/data/aria2.session"),
            Path::new("/data/aria2-state"),
            45678,
            "SECRET123",
        );
        for expected in [
            "enable-rpc=true",
            "rpc-listen-all=false",
            "rpc-listen-port=45678",
            "rpc-secret=SECRET123",
            "continue=true",
            "state-dir=/data/aria2-state",
            "save-session-interval=30",
            "force-save=true",
            "save-session=/data/aria2.session",
            "input-file=/data/aria2.session",
            "max-concurrent-downloads=5",
            "max-overall-download-limit=0",
            "split=5",
            "max-connection-per-server=5",
            "max-download-result=1000",
            "auto-file-renaming=false",
            "file-allocation=falloc",
            "max-tries=0",
            "retry-wait=10",
            "max-file-not-found=10",
            "dir=/vol1/1000/Downloads",
        ] {
            assert!(
                conf.contains(expected),
                "missing {expected} in conf:\n{conf}"
            );
        }

        // `none` is emitted verbatim instead of the previously hardcoded `falloc`.
        let mut allocation_none = settings.clone();
        allocation_none.file_allocation = "none".to_string();
        let none_conf = build_conf(
            &allocation_none,
            Path::new("/data/aria2.session"),
            Path::new("/data/aria2-state"),
            45678,
            "SECRET123",
        );
        assert!(
            none_conf.contains("file-allocation=none"),
            "missing file-allocation=none in conf:\n{none_conf}"
        );
        assert!(
            !none_conf.contains("file-allocation=falloc"),
            "none conf still contains falloc:\n{none_conf}"
        );
    }

    #[test]
    fn write_conf_is_private_on_unix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("aria2.conf");
        write_conf_file(&path, "rpc-secret=abc\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "rpc-secret=abc\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn state_dir_is_created_under_data_dir_with_private_mode() {
        let dir = tempfile::tempdir().unwrap();
        let session = dir.path().join("aria2.session");
        let state = aria2_state_dir(&session);
        assert_eq!(state, dir.path().join("aria2-state"));
        ensure_state_dir(&state).unwrap();
        assert!(state.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&state).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
    }

    #[test]
    fn pick_free_port_returns_nonzero_loopback_port() {
        let port = pick_free_loopback_port().unwrap();
        assert!(port > 0);
    }
}
