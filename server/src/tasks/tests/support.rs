//! Shared fixtures for task unit tests.

use serde_json::{json, Value};

use crate::tasks::TaskMeta;

pub(super) fn sample_active() -> Value {
    json!({
        "gid": "abc123",
        "status": "active",
        "totalLength": "1048576",
        "completedLength": "524288",
        "downloadSpeed": "10240",
        "uploadSpeed": "0",
        "connections": "3",
        "dir": "/vol1/1000/Downloads",
        "errorCode": "0",
        "errorMessage": "",
        "eta": "51",
        "files": [{ "index": "1", "path": "/vol1/1000/Downloads/movie.mkv", "length": "1048576", "completedLength": "524288" }],
        "uris": [{ "uri": "https://example.com/movie.mkv", "status": "used" }]
    })
}

pub(super) fn magnet_meta(confirm_state: Option<&str>, metadata_gid: Option<&str>) -> TaskMeta {
    TaskMeta {
        gid: "m1".into(),
        added_at: "2026-12-30T10:00:00Z".into(),
        source: Some("magnet".into()),
        options_json: Some("{\"pause-metadata\":\"true\"}".into()),
        confirm_state: confirm_state.map(str::to_string),
        metadata_gid: metadata_gid.map(str::to_string),
    }
}

pub(super) fn paused_resolved_magnet() -> Value {
    json!({
        "gid": "dl1",
        "status": "paused",
        "totalLength": "300",
        "completedLength": "0",
        "downloadSpeed": "0",
        "uploadSpeed": "0",
        "connections": "0",
        "dir": "/vol1/1000/Downloads",
        "files": [
            { "index": "1", "path": "/vol1/1000/Downloads/Show/e01.mkv", "length": "100", "completedLength": "0", "selected": "true" },
            { "index": "2", "path": "/vol1/1000/Downloads/Show/e02.mkv", "length": "200", "completedLength": "0", "selected": "false" }
        ],
        "bittorrent": { "info": { "name": "Show" } },
        "uris": [{ "uri": "magnet:?xt=urn:btih:abc", "status": "used" }],
        "errorCode": "0"
    })
}
