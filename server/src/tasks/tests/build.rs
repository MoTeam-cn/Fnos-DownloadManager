//! Building task lists from aria2 response sets and aggregating stats.

use std::collections::HashMap;

use serde_json::json;

use super::support::{magnet_meta, paused_resolved_magnet, sample_active};
use crate::tasks::{
    blocks_unpause, build_tasks, stats, CONFIRM_CONFIRMED, CONFIRM_METADATA, CONFIRM_PENDING,
};

#[test]
fn metadata_gid_is_hidden_and_unpause_is_blocked_until_confirmed() {
    let mut meta = HashMap::new();
    meta.insert("m0".to_string(), magnet_meta(Some(CONFIRM_METADATA), None));
    meta.insert(
        "dl1".to_string(),
        magnet_meta(Some(CONFIRM_PENDING), Some("m0")),
    );
    let metadata_gid = json!({
        "gid": "m0", "status": "complete", "totalLength": "0", "completedLength": "0",
        "dir": "/d", "files": [], "bittorrent": { "info": null },
        "uris": [{ "uri": "magnet:?xt=urn:btih:abc" }], "followedBy": ["dl1"]
    });
    let tasks = build_tasks(
        &[],
        &[paused_resolved_magnet()],
        std::slice::from_ref(&metadata_gid),
        &meta,
    );
    assert_eq!(tasks.len(), 1, "only the resolved download is shown");
    assert_eq!(tasks[0].gid, "dl1");
    assert_eq!(tasks[0].awaiting_confirmation, Some(true));

    let pending = magnet_meta(Some(CONFIRM_PENDING), None);
    assert!(blocks_unpause(Some(&pending), &paused_resolved_magnet()));
    // While metadata is still being fetched the task may be paused/resumed freely.
    let fetching =
        json!({ "gid": "m1", "status": "paused", "totalLength": "0", "files": [], "uris": [] });
    assert!(!blocks_unpause(Some(&pending), &fetching));
    let confirmed = magnet_meta(Some(CONFIRM_CONFIRMED), Some("m0"));
    assert!(!blocks_unpause(Some(&confirmed), &paused_resolved_magnet()));
    assert!(!blocks_unpause(None, &paused_resolved_magnet()));
}

#[test]
fn waiting_positions_are_one_based_and_stats_match() {
    let raw1 = json!({ "gid": "w1", "status": "waiting", "totalLength": "1", "completedLength": "0", "files": [], "uris": [] });
    let raw2 = json!({ "gid": "w2", "status": "waiting", "totalLength": "1", "completedLength": "0", "files": [], "uris": [] });
    let tasks = build_tasks(&[sample_active()], &[raw1, raw2], &[], &HashMap::new());
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[0].gid, "abc123");
    assert_eq!(tasks[1].queue_position, Some(1));
    assert_eq!(tasks[2].queue_position, Some(2));
    let stats = stats(&tasks);
    assert_eq!(stats.active, 1);
    assert_eq!(stats.waiting, 2);
    assert_eq!(stats.total, 3);
    assert_eq!(stats.total_speed, 10240);
}
