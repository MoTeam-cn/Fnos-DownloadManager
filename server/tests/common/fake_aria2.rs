//! In-process fake aria2 JSON-RPC server for integration tests.
//! It enforces the internal `rpc-secret` on every call (proving the gateway injects its own
//! secret), keeps a tiny task list, and records every call for assertions.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Map, Value};

pub const INTERNAL_SECRET: &str = "internal-secret-0123456789";

pub struct FakeState {
    pub tasks: Vec<Value>,
    pub next_gid: u64,
    pub global: Map<String, Value>,
    /// Effective per-download options (addUri/addTorrent + changeOption overrides).
    pub options: HashMap<String, Map<String, Value>>,
    /// (method, params excluding the internal token) for every authenticated call.
    pub calls: Vec<(String, Vec<Value>)>,
}

impl FakeState {
    fn alloc_gid(&mut self) -> String {
        self.next_gid += 1;
        format!("fake{:08x}", self.next_gid)
    }
}

pub struct FakeAria2 {
    pub url: String,
    pub state: Arc<Mutex<FakeState>>,
}

impl FakeAria2 {
    pub async fn spawn(default_dir: &str) -> Self {
        let mut global = Map::new();
        global.insert("dir".into(), Value::String(default_dir.to_string()));
        global.insert("max-concurrent-downloads".into(), Value::String("2".into()));
        global.insert(
            "max-overall-download-limit".into(),
            Value::String("0".into()),
        );
        global.insert("split".into(), Value::String("5".into()));
        global.insert(
            "max-connection-per-server".into(),
            Value::String("5".into()),
        );
        global.insert("min-split-size".into(), Value::String("1M".into()));
        global.insert("user-agent".into(), Value::String("aria2/1.37.0".into()));
        global.insert("follow-torrent".into(), Value::String("true".into()));
        global.insert("seed-ratio".into(), Value::String("1.0".into()));
        // Sensitive internals that must never leak through getGlobalOption.
        global.insert("rpc-secret".into(), Value::String(INTERNAL_SECRET.into()));
        global.insert("rpc-listen-port".into(), Value::String("45999".into()));
        global.insert(
            "save-session".into(),
            Value::String("C:/data/aria2.session".into()),
        );
        global.insert(
            "input-file".into(),
            Value::String("C:/data/aria2.session".into()),
        );
        global.insert(
            "http-proxy".into(),
            Value::String("http://user:pass@proxy:8080".into()),
        );
        global.insert(
            "all-proxy".into(),
            Value::String("http://user:pass@proxy:8080".into()),
        );
        global.insert(
            "dht-file-path".into(),
            Value::String("C:/data/dht.dat".into()),
        );
        global.insert("log".into(), Value::String("C:/data/aria2.log".into()));
        let state = Arc::new(Mutex::new(FakeState {
            tasks: Vec::new(),
            next_gid: 0,
            global,
            options: HashMap::new(),
            calls: Vec::new(),
        }));
        let router = Router::new()
            .route("/jsonrpc", post(fake_handler))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fake aria2");
        let addr = listener.local_addr().expect("fake aria2 addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Self {
            url: format!("http://127.0.0.1:{}/jsonrpc", addr.port()),
            state,
        }
    }

