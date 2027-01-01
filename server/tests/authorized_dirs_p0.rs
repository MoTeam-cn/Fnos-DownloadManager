//! P0 safety regression tests: authorized-directory snapshot persistence, revocation pause and
//! whitespace-preserving path validation.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State as AxumState;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use modl_server::authorized_dirs;
use modl_server::clock::ManualClock;
use modl_server::handlers::settings::apply_refreshed_authorized_dirs;
use modl_server::tasks::pause_unauthorized_tasks;
use modl_server::{AppConfig, AppState};
use serde_json::{json, Value};
use tempfile::tempdir;

use common::s1::Harness;
use common::TestApp;

fn task(gid: Option<&str>, status: &str, dir: &str) -> Value {
    let mut task = json!({
        "status": status,
        "totalLength": "100",
        "completedLength": "0",
        "downloadSpeed": "0",
        "uploadSpeed": "0",
        "connections": "0",
        "dir": dir,
        "files": [{
            "index": "1",
            "path": format!("{}/file.bin", dir.trim_end_matches(['/', '\\'])),
            "length": "100",
            "completedLength": "0"
        }],
        "uris": [{ "uri": "https://example.com/file.bin", "status": "used" }],
        "errorCode": "0",
        "errorMessage": ""
    });
    if let Some(gid) = gid {
        task["gid"] = json!(gid);
    }
    task
}

fn fake_task_status(fake: &common::fake_aria2::FakeAria2, gid: &str) -> String {
    fake.with_state(|state| {
        state
            .tasks
            .iter()
            .find(|task| task["gid"] == gid)
            .and_then(|task| task["status"].as_str())
            .unwrap_or("<missing>")
            .to_string()
    })
}

fn pause_params(fake: &common::fake_aria2::FakeAria2) -> Vec<String> {
    let mut gids: Vec<String> = fake
        .calls()
        .into_iter()
        .filter(|(method, _)| method == "aria2.pause")
        .map(|(_, params)| {
            params
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    gids.sort();
    gids
}

#[path = "authorized_dirs_p0/authorized_dirs_cases.rs"]
mod authorized_dirs_cases;
