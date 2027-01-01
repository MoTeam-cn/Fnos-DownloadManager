//! Runtime aria2 configuration: loopback port allocation, session/state paths and the private
//! runtime conf file.

use std::fs::OpenOptions;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use crate::settings::AppSettings;

pub(super) fn pick_free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| error.to_string())
}

pub(super) fn ensure_session_file(path: &Path) -> std::io::Result<()> {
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
pub(super) fn aria2_state_dir(session_path: &Path) -> PathBuf {
    session_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("aria2-state")
}

pub(super) fn ensure_state_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Copy a non-empty `aria2.session` next to itself before aria2 loads it. Empty or missing
/// sessions never overwrite the backup, so the last known non-empty snapshot survives a
/// restart that would otherwise begin from an empty session.
pub(super) fn backup_session_file(session_path: &Path) -> std::io::Result<Option<PathBuf>> {
    let metadata = match std::fs::metadata(session_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if metadata.len() == 0 {
        return Ok(None);
    }
    let mut backup = session_path.as_os_str().to_os_string();
    backup.push(".bak");
    let backup = PathBuf::from(backup);
    std::fs::copy(session_path, &backup)?;
    Ok(Some(backup))
}

/// Convert a path for use inside an aria2 conf value (forward slashes work on Windows too).
fn aria2_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Runtime aria2 config: only the conf file carries the RPC secret and loopback port.
pub(super) fn build_conf(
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

pub(super) fn write_conf_file(path: &Path, content: &str) -> std::io::Result<()> {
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
