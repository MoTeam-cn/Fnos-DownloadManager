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

#[tokio::test]
async fn startup_loads_valid_snapshot_over_env_seed_and_falls_back_on_corrupt() {
    let base = tempdir().unwrap();
    let data = base.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let seed = base.path().join("seed-root");
    let snap = base.path().join("快照 目录  ");
    std::fs::create_dir_all(&seed).unwrap();
    std::fs::create_dir_all(&snap).unwrap();
    authorized_dirs::persist_snapshot(&data, std::slice::from_ref(&snap)).unwrap();

    let mut config = AppConfig::for_tests(data.clone());
    config.authorized_dirs = vec![seed.clone()];
    let state =
        AppState::initialize_with_clock(config, Arc::new(ManualClock::new(common::now_unix())))
            .await
            .unwrap();
    assert_eq!(state.authorized_dirs(), vec![snap.clone()]);

    // Corrupt snapshot: startup warns and falls back to the TRIM_DATA_ACCESSIBLE_PATHS seed.
    let base2 = tempdir().unwrap();
    let data2 = base2.path().join("data");
    std::fs::create_dir_all(&data2).unwrap();
    let seed2 = base2.path().join("seed-root");
    std::fs::create_dir_all(&seed2).unwrap();
    std::fs::write(authorized_dirs::snapshot_path(&data2), b"{broken").unwrap();
    let mut config2 = AppConfig::for_tests(data2);
    config2.authorized_dirs = vec![seed2.clone()];
    let state2 =
        AppState::initialize_with_clock(config2, Arc::new(ManualClock::new(common::now_unix())))
            .await
            .unwrap();
    assert_eq!(state2.authorized_dirs(), vec![seed2.clone()]);
}

#[tokio::test]
async fn snapshot_persist_failure_keeps_old_allow_list_and_returns_5xx() {
    let base = tempdir().unwrap();
    let old_root = base.path().join("old");
    let new_root = base.path().join("new");
    std::fs::create_dir_all(&old_root).unwrap();
    std::fs::create_dir_all(&new_root).unwrap();
    let old_for_config = old_root.clone();
    let app = TestApp::new_with(move |config| config.authorized_dirs = vec![old_for_config]).await;

    // Invalid refreshed paths are rejected before anything is persisted or replaced.
    let invalid =
        apply_refreshed_authorized_dirs(&app.state, vec![std::path::PathBuf::from("relative/dir")])
            .await
            .unwrap_err();
    assert_eq!(invalid.status, StatusCode::BAD_GATEWAY);
    assert_eq!(invalid.code, "fnos_refresh_failed");
    assert_eq!(app.state.authorized_dirs(), vec![old_root.clone()]);

    // Block the snapshot target with a directory so the atomic write/rename fails.
    let snapshot = authorized_dirs::snapshot_path(&app.state.config.data_dir);
    std::fs::create_dir_all(&snapshot).unwrap();
    let error = apply_refreshed_authorized_dirs(&app.state, vec![new_root.clone()])
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(error.code, "authorized_dirs_persist_failed");
    assert_eq!(app.state.authorized_dirs(), vec![old_root]);
}

#[tokio::test]
async fn refresh_pauses_only_active_and_waiting_tasks_outside_new_roots() {
    let h = Harness::new().await;
    let new_root = h.root_dir.path().join("新的  授权\u{3000}目录");
    std::fs::create_dir_all(new_root.join("子目录")).unwrap();
    let outside = h.root_dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let old_root = h.root.clone();
    let inside = new_root.join("子目录");
    let outside_text = outside.to_string_lossy().into_owned();
    let old_text = old_root.to_string_lossy().into_owned();
    let inside_text = inside.to_string_lossy().into_owned();

    let injected = vec![
        task(Some("out-active"), "active", &outside_text),
        task(Some("old-active"), "active", &old_text),
        task(Some("in-active"), "active", &inside_text),
        task(None, "active", &outside_text), // pending magnet metadata without a GID
        task(Some("out-waiting"), "waiting", &outside_text),
        task(Some("in-waiting"), "waiting", &inside_text),
        task(Some("out-paused"), "paused", &outside_text),
        task(Some("out-complete"), "complete", &outside_text),
        task(Some("out-error"), "error", &outside_text),
    ];
    h.fake.with_state(|state| state.tasks.extend(injected));

    // Subscribe before the refresh so the SSE hub broadcasts the paused snapshot.
    let (mut rx, _guard) = h.app.state.hub.subscribe();
    apply_refreshed_authorized_dirs(&h.app.state, vec![new_root.clone()])
        .await
        .unwrap();

    assert_eq!(h.app.state.authorized_dirs(), vec![new_root.clone()]);
    assert_eq!(
        authorized_dirs::load_snapshot(&h.app.state.config.data_dir).unwrap(),
        Some(vec![new_root.clone()])
    );

    // Only active/waiting tasks no longer inside the new roots were paused.
    assert_eq!(fake_task_status(&h.fake, "out-active"), "paused");
    assert_eq!(fake_task_status(&h.fake, "old-active"), "paused");
    assert_eq!(fake_task_status(&h.fake, "out-waiting"), "paused");
    assert_eq!(fake_task_status(&h.fake, "in-active"), "active");
    assert_eq!(fake_task_status(&h.fake, "in-waiting"), "waiting");
    assert_eq!(fake_task_status(&h.fake, "out-paused"), "paused");
    assert_eq!(fake_task_status(&h.fake, "out-complete"), "complete");
    assert_eq!(fake_task_status(&h.fake, "out-error"), "error");
    assert_eq!(
        pause_params(&h.fake),
        vec!["old-active", "out-active", "out-waiting"]
    );

    // The REST snapshot reflects the newly paused tasks.
    let snapshot = h.get("/api/snapshot").send().await;
    assert_eq!(snapshot.status, StatusCode::OK);
    let out_task = snapshot.body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["gid"] == "out-active")
        .expect("out-active in snapshot");
    assert_eq!(out_task["status"], "paused");
    let in_task = snapshot.body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["gid"] == "in-active")
        .expect("in-active in snapshot");
    assert_eq!(in_task["status"], "active");

    // The SSE hub was notified and broadcast a delta carrying the paused status.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut saw_paused_delta = false;
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Ok(delta)) => {
                if delta
                    .upsert
                    .iter()
                    .any(|task| task.gid == "out-active" && task.status == "paused")
                {
                    saw_paused_delta = true;
                    break;
                }
            }
            _ => break,
        }
    }
    assert!(
        saw_paused_delta,
        "SSE hub did not broadcast the paused task state"
    );
}

