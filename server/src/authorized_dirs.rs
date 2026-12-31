//! Atomic on-disk snapshot of the fnOS authorized-directory allow-list.
//!
//! The live allow-list is seeded from `TRIM_DATA_ACCESSIBLE_PATHS` at startup, but that
//! environment variable only changes when the fnOS app restarts. After an in-app picker refresh
//! replaces the live list, this snapshot makes the refreshed list survive a restart even when
//! the environment still carries the old seed. Writes are atomic: a temp file in the same
//! directory is written, `sync_all`ed and renamed over the snapshot.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;

/// Snapshot filename under `MODL_DATA_DIR` (same directory as the DB and signing key).
pub const AUTHORIZED_DIRS_SNAPSHOT_FILE: &str = "authorized_dirs.json";
const SNAPSHOT_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct AuthorizedDirsSnapshot {
    version: u32,
    dirs: Vec<String>,
}

/// Absolute path of the `<data_dir>/authorized_dirs.json` allow-list snapshot.
pub fn snapshot_path(data_dir: &Path) -> PathBuf {
    data_dir.join(AUTHORIZED_DIRS_SNAPSHOT_FILE)
}

/// Load the persisted allow-list snapshot.
///
/// * `Ok(None)` - no snapshot file exists (first start / env-seeded install).
/// * `Ok(Some(dirs))` - a valid snapshot (possibly empty: the user revoked every directory).
/// * `Err(reason)` - the file exists but is unreadable, malformed, or contains invalid paths.
///   Callers must fall back to the configured seed; a corrupt snapshot never widens access.
pub fn load_snapshot(data_dir: &Path) -> Result<Option<Vec<PathBuf>>, String> {
    let path = snapshot_path(data_dir);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("read {}: {error}", path.display())),
    };
    let snapshot: AuthorizedDirsSnapshot = serde_json::from_slice(&bytes)
        .map_err(|error| format!("parse {}: {error}", path.display()))?;
    if snapshot.version != SNAPSHOT_VERSION {
        return Err(format!(
            "unsupported snapshot version {} in {}",
            snapshot.version,
            path.display()
        ));
    }
    let mut dirs: Vec<PathBuf> = Vec::with_capacity(snapshot.dirs.len());
    for raw in snapshot.dirs {
        let cleaned = paths::clean_absolute(&raw)
            .ok_or_else(|| format!("invalid authorized directory in snapshot: {raw:?}"))?;
        if !dirs.contains(&cleaned) {
            dirs.push(cleaned);
        }
    }
    Ok(Some(dirs))
}

/// Atomically persist the allow-list snapshot under `data_dir`.
///
/// The temp file is created in the same directory (so the rename is atomic on the same
/// filesystem) and is `sync_all`ed before the rename. The snapshot only ever contains the
/// validated, deduplicated list; an invalid list is rejected and nothing is written.
pub fn persist_snapshot(data_dir: &Path, dirs: &[PathBuf]) -> Result<(), String> {
    let validated = paths::validate_authorized_roots(dirs)?;
    let snapshot = AuthorizedDirsSnapshot {
        version: SNAPSHOT_VERSION,
        dirs: validated
            .iter()
            .map(|dir| dir.to_string_lossy().into_owned())
            .collect(),
    };
    let json = serde_json::to_vec_pretty(&snapshot)
        .map_err(|error| format!("serialize authorized-directory snapshot: {error}"))?;

    fs::create_dir_all(data_dir)
        .map_err(|error| format!("create data dir {}: {error}", data_dir.display()))?;
    let target = snapshot_path(data_dir);
    let tmp_name = format!(
        "{AUTHORIZED_DIRS_SNAPSHOT_FILE}.tmp-{}-{}",
        std::process::id(),
        crate::auth::jwt::random_token(8)
    );
    let tmp = data_dir.join(tmp_name);

    let result = (|| -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(&json)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &target)?;
        #[cfg(unix)]
        {
            // Best-effort directory fsync so the rename itself survives a power loss.
            if let Ok(dir) = fs::File::open(data_dir) {
                if let Err(error) = dir.sync_all() {
                    tracing::warn!(%error, "failed to fsync data dir after authorized-dir snapshot rename");
                }
            }
        }
        Ok(())
    })();

    match result {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            Err(format!("write {}: {error}", target.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_preserves_unicode_and_spaces() {
        let data = tempfile::tempdir().unwrap();
        let base = std::env::temp_dir();
        let dirs = vec![
            base.join("我的  下载"),
            base.join("全角\u{3000}空格 目录 "),
            base.join(" 前导空格"),
        ];
        persist_snapshot(data.path(), &dirs).unwrap();
        let loaded = load_snapshot(data.path()).unwrap().unwrap();
        assert_eq!(loaded, dirs);
        // No temp files are left behind after a successful atomic write.
        let leftovers: Vec<String> = std::fs::read_dir(data.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");
    }

    #[test]
    fn persists_and_loads_an_empty_allow_list() {
        let data = tempfile::tempdir().unwrap();
        persist_snapshot(data.path(), &[]).unwrap();
        assert_eq!(load_snapshot(data.path()).unwrap(), Some(Vec::new()));
    }

    #[test]
    fn missing_snapshot_is_none_but_corrupt_or_invalid_is_an_error() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(load_snapshot(data.path()).unwrap(), None);

        std::fs::write(snapshot_path(data.path()), b"not json").unwrap();
        assert!(load_snapshot(data.path()).is_err());

        let invalid = serde_json::json!({ "version": 1, "dirs": ["relative/dir"] });
        std::fs::write(snapshot_path(data.path()), invalid.to_string()).unwrap();
        assert!(load_snapshot(data.path()).is_err());

        let traversal = serde_json::json!({ "version": 1, "dirs": ["/vol1/../etc"] });
        std::fs::write(snapshot_path(data.path()), traversal.to_string()).unwrap();
        assert!(load_snapshot(data.path()).is_err());

        let wrong_version = serde_json::json!({ "version": 99, "dirs": [] });
        std::fs::write(snapshot_path(data.path()), wrong_version.to_string()).unwrap();
        assert!(load_snapshot(data.path()).is_err());
    }

    #[test]
    fn persist_failure_is_reported_and_leaves_no_temp_file() {
        let data = tempfile::tempdir().unwrap();
        // A directory at the target path makes the final rename fail.
        std::fs::create_dir_all(snapshot_path(data.path())).unwrap();
        let dir = std::env::temp_dir().join("modl-persist-failure");
        let error = persist_snapshot(data.path(), std::slice::from_ref(&dir)).unwrap_err();
        assert!(
            error.contains("authorized_dirs.json"),
            "unexpected error: {error}"
        );
        let leftovers: Vec<String> = std::fs::read_dir(data.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");
    }

    #[test]
    fn persist_rejects_invalid_paths_without_writing() {
        let data = tempfile::tempdir().unwrap();
        assert!(persist_snapshot(data.path(), &[PathBuf::from("/vol1/../etc")]).is_err());
        assert!(!snapshot_path(data.path()).exists());
    }
}
