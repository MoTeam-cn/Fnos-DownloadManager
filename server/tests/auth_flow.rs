mod common;

use axum::http::{header, Method, StatusCode};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use common::*;
use modl_server::auth::jwt::sha256;
use modl_server::auth::limiter::LoginLimitConfig;
use modl_server::auth::TokenResponse;
use modl_server::clock::parse_rfc3339;
use serde_json::json;

type RefreshRow = (String, Vec<u8>, Option<String>, Option<String>);

fn find_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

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
async fn login_me_system_and_zero_cookie() {
    let app = TestApp::new().await;
    app.setup(PASSWORD).await;

    // Wrong password: 401 invalid_credentials, no cookie, no password detail leak.
    let r = app
        .post("/api/auth/login")
        .json(json!({ "password": "wrong password" }))
        .send()
        .await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_credentials")
        .assert_no_cors();
    assert!(!r.text.to_ascii_lowercase().contains("argon"));
    let r = app.post("/api/auth/login").json(json!({})).send().await;
    r.assert_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error");

    let tokens = app.login(PASSWORD).await;
    let now = app.clock.now_unix();

    // Login response shape: exactly the four designed snake_case fields.
    assert_eq!(tokens.access_token.split('.').count(), 3);
    assert!(!tokens.access_token.is_empty());
    assert!(!tokens.refresh_token.is_empty());
    assert_eq!(
        tokens.refresh_token.len(),
        43,
        "32 CSPRNG bytes base64url = 43 chars"
    );
    assert_eq!(parse_rfc3339(&tokens.access_expires_at), Some(now + 900));
    assert_eq!(
        parse_rfc3339(&tokens.refresh_expires_at),
        Some(now + 30 * 24 * 3600)
    );

    // GET /api/auth/me
    let r = app.me(&tokens.access_token).send().await;
    r.assert_status(StatusCode::OK)
        .assert_no_cookie()
        .assert_no_cors();
    assert_eq!(r.body["id"], 1);
    assert_eq!(r.body["username"], "admin");
    assert_eq!(r.body["role"], "admin");
    assert_eq!(r.body["auth_version"], 1);
    assert!(r.body["session_id"].as_str().unwrap().len() >= 20);
    assert_eq!(
        parse_rfc3339(r.body["session_expires_at"].as_str().unwrap()),
        Some(now + 30 * 24 * 3600)
    );
    assert_eq!(
        parse_rfc3339(r.body["created_at"].as_str().unwrap()),
        Some(now)
    );
    let me_session_id = r.body["session_id"].as_str().unwrap().to_string();

    // GET /api/system (only reachable with the Bearer token)
    let r = app
        .get("/api/system")
        .bearer(&tokens.access_token)
        .send()
        .await;
    r.assert_status(StatusCode::OK)
        .assert_no_cookie()
        .assert_no_cors();
    assert_eq!(r.body["name"], "modl");
    assert_eq!(r.body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        r.body["build"]["profile"],
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    // Build metadata captured by server/build.rs: sha/date/target (no exact hash assertions).
    let build = r.body["build"].as_object().expect("build object");
    let sha = build["sha"].as_str().expect("build.sha string");
    assert!(!sha.is_empty(), "build.sha must not be empty");
    assert!(
        sha == "unknown"
            || ((7..=40).contains(&sha.len()) && sha.chars().all(|ch| ch.is_ascii_hexdigit())),
        "unexpected build.sha {sha:?}"
    );
    if std::path::Path::new("../.git").exists() || std::path::Path::new(".git").exists() {
        assert_ne!(
            sha, "unknown",
            "local git checkout should yield a real build.sha"
        );
    }
    let date = build["date"].as_str().expect("build.date string");
    assert!(
        parse_rfc3339(date).is_some(),
        "build.date must be RFC3339 parseable: {date:?}"
    );
    let target = build["target"].as_str().expect("build.target string");
    assert!(!target.is_empty(), "build.target must not be empty");
    assert_ne!(target, "unknown", "Cargo TARGET must be present");
    assert_eq!(build["os"], std::env::consts::OS);
    assert_eq!(build["arch"], std::env::consts::ARCH);
    assert_eq!(r.body["engine"]["name"], "aria2");
    assert!(
        r.body["engine"]["version"].is_null(),
        "aria2 is not integrated yet"
    );
    assert_eq!(r.body["engine"]["available"], false);
    assert_eq!(r.body["engine"]["status"], "not_configured");
    assert_eq!(
        parse_rfc3339(r.body["started_at"].as_str().unwrap()),
        Some(now)
    );
    assert_eq!(r.body["uptime_seconds"], 0);

    // Advancing the clock is reflected in uptime.
    app.clock.advance(42);
    let r = app
        .get("/api/system")
        .bearer(&tokens.access_token)
        .send()
        .await;
    r.assert_status(StatusCode::OK);
    assert_eq!(r.body["uptime_seconds"], 42);

    // The session id in the JWT is the auth_sessions.sid from /api/auth/me.
    let sid = app.latest_sid().await;
    assert_eq!(sid, me_session_id);
    let session_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM auth_sessions")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(session_count, 1);
    let token_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM refresh_tokens")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(token_count, 1);
}

#[tokio::test]
async fn access_jwt_has_exact_design_claims_and_hs256_header() {
    let app = TestApp::new().await;
    let tokens = app.setup_and_login().await;
    let now = app.clock.now_unix();
    let me = app.me(&tokens.access_token).send().await;
    let sid = me.body["session_id"].as_str().unwrap().to_string();

    let parts: Vec<&str> = tokens.access_token.split('.').collect();
    assert_eq!(parts.len(), 3);
    let header = decode_jwt_part(parts[0]);
    assert_eq!(header["alg"], "HS256");
    assert_eq!(header["typ"], "JWT");

    let payload = decode_jwt_part(parts[1]);
    let object = payload.as_object().expect("claims object");
    assert_eq!(
        object.len(),
        10,
        "exactly the designed claim set, nothing else: {payload}"
    );
    for key in [
        "iss", "aud", "sub", "role", "sid", "av", "iat", "nbf", "exp", "jti",
    ] {
        assert!(object.contains_key(key), "missing claim {key}");
    }
    for forbidden in ["password", "username", "email", "secret", "refresh_token"] {
        assert!(
            !object.contains_key(forbidden),
            "claim {forbidden} must not be present"
        );
    }
    assert_eq!(payload["iss"], "modl");
    assert_eq!(payload["aud"], "modl-api");
    assert_eq!(payload["sub"], "admin");
    assert_eq!(payload["role"], "admin");
    assert_eq!(payload["sid"], sid);
    assert_eq!(payload["av"], 1);
    assert_eq!(payload["iat"], now);
    assert_eq!(payload["nbf"], now);
    assert_eq!(payload["exp"], now + 900);
    assert_eq!(
        payload["exp"].as_i64().unwrap() - payload["iat"].as_i64().unwrap(),
        15 * 60
    );
    let jti = payload["jti"].as_str().unwrap();
    assert!(
        jti.len() >= 16,
        "jti should be a CSPRNG identifier, got {jti:?}"
    );

    // Two logins mint different sids, jti and refresh tokens.
    let other = app.login(PASSWORD).await;
    let other_payload = decode_jwt_part(other.access_token.split('.').nth(1).unwrap());
    assert_ne!(other_payload["jti"], payload["jti"]);
    assert_ne!(other_payload["sid"], payload["sid"]);
    assert_ne!(other.refresh_token, tokens.refresh_token);
}

#[tokio::test]
async fn invalid_access_tokens_are_rejected_with_invalid_token() {
    let app = TestApp::new().await;
    let tokens = app.setup_and_login().await;
    let sid = app.latest_sid().await;
    let secret = app.signing_secret();
    let now = app.clock.now_unix();

    // 1. Missing header.
    let r = app.get("/api/auth/me").send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    // 2. Other schemes and garbage.
    for value in [
        "Basic dXNlcjpwYXNz",
        "Bearer",
        "Bearer ",
        "Token abc",
        "Bearer not-a-jwt",
        "Bearer a.b.c",
        "Bearer ..",
        "Bearer eyJhbGciOiJIUzI1NiJ9.e30.",
    ] {
        let r = app
            .get("/api/auth/me")
            .header("authorization", value)
            .send()
            .await;
        r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    }

    // 3. Valid structure, signed with a different key.
    let foreign = sign_claims(&[42u8; 32], &claim_set(&app, &sid, json!({})));
    let r = app.me(&foreign).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");

    // 4. Signed with the real key but the wrong issuer / audience / role / subject.
    for overrides in [
        json!({ "iss": "evil" }),
        json!({ "aud": "other-api" }),
        json!({ "role": "guest" }),
        json!({ "sub": "root" }),
        json!({ "av": 99 }),
        json!({ "jti": null }),
        json!({ "exp": null }),
        json!({ "nbf": null }),
        json!({ "iat": null }),
    ] {
        let forged = sign_claims(&secret, &claim_set(&app, &sid, overrides.clone()));
        let r = app.me(&forged).send().await;
        assert_eq!(
            r.status,
            StatusCode::UNAUTHORIZED,
            "overrides {overrides} should be rejected; body {}",
            r.text
        );
        assert_eq!(r.error_code(), "invalid_token", "overrides {overrides}");
    }

    // 5. alg=none is rejected even with an otherwise perfect payload.
    let header_b64 = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
    let payload_b64 =
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claim_set(&app, &sid, json!({}))).unwrap());
    let none_token = format!("{header_b64}.{payload_b64}.");
    let r = app.me(&none_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");

    // 6. Tampered payload with the original signature.
    let parts: Vec<&str> = tokens.access_token.split('.').collect();
    let mut tampered_payload: serde_json::Value = decode_jwt_part(parts[1]);
    tampered_payload["av"] = json!(2);
    let tampered_payload_b64 =
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&tampered_payload).unwrap());
    let tampered = format!("{}.{}.{}", parts[0], tampered_payload_b64, parts[2]);
    let r = app.me(&tampered).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");

    // 7. Correctly signed token whose exp is in the past -> token_expired (not invalid_token).
    let expired = sign_claims(
        &secret,
        &claim_set(
            &app,
            &sid,
            json!({ "iat": now - 1000, "nbf": now - 1000, "exp": now - 1 }),
        ),
    );
    let r = app.me(&expired).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "token_expired");

    // The genuine token still works; none of the forged attempts revoked the session.
    app.me(&tokens.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);
}