    pub fn with_state<R>(&self, f: impl FnOnce(&mut FakeState) -> R) -> R {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard)
    }

    pub fn set_status(&self, gid: &str, status: &str) {
        self.with_state(|state| {
            if let Some(task) = state.tasks.iter_mut().find(|task| task["gid"] == gid) {
                task["status"] = json!(status);
            }
        });
    }

    pub fn set_error(&self, gid: &str, code: i64, message: &str) {
        self.with_state(|state| {
            if let Some(task) = state.tasks.iter_mut().find(|task| task["gid"] == gid) {
                task["status"] = json!("error");
                task["errorCode"] = json!(code.to_string());
                task["errorMessage"] = json!(message);
                task["downloadSpeed"] = json!("0");
            }
        });
    }

    /// Replace a task's dir + files (for deleteFiles safety tests).
    pub fn set_task_files(&self, gid: &str, dir: &str, paths: &[String]) {
        self.with_state(|state| {
            if let Some(task) = state.tasks.iter_mut().find(|task| task["gid"] == gid) {
                task["dir"] = json!(dir);
                task["files"] = json!(paths
                    .iter()
                    .enumerate()
                    .map(|(index, path)| json!({
                        "index": (index + 1).to_string(),
                        "path": path,
                        "length": "10",
                        "completedLength": "10"
                    }))
                    .collect::<Vec<_>>());
            }
        });
    }

    pub fn calls(&self) -> Vec<(String, Vec<Value>)> {
        self.with_state(|state| state.calls.clone())
    }

    pub fn last_call(&self, method: &str) -> Option<Vec<Value>> {
        self.with_state(|state| {
            state
                .calls
                .iter()
                .rev()
                .find(|(name, _)| name == method)
                .map(|(_, params)| params.clone())
        })
    }

    pub fn task_count(&self) -> usize {
        self.with_state(|state| state.tasks.len())
    }

    /// Simulate aria2 finishing a magnet's metadata download: the metadata GID becomes
    /// `complete` with `followedBy`, and a content download GID with the resolved file list
    /// is created. With `pause-metadata=true` the new download is `paused`; otherwise it
    /// starts `active` immediately (matching aria2's documented behaviour).
    pub fn resolve_magnet(&self, gid: &str) -> String {
        self.with_state(|state| {
            let index = state
                .tasks
                .iter()
                .position(|task| task["gid"] == gid)
                .unwrap_or_else(|| panic!("no magnet task {gid}"));
            let dir = state.tasks[index]["dir"].as_str().unwrap_or("").to_string();
            let options = state.options.get(gid).cloned().unwrap_or_default();
            let paused = options.get("pause-metadata").and_then(Value::as_str) == Some("true");
            let new_gid = state.alloc_gid();
            let files = [("e01.mkv", "100"), ("e02.mkv", "200"), ("e03.mkv", "300")]
                .iter()
                .enumerate()
                .map(|(i, (name, length))| {
                    json!({
                        "index": (i + 1).to_string(),
                        "path": format!("{dir}/Resolved.Show.S01/{name}"),
                        "length": length,
                        "completedLength": "0",
                        "selected": "true"
                    })
                })
                .collect::<Vec<_>>();
            state.tasks[index]["status"] = json!("complete");
            state.tasks[index]["followedBy"] = json!([new_gid]);
            state.tasks[index]["downloadSpeed"] = json!("0");
            state.tasks.push(json!({
                "gid": new_gid,
                "status": if paused { "paused" } else { "active" },
                "totalLength": "600",
                "completedLength": "0",
                "downloadSpeed": "0",
                "uploadSpeed": "0",
                "connections": "0",
                "dir": dir,
                "files": files,
                "bittorrent": { "info": { "name": "Resolved.Show.S01" } },
                "uris": [],
                "errorCode": "0",
                "errorMessage": ""
            }));
            state.options.insert(new_gid.clone(), options);
            new_gid
        })
    }

    pub fn effective_option(&self, gid: &str, key: &str) -> Option<Value> {
        self.with_state(|state| {
            state
                .options
                .get(gid)
                .and_then(|options| options.get(key))
                .cloned()
        })
    }
}

fn error_response(id: Value, code: i64, message: String) -> serde_json::Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

