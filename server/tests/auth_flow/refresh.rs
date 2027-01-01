use axum::http::{header, StatusCode};
use modl_server::auth::TokenResponse;
use modl_server::clock::parse_rfc3339;
use serde_json::json;

use crate::common::*;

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
