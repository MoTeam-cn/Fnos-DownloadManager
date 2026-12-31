mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use modl_server::clock::ManualClock;
use modl_server::{build_router, AppConfig, AppState};
use serde_json::{json, Value};
use tower::ServiceExt;

use common::fake_aria2::INTERNAL_SECRET;
use common::s1::Harness;

const MAGNET: &str = "magnet:?xt=urn:btih:abcdef0123456789&dn=Resolved.Show.S01";

async fn add_magnet(h: &Harness) -> (String, Value) {
    let root = h.root_text();
    let r = h
        .post("/api/tasks/uri")
        .json(json!({ "urls": [MAGNET], "dir": root }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let outcome = &r.body[0];
    assert_eq!(outcome["ok"], true, "{}", r.text);
    let gid = outcome["gid"].as_str().expect("gid").to_string();
    (gid, outcome["task"].clone())
}

async fn snapshot(h: &Harness) -> Value {
    let r = h.get("/api/snapshot").send().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    r.body
}

fn task<'a>(snap: &'a Value, gid: &str) -> &'a Value {
    snap["tasks"]
        .as_array()
        .expect("tasks array")
        .iter()
        .find(|task| task["gid"] == gid)
        .unwrap_or_else(|| panic!("task {gid} missing from snapshot: {snap}"))
}

async fn meta_state(
    h: &Harness,
    gid: &str,
) -> Option<(Option<String>, Option<String>, Option<String>)> {
    sqlx::query_as("SELECT confirm_state, metadata_gid, options_json FROM task_meta WHERE gid = ?")
        .bind(gid)
        .fetch_optional(&h.app.state.db)
        .await
        .expect("read task_meta")
}

fn call_count(h: &Harness, method: &str) -> usize {
    h.fake
        .calls()
        .iter()
        .filter(|(name, _)| name == method)
        .count()
}