async fn fake_handler(State(state): State<Arc<Mutex<FakeState>>>, body: Bytes) -> Json<Value> {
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
    let result: Result<Value, (i64, String)> = match method.as_str() {
        "aria2.getVersion" => {
            Ok(json!({ "version": "1.37.0", "enabledFeatures": ["Async DNS resolver"] }))
        }
        "aria2.getGlobalOption" => Ok(Value::Object(state.global.clone())),
        "aria2.getOption" => {
            let gid = rest.first().and_then(Value::as_str).unwrap_or("");
            match state.tasks.iter().find(|task| task["gid"] == gid) {
                Some(task) => Ok(json!({
                    "dir": task["dir"],
                    "out": "movie.bin",
                    "max-connection-per-server": "5",
                    "rpc-secret": INTERNAL_SECRET,
                    "http-proxy": "http://user:pass@proxy:8080"
                })),
                None => Err((1, format!("GID#{gid} is not found"))),
            }
        }
        "aria2.changeGlobalOption" => {
            if let Some(Value::Object(options)) = rest.first() {
                for (key, value) in options {
                    state.global.insert(key.clone(), value.clone());
                }
                Ok(json!("OK"))
            } else {
                Err((-32602, "invalid options".into()))
            }
        }
        "aria2.changeOption" => {
            let gid = rest.first().and_then(Value::as_str).unwrap_or("");
            if state.tasks.iter().any(|task| task["gid"] == gid) {
                if let Some(Value::Object(options)) = rest.get(1) {
                    state
                        .options
                        .entry(gid.to_string())
                        .or_default()
                        .extend(options.clone());
                    if let Some(select) = options.get("select-file").and_then(Value::as_str) {
                        let selected: Vec<&str> = select.split(',').map(str::trim).collect();
                        if let Some(task) = state.tasks.iter_mut().find(|task| task["gid"] == gid) {
                            if let Some(files) = task.get_mut("files").and_then(Value::as_array_mut)
                            {
                                for file in files {
                                    let index = file["index"].as_str().unwrap_or("");
                                    file["selected"] = json!(if selected.contains(&index) {
                                        "true"
                                    } else {
                                        "false"
                                    });
                                }
                            }
                        }
                    }
                }
                Ok(json!("OK"))
            } else {
                Err((1, format!("GID#{gid} is not found")))
            }
        }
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
        "aria2.tellStatus" => {
            let gid = rest.first().and_then(Value::as_str).unwrap_or("");
            match state.tasks.iter().find(|task| task["gid"] == gid) {
                Some(task) => Ok(task.clone()),
                None => Err((1, format!("GID#{gid} is not found"))),
            }
        }
        "aria2.getFiles" => {
            let gid = rest.first().and_then(Value::as_str).unwrap_or("");
            match state.tasks.iter().find(|task| task["gid"] == gid) {
                Some(task) => Ok(task["files"].clone()),
                None => Err((1, format!("GID#{gid} is not found"))),
            }
        }
        "aria2.getUris" => {
            let gid = rest.first().and_then(Value::as_str).unwrap_or("");
            match state.tasks.iter().find(|task| task["gid"] == gid) {
                Some(task) => Ok(task["uris"].clone()),
                None => Err((1, format!("GID#{gid} is not found"))),
            }
        }
        "aria2.addUri" => {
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
        "aria2.addTorrent" => {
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
        "aria2.addMetalink" => {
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
        "aria2.pause" => {
            let gid = rest.first().and_then(Value::as_str).unwrap_or("");
            match state.tasks.iter_mut().find(|task| task["gid"] == gid) {
                Some(task) if task["status"] == "active" || task["status"] == "waiting" => {
                    task["status"] = json!("paused");
                    Ok(json!(gid))
                }
                Some(_) => Err((1, format!("GID#{gid} cannot be paused now"))),
                None => Err((1, format!("GID#{gid} is not found"))),
            }
        }
        "aria2.unpause" => {
            let gid = rest.first().and_then(Value::as_str).unwrap_or("");
            match state.tasks.iter_mut().find(|task| task["gid"] == gid) {
                Some(task) if task["status"] == "paused" => {
                    task["status"] = json!("active");
                    Ok(json!(gid))
                }
                Some(_) => Err((1, format!("GID#{gid} cannot be unpaused now"))),
                None => Err((1, format!("GID#{gid} is not found"))),
            }
        }
        "aria2.pauseAll" => {
            for task in &mut state.tasks {
                if task["status"] == "active" || task["status"] == "waiting" {
                    task["status"] = json!("paused");
                }
            }
            Ok(json!("OK"))
        }
        "aria2.unpauseAll" => {
            for task in &mut state.tasks {
                if task["status"] == "paused" {
                    task["status"] = json!("active");
                }
            }
            Ok(json!("OK"))
        }
        "aria2.remove" | "aria2.removeDownloadResult" => {
            let gid = rest
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(index) = state.tasks.iter().position(|task| task["gid"] == gid) {
                state.tasks.remove(index);
                Ok(json!(gid))
            } else {
                Err((1, format!("GID#{gid} is not found")))
            }
        }
        "aria2.purgeDownloadResult" => {
            state.tasks.retain(|task| {
                !matches!(
                    task["status"].as_str().unwrap_or(""),
                    "complete" | "error" | "removed"
                )
            });
            Ok(json!("OK"))
        }
        "aria2.saveSession" => Ok(json!("OK")),
        "aria2.shutdown" => Ok(json!("OK")),
        "aria2.getSessionInfo" => Ok(json!({ "sessionId": "fake-session" })),
        "aria2.changePosition" | "aria2.changeUri" => Ok(json!("OK")),
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    state.calls.push((method.clone(), rest));
    match result {
        Ok(value) => Json(json!({ "jsonrpc": "2.0", "id": id, "result": value })),
        Err((code, message)) => Json(error_response(id, code, message)),
    }
}
