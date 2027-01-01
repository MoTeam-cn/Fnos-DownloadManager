//! Tests for the aria2 runtime configuration helpers.

use std::path::Path;

use crate::settings::AppSettings;

use super::config::{
    aria2_state_dir, backup_session_file, build_conf, ensure_state_dir, pick_free_loopback_port,
    write_conf_file,
};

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
fn backup_session_keeps_last_non_empty_snapshot() {
    let dir = std::env::temp_dir().join(format!("modl-session-bak-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let session = dir.join("aria2.session");

    // Missing or empty session: nothing to back up, and no empty backup overwrites an old one.
    assert!(backup_session_file(&session).unwrap().is_none());
    std::fs::write(&session, "").unwrap();
    assert!(backup_session_file(&session).unwrap().is_none());

    std::fs::write(&session, "http://example/file.bin\n gid=abc\n").unwrap();
    let backup = backup_session_file(&session).unwrap().unwrap();
    assert_eq!(backup, dir.join("aria2.session.bak"));
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        "http://example/file.bin\n gid=abc\n"
    );

    // A later empty session leaves the previous backup intact.
    std::fs::write(&session, "").unwrap();
    assert!(backup_session_file(&session).unwrap().is_none());
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        "http://example/file.bin\n gid=abc\n"
    );
    std::fs::remove_dir_all(&dir).unwrap();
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
