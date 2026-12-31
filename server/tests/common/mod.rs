#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use modl_server::auth::TokenResponse;
use modl_server::clock::ManualClock;
use modl_server::{build_router, AppConfig, AppState};
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

pub const PASSWORD: &str = "correct horse battery staple";
pub const NEW_PASSWORD: &str = "a new correct horse battery";

/// One isolated server instance: temp data dir, real SQLite file, manual clock, full router.
pub struct TestApp {
    pub state: AppState,
    pub clock: Arc<ManualClock>,
    pub app: Router,
    _dir: TempDir,
}

pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
    pub text: String,
    /// Raw response bytes (needed for binary downloads such as the diagnostics ZIP).
    pub bytes: Vec<u8>,
    /// The full `{ errno, data, msg, time }` envelope when this was a protected direct API call.
    pub envelope: Option<Value>,
}

impl TestResponse {
    pub fn error_code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or("")
    }

    pub fn error_message(&self) -> &str {
        self.body["error"]["message"].as_str().unwrap_or("")
    }

    /// Every response must be cookie-free (zero-cookie design).
    pub fn assert_no_cookie(&self) -> &Self {
        assert!(
            !self.headers.contains_key(header::SET_COOKIE),
            "response must not set any cookie: {}",
            self.text
        );
        self
    }

    /// `/api/*` must not emit CORS headers.
    pub fn assert_no_cors(&self) -> &Self {
        assert!(
            !self.headers.contains_key("access-control-allow-origin"),
            "no CORS headers allowed"
        );
        assert!(
            !self
                .headers
                .contains_key("access-control-allow-credentials"),
            "no CORS headers allowed"
        );
        self
    }

    pub fn assert_status(&self, expected: StatusCode) -> &Self {
        assert_eq!(
            self.status, expected,
            "unexpected status; body: {}",
            self.text
        );
        self
    }

    pub fn assert_error(&self, expected_status: StatusCode, expected_code: &str) -> &Self {
        self.assert_status(expected_status);
        assert_eq!(
            self.error_code(),
            expected_code,
            "unexpected error code; body: {}",
            self.text
        );
        assert!(
            self.body.get("error").is_some(),
            "error envelope missing: {}",
            self.text
        );
        if self.envelope.is_some() {
            let envelope = self.envelope.as_ref().unwrap();
            assert_eq!(envelope["errno"], expected_status.as_u16());
            assert_eq!(envelope["msg"], self.error_message());
            assert!(
                envelope["time"].as_i64().is_some(),
                "envelope time missing: {}",
                self.text
            );
        }
        assert_no_cookie(self);
        self
    }
}

fn assert_no_cookie(response: &TestResponse) {
    assert!(
        !response.headers.contains_key(header::SET_COOKIE),
        "response must not set any cookie: {}",
        response.text
    );
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_secs() as i64
}

impl TestApp {
    pub async fn new() -> Self {
        Self::new_with(|_| {}).await
    }

