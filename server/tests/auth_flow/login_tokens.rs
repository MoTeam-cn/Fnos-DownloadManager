use axum::http::StatusCode;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use modl_server::clock::parse_rfc3339;
use serde_json::json;

use crate::common::*;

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
