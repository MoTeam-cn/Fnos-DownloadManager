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

#[path = "magnet_confirm/magnet_pending.rs"]
mod magnet_pending;
#[path = "magnet_confirm/magnet_restart.rs"]
mod magnet_restart;
