//! Isolated server test app plus auth helpers: temp data dir, real SQLite file, manual clock,
//! and the full router.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::{Method, StatusCode};
use axum::Router;
use modl_server::auth::TokenResponse;
use modl_server::clock::ManualClock;
use modl_server::{build_router, AppConfig, AppState};
use serde_json::json;
use tempfile::TempDir;

use super::request::ReqBuilder;

pub const PASSWORD: &str = "correct horse battery staple";
pub const NEW_PASSWORD: &str = "a new correct horse battery";

/// One isolated server instance: temp data dir, real SQLite file, manual clock, full router.
pub struct TestApp {
    pub state: AppState,
    pub clock: Arc<ManualClock>,
    pub app: Router,
    _dir: TempDir,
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
        ReqBuilder::new(self.app.clone(), method, path, self.clock.clone())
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
