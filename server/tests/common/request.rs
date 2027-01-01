//! Signed HTTP request builder used by the shared test app.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Method, Request};
use axum::Router;
use http_body_util::BodyExt;
use modl_server::clock::ManualClock;
use serde_json::Value;
use tower::ServiceExt;

use super::response::{split_envelope, TestResponse};

pub struct ReqBuilder {
    app: Router,
    method: Method,
    path: String,
    token: Option<String>,
    body: Option<Value>,
    headers: Vec<(String, String)>,
    ip: SocketAddr,
    clock: Arc<ManualClock>,
    auto_sign: bool,
    sign_time: Option<i64>,
    sign_nonce: Option<String>,
}

impl ReqBuilder {
    pub(super) fn new(app: Router, method: Method, path: &str, clock: Arc<ManualClock>) -> Self {
        Self {
            app,
            method,
            path: path.to_string(),
            token: None,
            body: None,
            headers: Vec::new(),
            ip: SocketAddr::from(([127, 0, 0, 1], 40000)),
            clock,
            auto_sign: true,
            sign_time: None,
            sign_nonce: None,
        }
    }

    pub fn bearer(mut self, token: &str) -> Self {
        self.token = Some(token.to_string());
        self
    }

    pub fn json(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    pub fn origin(self, origin: &str) -> Self {
        self.header("origin", origin)
    }

    pub fn host(self, host: &str) -> Self {
        self.header("host", host)
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn ip(mut self, ip: &str) -> Self {
        let parsed: std::net::IpAddr = ip.parse().expect("valid test IP");
        self.ip = SocketAddr::new(parsed, 40000);
        self
    }

    /// Disable automatic MODL-AUTH-V1 signing (for missing/forged signature tests).
    pub fn no_sign(mut self) -> Self {
        self.auto_sign = false;
        self
    }

    pub fn sign_time(mut self, time: i64) -> Self {
        self.sign_time = Some(time);
        self
    }

    pub fn sign_nonce(mut self, nonce: &str) -> Self {
        self.sign_nonce = Some(nonce.to_string());
        self
    }

    pub async fn send(self) -> TestResponse {
        let method_str = self.method.as_str().to_string();
        let mut builder = Request::builder()
            .method(self.method)
            .uri(self.path.as_str());
        for (name, value) in &self.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        if let Some(token) = &self.token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let (body, sign_digest) = match &self.body {
            Some(value) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                let bytes = serde_json::to_vec(value).expect("serialize test body");
                (
                    Body::from(bytes.clone()),
                    modl_server::auth::signature::body_digest(&bytes),
                )
            }
            None => (
                Body::empty(),
                modl_server::auth::signature::body_digest(b""),
            ),
        };
        // Every protected direct API test now speaks the real signed protocol by default.
        if self.auto_sign {
            if let Some(token) = &self.token {
                if self.path.starts_with("/api/") {
                    let (sign_path, sign_query) = self
                        .path
                        .split_once('?')
                        .map_or((self.path.as_str(), ""), |(p, q)| (p, q));
                    let time = self.sign_time.unwrap_or_else(|| self.clock.now_unix());
                    let nonce = self
                        .sign_nonce
                        .clone()
                        .unwrap_or_else(modl_server::auth::signature::new_nonce);
                    let sign = modl_server::auth::signature::expected_signature(
                        token,
                        &method_str,
                        sign_path,
                        sign_query,
                        &sign_digest,
                        time,
                        &nonce,
                    );
                    builder = builder
                        .header("x-modl-time", time.to_string())
                        .header("x-modl-nonce", nonce)
                        .header("x-modl-sign", sign);
                }
            }
        }
        let mut request = builder.body(body).expect("build test request");
        request.extensions_mut().insert(ConnectInfo(self.ip));
        let response = self
            .app
            .clone()
            .oneshot(request)
            .await
            .expect("router is infallible");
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
}
