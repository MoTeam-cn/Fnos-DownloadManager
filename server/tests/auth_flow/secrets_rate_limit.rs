use axum::http::{header, StatusCode};
use modl_server::auth::jwt::sha256;
use modl_server::auth::limiter::LoginLimitConfig;
use modl_server::auth::TokenResponse;
use serde_json::json;

use crate::common::*;

type RefreshRow = (String, Vec<u8>, Option<String>, Option<String>);

fn find_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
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
