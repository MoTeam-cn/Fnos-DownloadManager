use axum::http::StatusCode;
use modl_server::auth::TokenResponse;
use serde_json::json;

use crate::common::*;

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