#[tokio::test]
async fn magnet_resolves_to_paused_pending_task_then_confirms_selected_files() {
    let h = Harness::new().await;
    let root = h.root_text();
    let (mgid, task0) = add_magnet(&h).await;
    assert_eq!(task0["kind"], "magnet");
    assert_eq!(task0["metaPending"], true);
    assert!(task0.get("awaitingConfirmation").is_none(), "{task0}");

    // The REST add must ask aria2 to pause the content download created from metadata.
    let add_options = h.fake.last_call("aria2.addUri").expect("addUri call")[1].clone();
    assert_eq!(add_options["pause-metadata"], "true", "{add_options}");
    let (state, metadata_gid, _) = meta_state(&h, &mgid).await.expect("task_meta row");
    assert_eq!(state.as_deref(), Some("pending"));
    assert_eq!(metadata_gid, None);

    // While metadata is still fetching the task shows metaPending and is not confirmable.
    let snap = snapshot(&h).await;
    assert_eq!(snap["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(task(&snap, &mgid)["metaPending"], true);
    assert!(task(&snap, &mgid).get("awaitingConfirmation").is_none());
    let r = h
        .post(&format!("/api/tasks/{mgid}/confirm"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.text);
    assert_eq!(r.error_code(), "task_not_awaiting_confirmation");

    // aria2 finishes the metadata download: the magnet GID completes with followedBy and a
    // paused content GID with the resolved file list appears.
    let dgid = h.fake.resolve_magnet(&mgid);
    let snap = snapshot(&h).await;
    let tasks = snap["tasks"].as_array().unwrap();
    assert_eq!(
        tasks.len(),
        1,
        "metadata GID must be folded into the download: {snap}"
    );
    let d = task(&snap, &dgid);
    assert_eq!(d["name"], "Resolved.Show.S01");
    assert_eq!(d["kind"], "magnet");
    assert_eq!(d["status"], "paused");
    assert_eq!(d["awaitingConfirmation"], true);
    assert_eq!(d["metadataGid"], mgid.as_str());
    assert_eq!(d["filesCount"], 3);
    assert_eq!(d["totalBytes"], 600);
    assert_eq!(d["dir"], root.as_str());
    assert!(d.get("metaPending").is_none());
    assert_eq!(d["files"][0]["name"], "e01.mkv");
    assert_eq!(d["files"][0]["length"], 100);
    assert_eq!(d["addedAt"], task0["addedAt"]);
    // No content was unpaused before confirmation, and the metadata result was dropped.
    assert_eq!(call_count(&h, "aria2.unpause"), 0);
    assert!(
        h.fake
            .calls()
            .iter()
            .any(|(name, params)| name == "aria2.removeDownloadResult"
                && params == &vec![json!(mgid)])
    );
    let (state, metadata_gid, options) = meta_state(&h, &dgid).await.expect("followed meta");
    assert_eq!(state.as_deref(), Some("pending"));
    assert_eq!(metadata_gid.as_deref(), Some(mgid.as_str()));
    assert_eq!(
        options
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .as_ref()
            .and_then(|value| value.get("pause-metadata"))
            .and_then(Value::as_str),
        Some("true")
    );
    assert!(
        meta_state(&h, &mgid).await.is_none(),
        "metadata task_meta must be gone"
    );

    // A second snapshot is stable (no migration loop, still exactly one task).
    let again = snapshot(&h).await;
    assert_eq!(again["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(task(&again, &dgid)["awaitingConfirmation"], true);

    // Normal resume paths must not bypass the confirmation.
    let r = h
        .post(&format!("/api/tasks/{dgid}/unpause"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.text);
    assert_eq!(r.error_code(), "confirmation_required");
    assert_eq!(call_count(&h, "aria2.unpause"), 0);
    let r = h
        .post("/api/tasks/bulk")
        .json(json!({ "action": "unpause", "gids": [dgid] }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body[0]["ok"], false, "{}", r.text);
    let r = h
        .post("/api/tasks/unpause-all")
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["skipped"], 1, "{}", r.text);
    assert_eq!(call_count(&h, "aria2.unpause"), 0);

    // Invalid selections never touch aria2.
    let r = h
        .post(&format!("/api/tasks/{dgid}/confirm"))
        .json(json!({ "fileIndexes": [] }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert_eq!(r.error_code(), "validation_error");
    assert!(r.body["error"]["fields"]["fileIndexes"].is_string());
    let r = h
        .post(&format!("/api/tasks/{dgid}/confirm"))
        .json(json!({ "fileIndexes": [1, 99] }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.text);
    assert_eq!(call_count(&h, "aria2.changeOption"), 0);
    assert_eq!(call_count(&h, "aria2.unpause"), 0);

    // Confirming a subset applies aria2 select-file first, then unpauses.
    let r = h
        .post(&format!("/api/tasks/{dgid}/confirm"))
        .json(json!({ "fileIndexes": [3, 1, 1] }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["ok"], true);
    assert_eq!(r.body["selectedFiles"], json!([1, 3]));
    assert_eq!(
        h.fake.effective_option(&dgid, "select-file"),
        Some(json!("1,3"))
    );
    assert_eq!(call_count(&h, "aria2.changeOption"), 1);
    assert_eq!(call_count(&h, "aria2.unpause"), 1);
    let calls = h.fake.calls();
    let change_pos = calls
        .iter()
        .position(|(name, _)| name == "aria2.changeOption")
        .unwrap();
    let unpause_pos = calls
        .iter()
        .position(|(name, _)| name == "aria2.unpause")
        .unwrap();
    assert!(
        change_pos < unpause_pos,
        "select-file must be set BEFORE unpause: {calls:?}"
    );

    let snap = snapshot(&h).await;
    let d = task(&snap, &dgid);
    assert_eq!(d["status"], "active");
    assert!(d.get("awaitingConfirmation").is_none(), "{d}");
    assert_eq!(d["metadataGid"], mgid.as_str());
    assert_eq!(d["files"][0]["selected"], true);
    assert_eq!(d["files"][1]["selected"], false);
    assert_eq!(d["files"][2]["selected"], true);

    let (state, _, options) = meta_state(&h, &dgid).await.expect("confirmed meta");
    assert_eq!(state.as_deref(), Some("confirmed"));
    let options: Value = serde_json::from_str(options.as_deref().unwrap()).unwrap();
    assert_eq!(options["select-file"], "1,3");
    assert!(options.get("pause-metadata").is_none(), "{options}");

    // Confirming again is a conflict, not a second unpause.
    let r = h
        .post(&format!("/api/tasks/{dgid}/confirm"))
        .json(json!({ "fileIndexes": [1] }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.text);
    assert_eq!(r.error_code(), "task_not_awaiting_confirmation");
    assert_eq!(call_count(&h, "aria2.unpause"), 1);

    // The task is now an ordinary download again: pause/resume works.
    let r = h
        .post(&format!("/api/tasks/{dgid}/pause"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let r = h
        .post(&format!("/api/tasks/{dgid}/unpause"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
}

#[tokio::test]
async fn magnet_confirm_without_selection_defaults_to_all_files() {
    let h = Harness::new().await;
    let (mgid, _) = add_magnet(&h).await;
    let dgid = h.fake.resolve_magnet(&mgid);
    let snap = snapshot(&h).await;
    assert_eq!(task(&snap, &dgid)["awaitingConfirmation"], true);

    let r = h
        .post(&format!("/api/tasks/{dgid}/confirm"))
        .json(json!({}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["selectedFiles"], json!([1, 2, 3]));
    assert_eq!(
        h.fake.effective_option(&dgid, "select-file"),
        Some(json!("1,2,3"))
    );
    let snap = snapshot(&h).await;
    assert!(task(&snap, &dgid).get("awaitingConfirmation").is_none());
    assert_eq!(task(&snap, &dgid)["status"], "active");
}

#[tokio::test]
async fn pending_magnet_can_be_removed_before_confirmation_without_orphans() {
    let h = Harness::new().await;
    let (mgid, _) = add_magnet(&h).await;
    let dgid = h.fake.resolve_magnet(&mgid);
    let snap = snapshot(&h).await;
    assert_eq!(snap["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(task(&snap, &dgid)["awaitingConfirmation"], true);

    // Removing the pending download must also leave no metadata task/meta behind.
    let r = h
        .delete(&format!("/api/tasks/{dgid}?deleteFiles=false"))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let snap = snapshot(&h).await;
    assert_eq!(snap["tasks"], json!([]));
    assert_eq!(h.fake.task_count(), 0, "no aria2 task must remain: {snap}");
    assert!(meta_state(&h, &dgid).await.is_none());
    assert!(meta_state(&h, &mgid).await.is_none());

    // Removing while metadata is still fetching is also clean.
    let (mgid2, _) = add_magnet(&h).await;
    let r = h
        .delete(&format!("/api/tasks/{mgid2}?deleteFiles=false"))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let snap = snapshot(&h).await;
    assert_eq!(snap["tasks"], json!([]));
    assert_eq!(h.fake.task_count(), 0);
    assert!(meta_state(&h, &mgid2).await.is_none());
}

#[tokio::test]
async fn magnet_that_was_not_paused_by_the_engine_is_held_then_confirmed() {
    let h = Harness::new().await;
    let (mgid, _) = add_magnet(&h).await;
    let dgid = h.fake.resolve_magnet(&mgid);
    // Simulate an engine that ignored pause-metadata and started the content download.
    h.fake.set_status(&dgid, "active");
    let snap = snapshot(&h).await;
    let d = task(&snap, &dgid);
    assert_eq!(d["status"], "paused", "the reconciler must hold it: {snap}");
    assert_eq!(d["awaitingConfirmation"], true);
    assert_eq!(h.fake.last_call("aria2.pause"), Some(vec![json!(dgid)]));
    assert_eq!(call_count(&h, "aria2.unpause"), 0);

    let r = h
        .post(&format!("/api/tasks/{dgid}/confirm"))
        .json(json!({ "fileIndexes": [2] }))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(
        h.fake.effective_option(&dgid, "select-file"),
        Some(json!("2"))
    );
    assert_eq!(call_count(&h, "aria2.unpause"), 1);
}

async fn restart_app(h: &Harness) -> Router {
    let data_dir = h.app.state.config.data_dir.clone();
    let mut config = AppConfig::for_tests(data_dir);
    config.authorized_dirs = vec![h.root.clone()];
    let clock = Arc::new(ManualClock::new(common::now_unix()));
    let state = AppState::initialize_with_clock(config, clock)
        .await
        .expect("restart state");
    state.engine.attach_external_rpc(
        h.fake.url.clone(),
        INTERNAL_SECRET.to_string(),
        Some("1.37.0".to_string()),
    );
    build_router(state)
}

async fn call_json(
    app: &Router,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let method_str = method.as_str().to_string();
    let (sign_path, sign_query) = path.split_once('?').map_or((path, ""), |(p, q)| (p, q));
    let (body_bytes, content_type) = match body {
        Some(value) => (
            serde_json::to_vec(&value).unwrap(),
            Some("application/json"),
        ),
        None => (Vec::new(), None),
    };
    let digest = modl_server::auth::signature::body_digest(&body_bytes);
    let time = common::now_unix();
    let nonce = modl_server::auth::signature::new_nonce();
    let sign = modl_server::auth::signature::expected_signature(
        token,
        &method_str,
        sign_path,
        sign_query,
        &digest,
        time,
        &nonce,
    );
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-modl-time", time.to_string())
        .header("x-modl-nonce", nonce)
        .header("x-modl-sign", sign);
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    let body = Body::from(body_bytes);
    let mut request = builder.body(body).unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
    let response = app
        .clone()
        .oneshot(request)
        .await
        .expect("router infallible");
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let unwrapped = if parsed.as_object().is_some_and(|object| {
        object.len() == 4
            && object.contains_key("errno")
            && object.contains_key("data")
            && object.contains_key("msg")
            && object.contains_key("time")
    }) {
        parsed["data"].clone()
    } else {
        parsed
    };
    (status, unwrapped)
}

#[tokio::test]
async fn pending_confirmation_survives_a_server_restart_and_can_still_be_confirmed() {
    let h = Harness::new().await;
    let (mgid, _) = add_magnet(&h).await;
    let dgid = h.fake.resolve_magnet(&mgid);
    let snap = snapshot(&h).await;
    assert_eq!(task(&snap, &dgid)["awaitingConfirmation"], true);

    // A fresh AppState + router over the same SQLite file + aria2 state = a process restart.
    let restarted = restart_app(&h).await;
    let (status, body) = call_json(&restarted, &h.access, Method::GET, "/api/snapshot", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let tasks = body["tasks"].as_array().expect("tasks");
    assert_eq!(tasks.len(), 1, "{body}");
    assert_eq!(tasks[0]["gid"], dgid.as_str());
    assert_eq!(tasks[0]["awaitingConfirmation"], true);
    assert_eq!(tasks[0]["metadataGid"], mgid.as_str());
    assert_eq!(tasks[0]["filesCount"], 3);

    let (status, body) = call_json(
        &restarted,
        &h.access,
        Method::POST,
        &format!("/api/tasks/{dgid}/confirm"),
        Some(json!({ "fileIndexes": [2] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["selectedFiles"], json!([2]));
    assert_eq!(
        h.fake.effective_option(&dgid, "select-file"),
        Some(json!("2"))
    );
    // The original router (the pre-restart instance) reads the same persisted state.
    let snap = snapshot(&h).await;
    assert!(task(&snap, &dgid).get("awaitingConfirmation").is_none());
    assert_eq!(task(&snap, &dgid)["status"], "active");
}
