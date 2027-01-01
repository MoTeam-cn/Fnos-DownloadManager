//! Shared state and public handle for the in-process fake aria2 server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::routing::post;
use axum::Router;
use serde_json::{json, Map, Value};

use super::rpc::fake_handler;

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
    pub(super) fn alloc_gid(&mut self) -> String {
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
