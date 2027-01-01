//! Background supervisor task: spawn aria2 with the runtime conf, wait for readiness, restart
//! on crash with exponential backoff, and gracefully save + shut down on request.

use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::process::{Child, Command};

use super::config::{
    aria2_state_dir, backup_session_file, build_conf, ensure_session_file, ensure_state_dir,
    pick_free_loopback_port, write_conf_file,
};
#[cfg(windows)]
use super::constants::WINDOWS_CREATE_NO_WINDOW;
use super::constants::{READY_TIMEOUT, RESTART_BASE_MS, RESTART_MAX_MS};
use super::orphan::{arm_parent_death_signal, reap_orphan_aria2};
use super::rpc::{self, Endpoint};
use super::state::Aria2Manager;

use crate::auth::jwt::random_token;
use crate::settings;

impl Aria2Manager {
    async fn sleep_backoff(&self, backoff_ms: &mut u64) -> bool {
        let wait = Duration::from_millis(*backoff_ms);
        *backoff_ms = (*backoff_ms).saturating_mul(2).min(RESTART_MAX_MS);
        tokio::select! {
            _ = tokio::time::sleep(wait) => self.inner.stop_requested.load(Ordering::SeqCst),
            _ = self.inner.shutdown.notified() => true,
        }
    }

    pub(super) async fn supervise(self: Arc<Self>) {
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
            match backup_session_file(&self.inner.session_path) {
                Ok(Some(path)) => tracing::info!(
                    backup = %path.display(),
                    "backed up aria2 session before start"
                ),
                Ok(None) => {}
                Err(error) => tracing::warn!(
                    %error,
                    "failed to back up aria2 session (continuing)"
                ),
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
            // Old versions could leave a PPID=1 aria2 behind after a SIGKILL; it would keep
            // overwriting the shared session. Clear only such orphans before spawning.
            reap_orphan_aria2(&self.inner.conf_path);
            let endpoint = Endpoint {
                url: format!("http://127.0.0.1:{port}/jsonrpc"),
                secret,
            };

            let mut command = Command::new(&bin);
            arm_parent_death_signal(&mut command);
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
