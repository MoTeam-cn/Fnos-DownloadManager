//! Unit tests for redaction and the other private diagnostics helpers.

use super::*;

#[test]
fn redacts_tokens_passwords_cookies_and_jwt() {
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhZG1pbiJ9.c2lnbmF0dXJlLXNlY3JldA";
    let text = format!(
        "GET /api/x\nAuthorization: Bearer {jwt}\nCookie: session=abc123; HttpOnly\nset-cookie: sid=zzz999\npassword=hunter2 \"refresh_token\": \"rt-secret-1\" mdl_abcdefghijklmnopqrstuvwxyz0123"
    );
    let out = redact_text(&text);
    for secret in [
        jwt,
        "abc123",
        "zzz999",
        "hunter2",
        "rt-secret-1",
        "mdl_abcdefghijklmnopqrstuvwxyz0123",
    ] {
        assert!(!out.contains(secret), "secret leaked: {secret} in {out}");
    }
    assert!(out.contains("[REDACTED]"));
    assert!(out.contains("GET /api/x"));
}

#[test]
fn redacts_url_userinfo_and_sensitive_query_params() {
    let out = redact_text(
        "fetch https://alice:s3cr3t@example.com/dl/file?token=tok123&name=ok&sign=sig999#access_token=abc",
    );
    for secret in ["alice", "s3cr3t", "tok123", "sig999", "=abc"] {
        assert!(!out.contains(secret), "secret leaked: {secret} in {out}");
    }
    assert!(out.contains("example.com/dl/file"), "{out}");
    assert!(out.contains("name=ok"), "{out}");
}

#[test]
fn leaves_ordinary_diagnostics_text_untouched() {
    let text = "downloaded 12 files from https://example.com/releases/file.zip?page=2 (bytes=1024, retries=2)";
    assert_eq!(redact_text(text), text);
    // The startup banner says "Bearer access JWT" - prose, not a credential.
    let banner = "modl-server listening (no cookies; Bearer access JWT + rotating refresh token)";
    assert_eq!(redact_text(banner), banner);
}

#[test]
fn redacts_bare_bearer_tokens_but_not_prose() {
    let out = redact_text("retry with Bearer tok123456 failed; Bearer access JWT mode");
    assert!(!out.contains("tok123456"), "{out}");
    assert!(out.contains("Bearer [REDACTED]"), "{out}");
    assert!(out.contains("Bearer access JWT"), "{out}");
}

#[test]
fn redacts_json_style_and_rpc_secret_values_while_keeping_json_valid() {
    let text = r#"{"password": "hunter2", "token": "abc", "rpc-secret": "rpcsecret", "listen_port": 16800}"#;
    let out = redact_text(text);
    assert!(!out.contains("hunter2"));
    assert!(!out.contains("rpcsecret"));
    assert!(!out.contains("\"abc\""));
    assert!(out.contains("16800"));
    let parsed: serde_json::Value = serde_json::from_str(&out).expect("still valid json");
    assert_eq!(parsed["listen_port"].as_i64(), Some(16800));
}