#[tokio::test]
async fn refresh_rotation_and_reuse_revokes_session() {
    let app = TestApp::new().await;
    let t1 = app.setup_and_login().await;

    // Unknown / empty refresh tokens never mint tokens and never set cookies.
    let r = app.refresh("this-token-was-never-issued").send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token")
        .assert_no_cookie();
    let r = app.post("/api/auth/refresh").json(json!({})).send().await;
    r.assert_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error");

    // Rotate: old refresh is single-use, response is a fresh token pair.
    let r = app.refresh(&t1.refresh_token).send().await;
    r.assert_status(StatusCode::OK)
        .assert_no_cookie()
        .assert_no_cors();
    let t2: TokenResponse = serde_json::from_value(r.body.clone()).unwrap();
    assert_ne!(t2.refresh_token, t1.refresh_token);
    assert_ne!(t2.access_token, t1.access_token);
    assert_eq!(t2.access_expires_at, t1.access_expires_at);
    assert_eq!(t2.refresh_expires_at, t1.refresh_expires_at);

    // Rotation does not invalidate access tokens that are still within their 15 minutes.
    app.me(&t1.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);
    app.me(&t2.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Replaying the already-used refresh token revokes the whole auth session.
    let r = app.refresh(&t1.refresh_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    assert!(
        r.error_message().to_ascii_lowercase().contains("reuse"),
        "reuse should be named in the error message: {}",
        r.error_message()
    );

    // The rotated token, and both access tokens bound to that sid, are now dead.
    let r = app.refresh(&t2.refresh_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    let r = app.me(&t1.access_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    let r = app.me(&t2.access_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");

    // Other sessions are unaffected: a fresh login works and can rotate normally.
    let t3 = app.login(PASSWORD).await;
    app.me(&t3.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);
    let r = app.refresh(&t3.refresh_token).send().await;
    r.assert_status(StatusCode::OK);
}

#[tokio::test]
async fn refresh_chain_of_three_and_reuse_of_intermediate_token_revokes_session() {
    let app = TestApp::new().await;
    let t1 = app.setup_and_login().await;

    let t2: TokenResponse =
        serde_json::from_value(app.refresh(&t1.refresh_token).send().await.body).unwrap();
    let t3: TokenResponse =
        serde_json::from_value(app.refresh(&t2.refresh_token).send().await.body).unwrap();
    app.me(&t3.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Replaying the middle token (already used) kills the session that t3 belongs to.
    let r = app.refresh(&t2.refresh_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    app.refresh(&t3.refresh_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    app.me(&t3.access_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
}

#[tokio::test]
async fn logout_revokes_current_session_only() {
    let app = TestApp::new().await;
    app.setup(PASSWORD).await;
    let t1 = app.login(PASSWORD).await;
    let t2 = app.login(PASSWORD).await;

    // Logout without a Bearer token is 401 invalid_token.
    let r = app.post("/api/auth/logout").send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");

    let r = app
        .post("/api/auth/logout")
        .bearer(&t1.access_token)
        .send()
        .await;
    r.assert_status(StatusCode::OK).assert_no_cookie();
    assert_eq!(r.body, json!({ "ok": true }));

    // Session 1 is gone: its access token and refresh token (all of them) are dead.
    app.me(&t1.access_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    app.refresh(&t1.refresh_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    // Calling logout again with the revoked token is a 401, not a crash.
    app.post("/api/auth/logout")
        .bearer(&t1.access_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");

    // Session 2 keeps working and can still rotate.
    app.me(&t2.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);
    let r = app.refresh(&t2.refresh_token).send().await;
    r.assert_status(StatusCode::OK);
    let t2b: TokenResponse = serde_json::from_value(r.body).unwrap();
    app.me(&t2b.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);
    app.me(&t1.access_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
}

#[tokio::test]
async fn logout_all_revokes_every_session_and_bumps_auth_version() {
    let app = TestApp::new().await;
    app.setup(PASSWORD).await;
    let t1 = app.login(PASSWORD).await;
    let t2 = app.login(PASSWORD).await;

    let r = app
        .post("/api/auth/logout-all")
        .bearer(&t1.access_token)
        .send()
        .await;
    r.assert_status(StatusCode::OK).assert_no_cookie();
    assert_eq!(r.body["ok"], true);
    assert_eq!(r.body["revoked_sessions"], 2);

    // Every access and refresh token from before is invalid immediately.
    for token in [&t1.access_token, &t2.access_token] {
        app.me(token)
            .send()
            .await
            .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
        app.get("/api/system")
            .bearer(token)
            .send()
            .await
            .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    }
    for token in [&t1.refresh_token, &t2.refresh_token] {
        app.refresh(token)
            .send()
            .await
            .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    }

    // The admin can log in again; the new JWT carries auth_version 2.
    let t3 = app.login(PASSWORD).await;
    let me = app.me(&t3.access_token).send().await;
    me.assert_status(StatusCode::OK);
    assert_eq!(me.body["auth_version"], 2);
    let payload = decode_jwt_part(t3.access_token.split('.').nth(1).unwrap());
    assert_eq!(payload["av"], 2);
}

#[tokio::test]
async fn password_change_invalidates_old_access_and_refresh() {
    let app = TestApp::new().await;
    let t1 = app.setup_and_login().await;

    // Wrong current password: 403 invalid_current_password; old access token stays valid.
    let r = app
        .post("/api/auth/password")
        .bearer(&t1.access_token)
        .json(json!({ "current_password": "wrong current", "new_password": NEW_PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "invalid_current_password")
        .assert_no_cookie();
    app.me(&t1.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);

    // New password policy violations: 422 validation_error with field details.
    let r = app
        .post("/api/auth/password")
        .bearer(&t1.access_token)
        .json(json!({ "current_password": PASSWORD, "new_password": "short" }))
        .send()
        .await;
    r.assert_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error");
    assert!(r.body["error"]["fields"]["new_password"].is_string());
    let r = app
        .post("/api/auth/password")
        .bearer(&t1.access_token)
        .json(json!({ "new_password": NEW_PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error");
    assert!(r.body["error"]["fields"]["current_password"].is_string());

    // Successful password change.
    let r = app
        .post("/api/auth/password")
        .bearer(&t1.access_token)
        .json(json!({ "current_password": PASSWORD, "new_password": NEW_PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK).assert_no_cookie();
    assert_eq!(r.body, json!({ "ok": true }));

    // The access token used to make the change, and every old refresh token, are now invalid.
    app.me(&t1.access_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    app.get("/api/system")
        .bearer(&t1.access_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    app.refresh(&t1.refresh_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");

    // Old password no longer works; the new one does.
    let r = app
        .post("/api/auth/login")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_credentials");
    let t2 = app.login(NEW_PASSWORD).await;
    let me = app.me(&t2.access_token).send().await;
    me.assert_status(StatusCode::OK);
    assert_eq!(me.body["auth_version"], 2);
    let payload = decode_jwt_part(t2.access_token.split('.').nth(1).unwrap());
    assert_eq!(payload["av"], 2);

    // Database: new Argon2id hash, auth_version bumped, every old session revoked.
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM admins WHERE id = 1")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(hash.starts_with("$argon2id$"));
    assert!(!hash.contains(PASSWORD) && !hash.contains(NEW_PASSWORD));
    let version: i64 = sqlx::query_scalar("SELECT auth_version FROM admins WHERE id = 1")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(version, 2);
    let active_sessions: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM auth_sessions WHERE revoked_at IS NULL")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        active_sessions, 1,
        "only the fresh post-change login session is active"
    );
}

#[tokio::test]
async fn expired_access_token_returns_token_expired() {
    let app = TestApp::new().await;
    let t1 = app.setup_and_login().await;

    app.clock.advance(899);
    app.me(&t1.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);

    app.clock.advance(1); // now == exp exactly: expired
    let r = app.me(&t1.access_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "token_expired");
    let www = r
        .headers
        .get(header::WWW_AUTHENTICATE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        www.contains("invalid_token"),
        "RFC 6750 says expired tokens use error=invalid_token: {www}"
    );
    assert_eq!(r.headers.get(header::CACHE_CONTROL).unwrap(), "no-store");

    // The session is still alive (30 days), so refresh mints a new usable access token.
    let r = app.refresh(&t1.refresh_token).send().await;
    r.assert_status(StatusCode::OK).assert_no_cookie();
    let t2: TokenResponse = serde_json::from_value(r.body).unwrap();
    assert_eq!(
        parse_rfc3339(&t2.access_expires_at),
        Some(app.clock.now_unix() + 900)
    );
    app.me(&t2.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);

    // 15 minutes after the refresh it expires again; refresh still works while the session lasts.
    app.clock.advance(900);
    app.me(&t2.access_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "token_expired");
    let r = app.refresh(&t2.refresh_token).send().await;
    r.assert_status(StatusCode::OK);
}

#[tokio::test]
async fn expired_refresh_token_returns_token_expired() {
    let app = TestApp::new().await;
    let t1 = app.setup_and_login().await;
    let ttl = app.state.config.refresh_ttl_seconds;

    // One second before the 30-day boundary the refresh token still works and slides forward.
    app.clock.advance(ttl - 1);
    let r = app.refresh(&t1.refresh_token).send().await;
    r.assert_status(StatusCode::OK);
    let t2: TokenResponse = serde_json::from_value(r.body).unwrap();
    assert_eq!(
        parse_rfc3339(&t2.refresh_expires_at),
        Some(app.clock.now_unix() + ttl),
        "rotation issues a fresh 30-day refresh token"
    );

    // At the expiry instant the refresh token is dead; so is the access token.
    app.clock.advance(ttl);
    let r = app.refresh(&t2.refresh_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "token_expired");
    assert!(r.error_message().to_ascii_lowercase().contains("expired"));
    let r = app.me(&t2.access_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "token_expired");

    // Expired refresh tokens cannot be used to resurrect anything.
    let r = app.refresh(&t1.refresh_token).send().await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        r.error_code(),
        "invalid_token",
        "t1 was already used; replayed -> invalid_token"
    );
}

#[tokio::test]
async fn auth_version_bump_invalidates_access_even_with_active_session() {
    let app = TestApp::new().await;
    let t = app.setup_and_login().await;
    app.me(&t.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Simulate a version bump alone (password change/logout-all also revoke sessions in the same tx).
    sqlx::query("UPDATE admins SET auth_version = auth_version + 1 WHERE id = 1")
        .execute(&app.state.db)
        .await
        .unwrap();

    // The session row itself is still active: the rejection is caused by the av claim check.
    let revoked_at: Option<String> =
        sqlx::query_scalar("SELECT revoked_at FROM auth_sessions ORDER BY rowid DESC LIMIT 1")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(revoked_at.is_none());
    let r = app.me(&t.access_token).send().await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");

    // A fresh login gets av=2 and works.
    let t2 = app.login(PASSWORD).await;
    let payload = decode_jwt_part(t2.access_token.split('.').nth(1).unwrap());
    assert_eq!(payload["av"], 2);
    app.me(&t2.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);
}

#[tokio::test]
async fn secrets_are_hashed_and_never_stored_plaintext() {
    let app = TestApp::new().await;
    app.setup(PASSWORD).await;
    let t = app.login(PASSWORD).await;

    // Admin password: Argon2id PHC string only.
    let password_hash: String = sqlx::query_scalar("SELECT password_hash FROM admins WHERE id = 1")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(
        password_hash.starts_with("$argon2id$"),
        "unexpected hash: {password_hash}"
    );
    assert!(!password_hash.contains(PASSWORD));

    // Refresh token: only SHA-256 stored, as a 32-byte BLOB.
    let rows: Vec<RefreshRow> = sqlx::query_as(
        "SELECT id, token_hash, used_at, replaced_by FROM refresh_tokens ORDER BY rowid",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.len(), 32);
    assert_eq!(rows[0].1, sha256(t.refresh_token.as_bytes()).to_vec());
    assert!(rows[0].2.is_none() && rows[0].3.is_none());

    // No plaintext refresh token, admin password or JWT signing key in the DB/WAL bytes.
    let mut data = std::fs::read(&app.state.config.db_path).unwrap();
    for suffix in ["-wal", "-shm"] {
        if let Ok(more) = std::fs::read(format!("{}{}", app.state.config.db_path.display(), suffix))
        {
            data.extend_from_slice(&more);
        }
    }
    assert!(
        !find_bytes(&data, t.refresh_token.as_bytes()),
        "refresh token plaintext must not be stored"
    );
    assert!(
        !find_bytes(&data, PASSWORD.as_bytes()),
        "admin password plaintext must not be stored"
    );
    assert!(
        !find_bytes(&data, &app.signing_secret()),
        "JWT signing key must not be stored in the DB"
    );
    assert!(
        !find_bytes(&data, t.access_token.as_bytes()),
        "access JWT must not be stored"
    );
    // The signing key lives in its own 32-byte file.
    let key_bytes = std::fs::read(&app.state.config.jwt_key_path).unwrap();
    assert_eq!(key_bytes.len(), 32);
    assert_eq!(key_bytes, app.signing_secret().to_vec());

    // After rotation: old row is marked used with replaced_by, new row carries the new hash.
    let r = app.refresh(&t.refresh_token).send().await;
    r.assert_status(StatusCode::OK);
    let t2: TokenResponse = serde_json::from_value(r.body).unwrap();
    let rows: Vec<RefreshRow> = sqlx::query_as(
        "SELECT id, token_hash, used_at, replaced_by FROM refresh_tokens ORDER BY rowid",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].2.is_some(), "old refresh token must carry used_at");
    assert_eq!(
        rows[0].3.as_deref(),
        Some(rows[1].0.as_str()),
        "old row points at its replacement"
    );
    assert!(rows[1].2.is_none());
    assert_eq!(rows[1].1, sha256(t2.refresh_token.as_bytes()).to_vec());

    // The stored hash lookup works; the plaintext token never matches token_hash.
    let plaintext_matches: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM refresh_tokens WHERE token_hash = ?")
            .bind(t2.refresh_token.as_bytes())
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(plaintext_matches, 0);
}

#[tokio::test]
async fn login_rate_limit_exponential_backoff() {
    let app = TestApp::new_with(|cfg| {
        cfg.login_limit = LoginLimitConfig {
            free_attempts: 3,
            base_delay_seconds: 1,
            max_delay_seconds: 4,
            entry_ttl_seconds: 3600,
        };
    })
    .await;
    app.setup(PASSWORD).await;
    let attacker = "203.0.113.7";

    // Three wrong passwords are free (401 invalid_credentials).
    for _ in 0..3 {
        let r = app
            .post("/api/auth/login")
            .ip(attacker)
            .json(json!({ "password": "definitely wrong" }))
            .send()
            .await;
        r.assert_error(StatusCode::UNAUTHORIZED, "invalid_credentials");
    }

    // Fourth attempt: 429 rate_limited with Retry-After: 1, even if the password is correct.
    let r = app
        .post("/api/auth/login")
        .ip(attacker)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::TOO_MANY_REQUESTS, "rate_limited")
        .assert_no_cookie();
    assert_eq!(r.headers.get(header::RETRY_AFTER).unwrap(), "1");

    // Other IPs are unaffected.
    let r = app
        .post("/api/auth/login")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // After 1s another wrong password is allowed, then backoff doubles to 2s.
    app.clock.advance(1);
    let r = app
        .post("/api/auth/login")
        .ip(attacker)
        .json(json!({ "password": "still wrong" }))
        .send()
        .await;
    r.assert_error(StatusCode::UNAUTHORIZED, "invalid_credentials");
    let r = app
        .post("/api/auth/login")
        .ip(attacker)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    assert_eq!(r.headers.get(header::RETRY_AFTER).unwrap(), "2");

    // After the 2s window the correct password logs in and resets the counter.
    app.clock.advance(2);
    let r = app
        .post("/api/auth/login")
        .ip(attacker)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);
    let r = app
        .post("/api/auth/login")
        .ip(attacker)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);
}

#[tokio::test]
async fn origin_guard_blocks_cross_origin_writes_without_cors() {
    let app = TestApp::new().await;
    let evil = "http://evil.example";
    let host = "127.0.0.1:16800";
    let same = "http://127.0.0.1:16800";

    // Cross-origin setup is refused and creates nothing.
    let r = app
        .post("/api/setup")
        .origin(evil)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin")
        .assert_no_cors();
    let r = app.get("/api/setup").send().await;
    assert_eq!(r.body["needsSetup"], true);

    // Reads are not Origin-gated (browsers still cannot send Bearer cross-origin without CORS).
    let r = app.get("/api/setup").origin(evil).host(host).send().await;
    r.assert_status(StatusCode::OK).assert_no_cors();

    // Same-origin setup and login work.
    let r = app
        .post("/api/setup")
        .origin(same)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::CREATED);
    let r = app
        .post("/api/auth/login")
        .origin(evil)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");
    let r = app
        .post("/api/auth/login")
        .origin(same)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);
    let t: TokenResponse = serde_json::from_value(r.body).unwrap();

    // A protected write with a valid Bearer token is still refused cross-origin; the token survives.
    let r = app
        .post("/api/auth/logout")
        .bearer(&t.access_token)
        .origin(evil)
        .host(host)
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");
    app.me(&t.access_token)
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Same-origin logout succeeds.
    let r = app
        .post("/api/auth/logout")
        .bearer(&t.access_token)
        .origin(same)
        .host(host)
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // "null" Origin is never treated as same-origin.
    let r = app
        .post("/api/auth/login")
        .origin("null")
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");

    // OPTIONS preflight is not answered and no CORS headers are emitted.
    let r = app
        .req(Method::OPTIONS, "/api/auth/login")
        .origin(evil)
        .host(host)
        .header("access-control-request-method", "POST")
        .header(
            "access-control-request-headers",
            "authorization,content-type",
        )
        .send()
        .await;
    assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED);
    r.assert_no_cors();
    assert!(!r.headers.contains_key("access-control-allow-methods"));
    assert!(!r.headers.contains_key("access-control-allow-headers"));
}

#[tokio::test]
async fn configured_allowed_origins_are_accepted_for_writes() {
    let app = TestApp::new_with(|cfg| {
        cfg.allowed_origins = vec!["http://localhost:5173".to_string()];
    })
    .await;
    let dev_origin = "http://localhost:5173";
    let host = "127.0.0.1:16800";

    let r = app
        .post("/api/setup")
        .origin(dev_origin)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::CREATED);
    let r = app
        .post("/api/auth/login")
        .origin(dev_origin)
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // A different origin is still refused.
    let r = app
        .post("/api/auth/login")
        .origin("http://localhost:5174")
        .host(host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");
}

#[tokio::test]
async fn fnos_gateway_origin_mismatch_accepts_only_trusted_proofs() {
    let app = TestApp::new().await;
    let external = "https://demo.app.5ddd.com:37773";
    let relay_host = "localhost";

    // FN Connect 中继实测形态：Host 被改写成 localhost，Origin 还是外网入口域名。
    // 浏览器自己标记 Sec-Fetch-Site: same-origin 时，写请求不再被当成跨站。
    let r = app
        .post("/api/setup")
        .origin(external)
        .host(relay_host)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::CREATED).assert_no_cors();

    // 飞牛统一网关形态：Host 是局域网 IP，Origin 是外网域名，网关注入 X-Trim-Userid。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host("192.168.1.50:16800")
        .header("x-trim-userid", "1000")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // 常见反代：X-Forwarded-Host（可逗号列表）中任一项与 Origin 的 host:port 一致即可。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host("127.0.0.1:16800")
        .header(
            "x-forwarded-host",
            "example.invalid, demo.app.5ddd.com:37773",
        )
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_status(StatusCode::OK);

    // 跨站页面发来的请求带 Sec-Fetch-Site: cross-site，仍然拒绝。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host(relay_host)
        .header("sec-fetch-site", "cross-site")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");

    // 既不同源、也没有任何网关同源证明时，继续按原来的严格规则拒绝。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host(relay_host)
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");

    // 空 X-Trim-Userid 不算网关证明。
    let r = app
        .post("/api/auth/login")
        .origin(external)
        .host("192.168.1.50:16800")
        .header("x-trim-userid", "   ")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");

    // Origin: null 即使带 same-origin 也不豁免。
    let r = app
        .post("/api/auth/login")
        .origin("null")
        .host(relay_host)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    r.assert_error(StatusCode::FORBIDDEN, "forbidden_origin");
}

#[tokio::test]
async fn concurrent_refresh_has_one_winner_and_revokes_the_session() {
    let app = TestApp::new().await;
    let t = app.setup_and_login().await;

    let (a, b) = tokio::join!(
        app.refresh(&t.refresh_token).send(),
        app.refresh(&t.refresh_token).send()
    );
    assert_eq!(
        [a.status, b.status]
            .iter()
            .filter(|s| **s == StatusCode::OK)
            .count(),
        1,
        "exactly one concurrent refresh may succeed: a={} {}, b={} {}",
        a.status,
        a.text,
        b.status,
        b.text
    );
    let winner = if a.status == StatusCode::OK { &a } else { &b };
    let loser = if a.status == StatusCode::OK { &b } else { &a };
    loser.assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    let wt: TokenResponse = serde_json::from_value(winner.body.clone()).unwrap();

    // Losing the race is treated as reuse: the session is revoked, so even the winner's new token is dead.
    app.refresh(&wt.refresh_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
    app.me(&wt.access_token)
        .send()
        .await
        .assert_error(StatusCode::UNAUTHORIZED, "invalid_token");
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