struct FailingRpc {
    outside_dir: String,
    pause_calls: AtomicUsize,
}

async fn failing_rpc(AxumState(state): AxumState<Arc<FailingRpc>>, body: Bytes) -> Json<Value> {
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let response = match method {
        "aria2.tellActive" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": [task(Some("fail-gid"), "active", &state.outside_dir)]
        }),
        "aria2.tellWaiting" => json!({ "jsonrpc": "2.0", "id": id, "result": [] }),
        "aria2.pause" => {
            state.pause_calls.fetch_add(1, Ordering::SeqCst);
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": 1, "message": "injected pause failure" }
            })
        }
        _ => json!({ "jsonrpc": "2.0", "id": id, "result": "OK" }),
    };
    Json(response)
}

#[tokio::test]
async fn pause_failure_returns_clear_5xx_and_keeps_new_allow_list() {
    let base = tempdir().unwrap();
    let old_root = base.path().join("old");
    let new_root = base.path().join("new");
    let outside = base.path().join("outside");
    for dir in [&old_root, &new_root, &outside] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let old_for_config = old_root.clone();
    let app = TestApp::new_with(move |config| config.authorized_dirs = vec![old_for_config]).await;

    let failing = Arc::new(FailingRpc {
        outside_dir: outside.to_string_lossy().into_owned(),
        pause_calls: AtomicUsize::new(0),
    });
    let router = Router::new()
        .route("/jsonrpc", post(failing_rpc))
        .with_state(failing.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    app.state.engine.attach_external_rpc(
        format!("http://{addr}/jsonrpc"),
        "test-secret".to_string(),
        Some("test".to_string()),
    );

    let error = apply_refreshed_authorized_dirs(&app.state, vec![new_root.clone()])
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::BAD_GATEWAY);
    assert_eq!(error.code, "revocation_pause_failed");
    assert!(
        error.message.contains("fail-gid"),
        "error should name the failing GID, got: {}",
        error.message
    );
    assert!(error.message.contains("injected pause failure"));
    assert_eq!(failing.pause_calls.load(Ordering::SeqCst), 1);

    // The refreshed allow-list is persisted and in force even though pausing failed.
    assert_eq!(app.state.authorized_dirs(), vec![new_root.clone()]);
    assert_eq!(
        authorized_dirs::load_snapshot(&app.state.config.data_dir).unwrap(),
        Some(vec![new_root.clone()])
    );

    // A follow-up refresh with the same roots is a no-op: no second pause attempt.
    apply_refreshed_authorized_dirs(&app.state, vec![new_root.clone()])
        .await
        .unwrap();
    assert_eq!(failing.pause_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn pause_check_is_a_noop_without_an_engine_endpoint() {
    let app = TestApp::new().await;
    let root = std::env::temp_dir();
    let paused = pause_unauthorized_tasks(&app.state, std::slice::from_ref(&root))
        .await
        .unwrap();
    assert!(paused.is_empty());
}

#[tokio::test]
async fn concurrent_refreshes_are_serialized_and_pause_only_once() {
    let h = Harness::new().await;
    let new_root = h.root_dir.path().join("new-root");
    std::fs::create_dir_all(&new_root).unwrap();
    let outside = h.root_dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let outside_text = outside.to_string_lossy().into_owned();
    h.fake.with_state(|state| {
        state
            .tasks
            .push(task(Some("race-gid"), "active", &outside_text))
    });

    let (first, second) = tokio::join!(
        apply_refreshed_authorized_dirs(&h.app.state, vec![new_root.clone()]),
        apply_refreshed_authorized_dirs(&h.app.state, vec![new_root.clone()]),
    );
    first.unwrap();
    second.unwrap();
    assert_eq!(fake_task_status(&h.fake, "race-gid"), "paused");
    assert_eq!(pause_params(&h.fake), vec!["race-gid"]);
}
