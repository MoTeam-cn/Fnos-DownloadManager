use axum::http::{header, Method, StatusCode};
use serde_json::json;

use crate::common::*;

#[tokio::test]
async fn setup_flow_and_no_unauthenticated_liveness_endpoint() {
    let app = TestApp::new().await;

    // Fresh install: setup is needed.
    let r = app.get("/api/setup").send().await;
    r.assert_status(StatusCode::OK)
        .assert_no_cookie()
        .assert_no_cors();
    assert_eq!(r.body, json!({ "needsSetup": true }));

    // Login before setup is refused with a clear code (no password oracle).
    let r = app
        .post("/api/auth/login")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::CONFLICT, "setup_required");

    // Weak / whitespace password: 422 validation_error with field details, admin not created.
    let r = app
        .post("/api/setup")
        .json(json!({ "password": "short" }))
        .send()
        .await;
    r.assert_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error")
        .assert_no_cors();
    assert!(r.body["error"]["fields"]["password"].is_string());
    let r = app
        .post("/api/setup")
        .json(json!({ "password": "        " }))
        .send()
        .await;
    r.assert_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error");
    let r = app.post("/api/setup").json(json!({})).send().await;
    r.assert_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error");
    let r = app.get("/api/setup").send().await;
    assert_eq!(r.body["needsSetup"], true);

    // Valid setup succeeds exactly once; no cookie is set.
    let r = app
        .post("/api/setup")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::CREATED)
        .assert_no_cookie()
        .assert_no_cors();
    assert_eq!(r.body, json!({ "ok": true }));
    let r = app.get("/api/setup").send().await;
    assert_eq!(r.body, json!({ "needsSetup": false }));
    // A second setup (even with a different password) is rejected and does not change the hash.
    let r = app
        .post("/api/setup")
        .json(json!({ "password": "another very long password" }))
        .send()
        .await;
    r.assert_error(StatusCode::CONFLICT, "setup_already_completed");
    let r = app.get("/api/setup").send().await;
    assert_eq!(r.body, json!({ "needsSetup": false }));
    let admin_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admins")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(admin_count, 1);

    // No unauthenticated liveness / health endpoint exists anywhere.
    for path in [
        "/healthz",
        "/health",
        "/api/healthz",
        "/api/health",
        "/api/livez",
        "/api/readyz",
        "/api/ping",
        "/api/status",
    ] {
        let r = app.get(path).send().await;
        r.assert_status(StatusCode::NOT_FOUND).assert_no_cookie();
        assert_eq!(r.error_code(), "not_found", "path {path} must not exist");
    }

    // Without a Bearer token every protected route is 401 invalid_token, never 200.
    for path in ["/api/auth/me", "/api/system"] {
        let r = app.get(path).send().await;
        r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
        let www = r
            .headers
            .get(header::WWW_AUTHENTICATE)
            .expect("WWW-Authenticate on 401")
            .to_str()
            .unwrap();
        assert!(
            www.starts_with("Bearer "),
            "unexpected WWW-Authenticate: {www}"
        );
    }

    // Wrong methods and unknown routes return the unified JSON error envelope.
    let r = app.post("/api/system").json(json!({})).send().await;
    r.assert_error(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed");
    let r = app.delete("/api/setup").send().await;
    r.assert_error(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed");
    let r = app.get("/api/does-not-exist").send().await;
    r.assert_error(StatusCode::NOT_FOUND, "not_found");
}

#[tokio::test]
async fn protected_endpoints_require_bearer_and_keep_unified_errors() {
    let app = TestApp::new().await;
    app.setup(PASSWORD).await;

    let cases: [(&str, &str); 5] = [
        ("GET", "/api/auth/me"),
        ("POST", "/api/auth/logout"),
        ("POST", "/api/auth/logout-all"),
        ("POST", "/api/auth/password"),
        ("GET", "/api/system"),
    ];
    for (method, path) in cases {
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let mut builder = app.req(method, path);
        if path.ends_with("/password") {
            builder = builder.json(json!({ "current_password": "x", "new_password": "yyyyyyyyy" }));
        }
        let r = builder.send().await;
        r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    }
}

#[tokio::test]
async fn concurrent_setup_creates_exactly_one_admin() {
    let app = TestApp::new().await;
    let (a, b) = tokio::join!(
        app.post("/api/setup")
            .json(json!({ "password": PASSWORD }))
            .send(),
        app.post("/api/setup")
            .json(json!({ "password": "another long password" }))
            .send(),
    );
    let mut statuses = vec![a.status.as_u16(), b.status.as_u16()];
    statuses.sort_unstable();
    assert_eq!(
        statuses,
        vec![201, 409],
        "a={} {}, b={} {}",
        a.status,
        a.text,
        b.status,
        b.text
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admins")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let r = app.get("/api/setup").send().await;
    assert_eq!(r.body["needsSetup"], false);
    // Only the winning password works.
    let winner_password = if a.status == StatusCode::CREATED {
        PASSWORD
    } else {
        "another long password"
    };
    app.login(winner_password).await;
}
