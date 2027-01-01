//! Normalization of aria2 payloads into the web Task contract.

use serde_json::json;

use super::support::{magnet_meta, paused_resolved_magnet, sample_active};
use crate::tasks::{
    normalize_task, source_kind_for_uri, TaskMeta, CONFIRM_CONFIRMED, CONFIRM_PENDING,
};

#[test]
fn normalizes_http_task_to_web_contract() {
    let meta = TaskMeta {
        gid: "abc123".into(),
        added_at: "2026-12-30T10:00:00Z".into(),
        source: Some("http".into()),
        options_json: None,
        confirm_state: None,
        metadata_gid: None,
    };
    let task = normalize_task(&sample_active(), None, Some(&meta)).unwrap();
    assert_eq!(task.gid, "abc123");
    assert_eq!(task.name, "movie.mkv");
    assert_eq!(task.kind, "http");
    assert_eq!(task.status, "active");
    assert_eq!(task.total_bytes, 1048576);
    assert_eq!(task.completed_bytes, 524288);
    assert_eq!(task.download_speed, 10240);
    assert_eq!(task.eta_seconds, Some(51));
    assert_eq!(task.connections, 3);
    assert_eq!(task.dir, "/vol1/1000/Downloads");
    assert_eq!(task.error_code, None);
    assert_eq!(task.error, None);
    assert_eq!(task.files_count, 1);
    assert_eq!(task.files[0].name, "movie.mkv");
    assert_eq!(task.files[0].completed_length, 524288);
    assert_eq!(task.queue_position, None);
    assert_eq!(task.added_at.as_deref(), Some("2026-12-30T10:00:00Z"));
    assert_eq!(task.uris, vec!["https://example.com/movie.mkv"]);
    assert_eq!(task.meta_pending, None);
    // JSON shape is camelCase as required by web/src/types/api.ts.
    let json = serde_json::to_value(&task).unwrap();
    assert_eq!(json["totalBytes"], 1048576);
    assert_eq!(json["completedBytes"], 524288);
    assert_eq!(json["downloadSpeed"], 10240);
    assert_eq!(json["etaSeconds"], 51);
    assert_eq!(json["filesCount"], 1);
    assert_eq!(json["files"][0]["completedLength"], 524288);
    assert_eq!(json["addedAt"], "2026-12-30T10:00:00Z");
    assert!(json.get("metaPending").is_none());
}

#[test]
fn magnet_without_metadata_is_marked_pending_and_not_faked() {
    let raw = json!({
        "gid": "m1",
        "status": "active",
        "totalLength": "0",
        "completedLength": "0",
        "downloadSpeed": "0",
        "connections": "0",
        "dir": "/vol1/1000/Downloads",
        "files": [],
        "bittorrent": { "info": null },
        "uris": [{ "uri": "magnet:?xt=urn:btih:abcdef", "status": "used" }]
    });
    let task = normalize_task(&raw, None, None).unwrap();
    assert_eq!(task.kind, "magnet");
    assert_eq!(task.meta_pending, Some(true));
    assert_eq!(task.name, "");
    assert_eq!(task.files_count, 0);
    assert!(task.files.is_empty());
    let json = serde_json::to_value(&task).unwrap();
    assert_eq!(json["metaPending"], true);
}

#[test]
fn torrent_task_uses_bittorrent_name_and_kind() {
    let raw = json!({
        "gid": "t1",
        "status": "complete",
        "totalLength": "100",
        "completedLength": "100",
        "downloadSpeed": "0",
        "connections": "0",
        "dir": "/vol1/1000/Downloads",
        "files": [
            { "index": "1", "path": "/vol1/1000/Downloads/Dir/a.txt", "length": "40", "completedLength": "40" },
            { "index": "2", "path": "/vol1/1000/Downloads/Dir/b.txt", "length": "60", "completedLength": "60" }
        ],
        "bittorrent": { "info": { "name": "Dir" } },
        "uris": [],
        "errorCode": "0"
    });
    let task = normalize_task(&raw, None, None).unwrap();
    assert_eq!(task.kind, "torrent");
    assert_eq!(task.name, "Dir");
    assert_eq!(task.status, "complete");
    assert_eq!(task.files_count, 2);
    assert_eq!(task.eta_seconds, None);
    assert_eq!(task.queue_position, None);
}

#[test]
fn resolved_magnet_waits_for_confirmation_only_while_state_is_pending() {
    let pending = magnet_meta(Some(CONFIRM_PENDING), Some("m0"));
    let task = normalize_task(&paused_resolved_magnet(), None, Some(&pending)).unwrap();
    assert_eq!(task.status, "paused");
    assert_eq!(task.awaiting_confirmation, Some(true));
    assert_eq!(task.metadata_gid.as_deref(), Some("m0"));
    assert_eq!(task.meta_pending, None);
    assert_eq!(task.files.len(), 2);
    assert_eq!(task.files[0].selected, Some(true));
    assert_eq!(task.files[1].selected, Some(false));
    let json = serde_json::to_value(&task).unwrap();
    assert_eq!(json["awaitingConfirmation"], true);
    assert_eq!(json["metadataGid"], "m0");
    assert_eq!(json["files"][1]["selected"], false);

    // Confirmed downloads are ordinary paused/active tasks again.
    let confirmed = magnet_meta(Some(CONFIRM_CONFIRMED), Some("m0"));
    let task = normalize_task(&paused_resolved_magnet(), None, Some(&confirmed)).unwrap();
    assert_eq!(task.awaiting_confirmation, None);
    let json = serde_json::to_value(&task).unwrap();
    assert!(json.get("awaitingConfirmation").is_none());

    // Legacy / RPC magnets have no confirm state and are never held.
    let legacy = magnet_meta(None, None);
    assert_eq!(
        normalize_task(&paused_resolved_magnet(), None, Some(&legacy))
            .unwrap()
            .awaiting_confirmation,
        None
    );
}

#[test]
fn error_task_exposes_code_and_message_and_removed_is_dropped() {
    let raw = json!({
        "gid": "e1",
        "status": "error",
        "totalLength": "100",
        "completedLength": "10",
        "downloadSpeed": "0",
        "connections": "0",
        "dir": "/d",
        "errorCode": "3",
        "errorMessage": "Resource not found",
        "files": [{ "index": "1", "path": "/d/x.bin", "length": "100", "completedLength": "10" }],
        "uris": [{ "uri": "https://example.com/x.bin" }]
    });
    let task = normalize_task(&raw, None, None).unwrap();
    assert_eq!(task.status, "error");
    assert_eq!(task.error_code, Some(3));
    assert_eq!(task.error.as_deref(), Some("Resource not found"));
    let removed = json!({ "gid": "r1", "status": "removed" });
    assert!(normalize_task(&removed, None, None).is_none());
}

#[test]
fn uri_scheme_support() {
    assert_eq!(source_kind_for_uri("https://example.com/a"), Some("http"));
    assert_eq!(source_kind_for_uri("http://example.com/a"), Some("http"));
    assert_eq!(source_kind_for_uri("ftp://example.com/a"), Some("ftp"));
    assert_eq!(
        source_kind_for_uri("magnet:?xt=urn:btih:abc&dn=x"),
        Some("magnet")
    );
    assert!(source_kind_for_uri("magnet:?dn=x").is_none());
    assert!(source_kind_for_uri("file:///etc/passwd").is_none());
    assert!(source_kind_for_uri("javascript:alert(1)").is_none());
    assert!(source_kind_for_uri("https://").is_none());
}
