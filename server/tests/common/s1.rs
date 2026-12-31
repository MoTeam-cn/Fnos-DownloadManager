//! Shared S1 test harness: TestApp + authorized root + fake aria2 + logged-in admin.

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

use super::fake_aria2::{FakeAria2, INTERNAL_SECRET};
use super::{split_envelope, ReqBuilder, TestApp, TestResponse};

pub struct Harness {
    pub app: TestApp,
    pub root_dir: TempDir,
    pub root: PathBuf,
    pub fake: FakeAria2,
    pub access: String,
}

impl Harness {
    pub async fn new() -> Self {
        let root_dir = tempfile::tempdir().expect("root tempdir");
        let root = root_dir.path().join("Downloads");
        std::fs::create_dir_all(&root).expect("create authorized root");
        let root_text = root.to_string_lossy().into_owned();
        let fake = FakeAria2::spawn(&root_text).await;
        let root_for_config = root.clone();
        let app = TestApp::new_with(move |config| {
            config.authorized_dirs = vec![root_for_config];
        })
        .await;
        app.state.engine.attach_external_rpc(
            fake.url.clone(),
            INTERNAL_SECRET.to_string(),
            Some("1.37.0".to_string()),
        );
        let tokens = app.setup_and_login().await;
        Self {
            app,
            root_dir,
            root,
            fake,
            access: tokens.access_token,
        }
    }

    pub fn root_text(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    pub fn req(&self, method: Method, path: &str) -> ReqBuilder {
        self.app.req(method, path).bearer(&self.access)
    }

    pub fn get(&self, path: &str) -> ReqBuilder {
        self.req(Method::GET, path)
    }

    pub fn post(&self, path: &str) -> ReqBuilder {
        self.req(Method::POST, path)
    }

    pub fn patch(&self, path: &str) -> ReqBuilder {
        self.req(Method::PATCH, path)
    }

    pub fn delete(&self, path: &str) -> ReqBuilder {
        self.req(Method::DELETE, path)
    }
}

/// Signature headers for an empty-body GET that bypasses `send_raw` (used by streaming SSE tests).
pub fn signature_headers(token: &str, method: &str, path: &str) -> Vec<(String, String)> {
    let (sign_path, sign_query) = path.split_once('?').map_or((path, ""), |(p, q)| (p, q));
    let time = super::now_unix();
    let nonce = modl_server::auth::signature::new_nonce();
    let digest = modl_server::auth::signature::body_digest(b"");
    let sign = modl_server::auth::signature::expected_signature(
        token, method, sign_path, sign_query, &digest, time, &nonce,
    );
    vec![
        ("x-modl-time".to_string(), time.to_string()),
        ("x-modl-nonce".to_string(), nonce),
        ("x-modl-sign".to_string(), sign),
    ]
}

/// Send a raw request through the router (for text/plain, multipart, OPTIONS, SSE).
pub async fn send_raw(
    app: &Router,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
    bearer: Option<&str>,
) -> TestResponse {
    let method_str = method.as_str().to_string();
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    if let Some(token) = bearer {
        builder = builder.header("authorization", format!("Bearer {token}"));
        if path.starts_with("/api/") {
            let (sign_path, sign_query) = path.split_once('?').map_or((path, ""), |(p, q)| (p, q));
            let content_type = headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
                .map(|(_, value)| *value)
                .unwrap_or("");
            let digest = if content_type
                .to_ascii_lowercase()
                .starts_with("multipart/form-data")
            {
                "-".to_string()
            } else {
                modl_server::auth::signature::body_digest(&body)
            };
            let time = super::now_unix();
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
            builder = builder
                .header("x-modl-time", time.to_string())
                .header("x-modl-nonce", nonce)
                .header("x-modl-sign", sign);
        }
    }
    let mut request = builder.body(Body::from(body)).expect("build raw request");
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
    let response = app
        .clone()
        .oneshot(request)
        .await
        .expect("router infallible");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("collect response body")
        .to_bytes();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let (body, envelope) = split_envelope(parsed);
    TestResponse {
        status,
        headers,
        body,
        text,
        bytes: bytes.to_vec(),
        envelope,
    }
}

pub fn rpc_request(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": "test-1", "method": method, "params": params })
}

/// PikPakWeb-style JSON-RPC: text/plain body, optional token in params or Authorization.
pub async fn rpc_plain(
    h: &Harness,
    method: &str,
    params: Value,
    bearer: Option<&str>,
    origin: Option<&str>,
) -> TestResponse {
    let body = serde_json::to_vec(&rpc_request(method, params)).expect("serialize rpc");
    let mut headers: Vec<(&str, &str)> = vec![("content-type", "text/plain;charset=UTF-8")];
    if let Some(origin) = origin {
        headers.push(("origin", origin));
    }
    send_raw(&h.app.app, Method::POST, "/jsonrpc", &headers, body, bearer).await
}

/// Create an RPC token and return (id, plaintext secret).
pub async fn create_token(
    h: &Harness,
    name: &str,
    scopes: &[&str],
    dirs: &[String],
    expires_at: Option<&str>,
) -> (String, String) {
    let response = h
        .post("/api/tokens")
        .json(json!({
            "name": name,
            "scopes": scopes,
            "allowed_dirs": dirs,
            "expires_at": expires_at,
        }))
        .send()
        .await;
    assert_eq!(
        response.status,
        StatusCode::OK,
        "create token {name} failed: {}",
        response.text
    );
    let id = response.body["token"]["id"]
        .as_str()
        .expect("token.id")
        .to_string();
    let secret = response.body["secret"]
        .as_str()
        .expect("token.secret")
        .to_string();
    (id, secret)
}

pub fn token_param(secret: &str) -> Value {
    Value::String(format!("token:{secret}"))
}
