//! Construction, startup/shutdown lifecycle, state transitions and external RPC attachment for
//! the aria2 sidecar manager.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::Notify;

use super::constants::CALL_TIMEOUT;
use super::info::{EngineInfo, EngineState};
use super::rpc::{self, Endpoint, EngineError};
use super::state::{Aria2Inner, Aria2Manager};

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
            if tokio::time::timeout(Duration::from_secs(14), handle)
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

    pub(super) fn mark_failure(&self, message: String) {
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

    pub(super) fn set_running(&self, version: String) {
        self.update_state(|state| {
            state.available = true;
            state.status = "running".to_string();
            state.restarting = false;
            state.version = Some(version);
            state.last_error = None;
        });
    }

    pub(super) fn set_stopped(&self) {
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
}
