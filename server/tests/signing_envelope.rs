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

fn extract_pre_sign_path(pre: &str) -> String {
    let marker = "s.src=\"";
    let start = pre.find(marker).expect("pre.js must set s.src") + marker.len();
    let end = pre[start..].find('\"').expect("closing quote") + start;
    let path = pre[start..end].to_string();
    assert!(
        path.starts_with("/preSign/") && path.ends_with(".js"),
        "unexpected signer path: {path}"
    );
    let parts: Vec<&str> = path
        .trim_start_matches("/preSign/")
        .trim_end_matches(".js")
        .split('/')
        .collect();
    assert_eq!(
        parts.len(),
        2,
        "path must be /preSign/[hash]/[time].js: {path}"
    );
    assert!(
        parts[0].len() == 16 && parts[0].bytes().all(|b| b.is_ascii_hexdigit()),
        "hash segment: {path}"
    );
    assert!(
        parts[1].bytes().all(|b| b.is_ascii_digit()),
        "time segment: {path}"
    );
    path
}

#[tokio::test]
async fn public_signer_scripts_are_per_boot_and_do_not_require_signature() {
    let app = TestApp::new().await;
    let pre = app.get("/assets/pre.js").send().await;
    assert_eq!(pre.status, StatusCode::OK);
    assert!(pre.envelope.is_none());
    assert!(pre
        .headers
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("application/javascript"));
    assert!(pre.text.contains("__MODL_SIGN_READY__"));
    let path = extract_pre_sign_path(&pre.text);

    let script = app.get(&path).send().await;
    assert_eq!(script.status, StatusCode::OK, "{}", script.text);
    assert!(script.envelope.is_none());
    assert!(script.text.contains("__MODL_HASH__"));
    assert!(script.text.contains("_sign"));
    assert!(
        script.text.contains("_ark("),
        "custom ARX algorithm must be in the script"
    );
    assert!(
        !script.text.contains("crypto.subtle"),
        "signer must not call browser SHA/HMAC APIs"
    );
    assert!(script.headers.contains_key("content-type"));

    // A new app start builds a new script and a new hashed/time path.
    let app2 = TestApp::new().await;
    let pre2 = app2.get("/assets/pre.js").send().await;
    assert_eq!(pre2.status, StatusCode::OK);
    let path2 = extract_pre_sign_path(&pre2.text);
    assert_ne!(path, path2, "each boot must publish a new signer path");
    let script2 = app2.get(&path2).send().await;
    assert_eq!(script2.status, StatusCode::OK);
    assert_ne!(
        script.text, script2.text,
        "each boot must build a fresh obfuscated script"
    );

    // Stale / forged signer paths and the retired /api script routes are not served.
    let forged = app.get("/preSign/0000000000000000/0.js").send().await;
    assert_eq!(forged.status, StatusCode::NOT_FOUND);
    assert_eq!(
        app.get("/api/pre.js").send().await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get("/api/hash.js").send().await.status,
        StatusCode::NOT_FOUND
    );
}
