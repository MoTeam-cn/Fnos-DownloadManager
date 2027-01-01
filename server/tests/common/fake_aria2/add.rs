//! Fake aria2 task-creating methods: addUri, addTorrent and addMetalink.

use serde_json::{json, Value};

use super::state::FakeState;

pub(super) fn add_uri(state: &mut FakeState, rest: &[Value]) -> Result<Value, (i64, String)> {
    let urls = rest
        .first()
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let options = rest
        .get(1)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let url = urls
        .first()
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let dir = options
        .get("dir")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let gid = state.alloc_gid();
    let magnet = url.starts_with("magnet:");
    state.options.insert(gid.clone(), options.clone());
    let task = if magnet {
        json!({
            "gid": gid,
            "status": "active",
            "totalLength": "0",
            "completedLength": "0",
            "downloadSpeed": "0",
            "uploadSpeed": "0",
            "connections": "0",
            "dir": dir,
            "files": [],
            "bittorrent": { "info": null },
            "uris": [{ "uri": url, "status": "used" }],
            "errorCode": "0",
            "errorMessage": ""
        })
    } else {
        let tail = url.rsplit('/').next().unwrap_or("file.bin");
        let name = tail.split('?').next().unwrap_or("file.bin");
        let path = format!("{}/{}", dir.trim_end_matches(['/', '\\']), name);
        json!({
            "gid": gid,
            "status": "active",
            "totalLength": "1000",
            "completedLength": "0",
            "downloadSpeed": "0",
            "uploadSpeed": "0",
            "connections": "1",
            "dir": dir,
            "files": [{ "index": "1", "path": path, "length": "1000", "completedLength": "0" }],
            "uris": [{ "uri": url, "status": "used" }],
            "errorCode": "0",
            "errorMessage": ""
        })
    };
    state.tasks.push(task);
    Ok(json!(gid))
}

pub(super) fn add_torrent(state: &mut FakeState, rest: &[Value]) -> Result<Value, (i64, String)> {
    let options = rest
        .get(2)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let dir = options
        .get("dir")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let gid = state.alloc_gid();
    let path = format!("{}/torrent-task.bin", dir.trim_end_matches(['/', '\\']));
    state.options.insert(gid.clone(), options);
    state.tasks.push(json!({
        "gid": gid,
        "status": "active",
        "totalLength": "10",
        "completedLength": "0",
        "downloadSpeed": "0",
        "uploadSpeed": "0",
        "connections": "0",
        "dir": dir,
        "files": [{ "index": "1", "path": path, "length": "10", "completedLength": "0" }],
        "bittorrent": { "info": { "name": "torrent-task" } },
        "uris": [],
        "errorCode": "0",
        "errorMessage": ""
    }));
    Ok(json!(gid))
}

pub(super) fn add_metalink(state: &mut FakeState) -> Result<Value, (i64, String)> {
    let gid = state.alloc_gid();
    state.tasks.push(json!({
        "gid": gid,
        "status": "waiting",
        "totalLength": "10",
        "completedLength": "0",
        "downloadSpeed": "0",
        "uploadSpeed": "0",
        "connections": "0",
        "dir": "",
        "files": [],
        "bittorrent": { "info": { "name": "metalink-task" } },
        "uris": [],
        "errorCode": "0",
        "errorMessage": ""
    }));
    Ok(json!([gid]))
}
