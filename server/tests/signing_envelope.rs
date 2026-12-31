//! Envelope + request-signature contract for protected direct APIs.

mod common;

use axum::http::StatusCode;
use common::{TestApp, PASSWORD};
use modl_server::auth::signature::{body_digest, expected_signature};
use serde_json::json;

#[tokio::test]
async fn protected_direct_responses_use_errno_data_msg_time_envelope() {
    let app = TestApp::new().await;
    let tokens = app.setup_and_login().await;
    let access = tokens.access_token;

    let ok = app.get("/api/system").bearer(&access).send().await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text);
    let envelope = ok
        .envelope
        .as_ref()
        .expect("protected success must be enveloped");
    let object = envelope.as_object().unwrap();
    assert_eq!(object.len(), 4, "exactly errno/data/msg/time: {}", ok.text);
    assert_eq!(envelope["errno"], 0);
    assert_eq!(envelope["msg"], "ok");
    assert!(envelope["time"].as_i64().unwrap() > 0);
    assert_eq!(envelope["data"], ok.body);

    let missing = app
        .get("/api/auth/me")
        .bearer(&access)
        .no_sign()
        .send()
        .await;
    missing.assert_error(StatusCode::UNAUTHORIZED, "missing_signature");
    let env = missing
        .envelope
        .as_ref()
        .expect("protected error must be enveloped");
    assert_eq!(env["errno"], 401);
    assert_eq!(env["msg"], "Request signature headers are required");
    assert_eq!(env["data"]["error"]["code"], "missing_signature");

    // Public endpoints keep their legacy payload and are not signature-gated.
    let login = app
        .post("/api/auth/login")
        .json(json!({ "password": PASSWORD }))
        .send()
        .await;
    assert_eq!(login.status, StatusCode::OK);
    assert!(
        login.envelope.is_none(),
        "public login must not be enveloped: {}",
        login.text
    );
    assert!(login.body["access_token"].is_string());
}

#[tokio::test]
async fn signature_rejects_forgery_expiry_path_tamper_and_nonce_replay() {
    let app = TestApp::new().await;
    let tokens = app.setup_and_login().await;
    let access = tokens.access_token;
    let now = app.clock.now_unix();

    let bad = app
        .get("/api/system")
        .bearer(&access)
        .no_sign()
        .header("x-modl-time", &now.to_string())
        .header("x-modl-nonce", "11111111111111111111111111111111")
        .header("x-modl-sign", &"00".repeat(32))
        .send()
        .await;
    bad.assert_error(StatusCode::UNAUTHORIZED, "invalid_signature");
    assert_eq!(bad.envelope.as_ref().unwrap()["errno"], 401);

    let expired = app
        .get("/api/system")
        .bearer(&access)
        .sign_time(now - 301)
        .send()
        .await;
    expired.assert_error(StatusCode::UNAUTHORIZED, "signature_expired");

    // A signature for /api/system must not authorize a different path.
    let nonce = "22222222222222222222222222222222";
    let digest = body_digest(b"");
    let sign = expected_signature(&access, "GET", "/api/system", "", &digest, now, nonce);
    let moved = app
        .get("/api/snapshot")
        .bearer(&access)
        .no_sign()
        .header("x-modl-time", &now.to_string())
        .header("x-modl-nonce", nonce)
        .header("x-modl-sign", &sign)
        .send()
        .await;
    moved.assert_error(StatusCode::UNAUTHORIZED, "invalid_signature");

    let nonce = "33333333333333333333333333333333";
    let first = app
        .get("/api/auth/me")
        .bearer(&access)
        .sign_nonce(nonce)
        .send()
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text);
    let replay = app
        .get("/api/auth/me")
        .bearer(&access)
        .sign_nonce(nonce)
        .send()
        .await;
    replay.assert_error(StatusCode::UNAUTHORIZED, "nonce_replayed");
}

#[tokio::test]
async fn public_signer_scripts_are_not_enveloped_and_do_not_require_signature() {
    let app = TestApp::new().await;
    let pre = app.get("/api/pre.js").send().await;
    assert_eq!(pre.status, StatusCode::OK);
    assert!(pre.envelope.is_none());
    assert!(pre
        .headers
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("application/javascript"));
    assert!(
        pre.text.contains("/api/hash.js"),
        "pre.js must load hash.js: {}",
        pre.text
    );
    assert!(pre.text.contains("__MODL_SIGN_READY__"));

    let hash = app.get("/api/hash.js").send().await;
    assert_eq!(hash.status, StatusCode::OK);
    assert!(hash.envelope.is_none());
    assert!(hash.text.contains("__MODL_HASH__"));
    assert!(hash.text.contains("_sign"));
    assert!(
        !hash.text.contains("MODL-AUTH-V1\\n"),
        "bytecode/strings should be encoded"
    );
}