    pub async fn new_with(configure: impl FnOnce(&mut AppConfig)) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut config = AppConfig::for_tests(dir.path().to_path_buf());
        configure(&mut config);
        let clock = Arc::new(ManualClock::new(now_unix()));
        let state = AppState::initialize_with_clock(config, clock.clone())
            .await
            .expect("initialize test app");
        let app = build_router(state.clone());
        Self {
            state,
            clock,
            app,
            _dir: dir,
        }
    }

    pub fn req(&self, method: Method, path: &str) -> ReqBuilder {
        ReqBuilder {
            app: self.app.clone(),
            method,
            path: path.to_string(),
            token: None,
            body: None,
            headers: Vec::new(),
            ip: SocketAddr::from(([127, 0, 0, 1], 40000)),
            clock: self.clock.clone(),
            auto_sign: true,
            sign_time: None,
            sign_nonce: None,
        }
    }

    pub fn get(&self, path: &str) -> ReqBuilder {
        self.req(Method::GET, path)
    }

    pub fn post(&self, path: &str) -> ReqBuilder {
        self.req(Method::POST, path)
    }

    pub fn delete(&self, path: &str) -> ReqBuilder {
        self.req(Method::DELETE, path)
    }

    /// Create the admin password and assert it succeeded.
    pub async fn setup(&self, password: &str) {
        let response = self
            .post("/api/setup")
            .json(json!({ "password": password }))
            .send()
            .await;
        assert_eq!(
            response.status,
            StatusCode::CREATED,
            "setup failed: {}",
            response.text
        );
        assert_eq!(response.body["ok"], true);
        response.assert_no_cookie();
    }

    /// Login and return the typed token pair, asserting a 200 and no cookie.
    pub async fn login(&self, password: &str) -> TokenResponse {
        let response = self
            .post("/api/auth/login")
            .json(json!({ "password": password }))
            .send()
            .await;
        assert_eq!(
            response.status,
            StatusCode::OK,
            "login failed: {}",
            response.text
        );
        response.assert_no_cookie();
        response.assert_no_cors();
        serde_json::from_value(response.body.clone()).expect("login response matches TokenResponse")
    }

    pub async fn setup_and_login(&self) -> TokenResponse {
        self.setup(PASSWORD).await;
        self.login(PASSWORD).await
    }

    pub fn me(&self, access_token: &str) -> ReqBuilder {
        self.get("/api/auth/me").bearer(access_token)
    }

    pub fn refresh(&self, refresh_token: &str) -> ReqBuilder {
        self.post("/api/auth/refresh")
            .json(json!({ "refresh_token": refresh_token }))
    }

    /// The raw 32-byte HS256 signing key that this test server generated on disk.
    pub fn signing_secret(&self) -> [u8; 32] {
        let bytes = std::fs::read(&self.state.config.jwt_key_path).expect("read signing key");
        let mut secret = [0u8; 32];
        secret.copy_from_slice(&bytes);
        secret
    }

    /// Current `auth_challenges`-free sid of the newest auth session.
    pub async fn latest_sid(&self) -> String {
        sqlx::query_scalar::<_, String>(
            "SELECT sid FROM auth_sessions ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )
        .fetch_one(&self.state.db)
        .await
        .expect("auth session row")
    }
}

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

/// Protected direct JSON responses are wrapped in `{ errno, data, msg, time }`.  Existing tests
/// assert handler payloads, so expose `data` as `body` and keep the full object in `envelope`.
fn split_envelope(parsed: Value) -> (Value, Option<Value>) {
    let is_envelope = parsed.as_object().is_some_and(|object| {
        object.len() == 4
            && object.contains_key("errno")
            && object.contains_key("data")
            && object.contains_key("msg")
            && object.contains_key("time")
    });
    if is_envelope {
        let data = parsed["data"].clone();
        (data, Some(parsed))
    } else {
        (parsed, None)
    }
}

/// Sign an arbitrary claim set with the server's real HS256 key (for negative tests).
pub fn sign_claims(secret: &[u8; 32], claims: &Value) -> String {
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        claims,
        &jsonwebtoken::EncodingKey::from_secret(secret),
    )
    .expect("sign test claims")
}

/// A structurally valid claim set for negative JWT tests; override fields as needed.
pub fn claim_set(app: &TestApp, sid: &str, overrides: Value) -> Value {
    let now = app.clock.now_unix();
    let mut claims = json!({
        "iss": "modl",
        "aud": "modl-api",
        "sub": "admin",
        "role": "admin",
        "sid": sid,
        "av": 1,
        "iat": now,
        "nbf": now,
        "exp": now + 900,
        "jti": "test-jti"
    });
    for (key, value) in overrides.as_object().expect("overrides object") {
        if value.is_null() {
            claims.as_object_mut().unwrap().remove(key);
        } else {
            claims[key.as_str()] = value.clone();
        }
    }
    claims
}

pub fn decode_jwt_part(part: &str) -> Value {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let bytes = URL_SAFE_NO_PAD
        .decode(part)
        .expect("valid base64url JWT part");
    serde_json::from_slice(&bytes).expect("valid JSON JWT part")
}

pub mod fake_aria2;
pub mod s1;
