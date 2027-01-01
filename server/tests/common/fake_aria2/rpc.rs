//! JSON-RPC entry point and read-only dispatch for the fake aria2 server.

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};

use super::state::{FakeState, INTERNAL_SECRET};
use super::{add, control};

fn error_response(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub(super) async fn fake_handler(
    State(state): State<Arc<Mutex<FakeState>>>,
    body: Bytes,
) -> Json<Value> {
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => return Json(error_response(Value::Null, -32700, "parse error".into())),
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let params = request
        .get("params")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let expected = format!("token:{INTERNAL_SECRET}");
    if params.first().and_then(Value::as_str) != Some(expected.as_str()) {
        return Json(error_response(id, -32001, "Unauthorized".into()));
    }
    let rest: Vec<Value> = params.iter().skip(1).cloned().collect();
    let mut guard = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let state = &mut *guard;
    let result = dispatch(state, &method, &rest);
    state.calls.push((method.clone(), rest));
    match result {
        Ok(value) => Json(json!({ "jsonrpc": "2.0", "id": id, "result": value })),
        Err((code, message)) => Json(error_response(id, code, message)),
    }
}

fn dispatch(state: &mut FakeState, method: &str, rest: &[Value]) -> Result<Value, (i64, String)> {
    match method {
        "aria2.getVersion" => {
            Ok(json!({ "version": "1.37.0", "enabledFeatures": ["Async DNS resolver"] }))
        }
        "aria2.getGlobalOption" => Ok(Value::Object(state.global.clone())),
        "aria2.getOption" => get_option(state, rest),
        "aria2.changeGlobalOption" => control::change_global_option(state, rest),
        "aria2.changeOption" => control::change_option(state, rest),
        "aria2.tellActive" => Ok(Value::Array(
            state
                .tasks
                .iter()
                .filter(|task| task["status"] == "active")
                .cloned()
                .collect(),
        )),
        "aria2.tellWaiting" => Ok(Value::Array(
            state
                .tasks
                .iter()
                .filter(|task| task["status"] == "waiting" || task["status"] == "paused")
                .cloned()
                .collect(),
        )),
        "aria2.tellStopped" => Ok(Value::Array(
            state
                .tasks
                .iter()
                .filter(|task| {
                    matches!(
                        task["status"].as_str().unwrap_or(""),
                        "complete" | "error" | "removed"
                    )
                })
                .cloned()
                .collect(),
        )),
        "aria2.tellStatus" => Ok(get_task(state, rest)?.clone()),
        "aria2.getFiles" => Ok(get_task(state, rest)?["files"].clone()),
        "aria2.getUris" => Ok(get_task(state, rest)?["uris"].clone()),
        "aria2.addUri" => add::add_uri(state, rest),
        "aria2.addTorrent" => add::add_torrent(state, rest),
        "aria2.addMetalink" => add::add_metalink(state),
        "aria2.pause" => control::pause(state, rest),
        "aria2.unpause" => control::unpause(state, rest),
        "aria2.pauseAll" => Ok(control::pause_all(state)),
        "aria2.unpauseAll" => Ok(control::unpause_all(state)),
        "aria2.remove" | "aria2.removeDownloadResult" => control::remove(state, rest),
        "aria2.purgeDownloadResult" => Ok(control::purge_download_result(state)),
        "aria2.saveSession" | "aria2.shutdown" => Ok(json!("OK")),
        "aria2.getSessionInfo" => Ok(json!({ "sessionId": "fake-session" })),
        "aria2.changePosition" | "aria2.changeUri" => Ok(json!("OK")),
        _ => Err((-32601, format!("Method not found: {method}"))),
    }
}

fn get_task<'a>(state: &'a FakeState, rest: &[Value]) -> Result<&'a Value, (i64, String)> {
    let gid = rest.first().and_then(Value::as_str).unwrap_or("");
    state
        .tasks
        .iter()
        .find(|task| task["gid"] == gid)
        .ok_or_else(|| (1, format!("GID#{gid} is not found")))
}

fn get_option(state: &FakeState, rest: &[Value]) -> Result<Value, (i64, String)> {
    let task = get_task(state, rest)?;
    Ok(json!({
        "dir": task["dir"],
        "out": "movie.bin",
        "max-connection-per-server": "5",
        "rpc-secret": INTERNAL_SECRET,
        "http-proxy": "http://user:pass@proxy:8080"
    }))
}
