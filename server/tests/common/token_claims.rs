//! JWT claim helpers for signing tests and negative auth cases.

use serde_json::{json, Value};

use super::app::TestApp;

/// Sign an arbitrary claim set with the server's real HS256 key (for negative tests).
pub fn sign_claims(secret: &[u8; 32], claims: &Value) -> String {
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        claims,
        &jsonwebtoken::EncodingKey::from_secret(secret),
    )
    .expect("sign test claims")
}

/// A structurally valid claim set for negative JWT tests; override fields as needed.
pub fn claim_set(app: &TestApp, sid: &str, overrides: Value) -> Value {
    let now = app.clock.now_unix();
    let mut claims = json!({
        "iss": "modl",
        "aud": "modl-api",
        "sub": "admin",
        "role": "admin",
        "sid": sid,
        "av": 1,
        "iat": now,
        "nbf": now,
        "exp": now + 900,
        "jti": "test-jti"
    });
    for (key, value) in overrides.as_object().expect("overrides object") {
        if value.is_null() {
            claims.as_object_mut().unwrap().remove(key);
        } else {
            claims[key.as_str()] = value.clone();
        }
    }
    claims
}

pub fn decode_jwt_part(part: &str) -> Value {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let bytes = URL_SAFE_NO_PAD
        .decode(part)
        .expect("valid base64url JWT part");
    serde_json::from_slice(&bytes).expect("valid JSON JWT part")
}
