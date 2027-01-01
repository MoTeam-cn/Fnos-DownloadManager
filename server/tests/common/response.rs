//! Test response wrapper, assertions, and direct-API envelope splitting.

use axum::http::{header, HeaderMap, StatusCode};
use serde_json::Value;

pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
    pub text: String,
    /// Raw response bytes (needed for binary downloads such as the diagnostics ZIP).
    pub bytes: Vec<u8>,
    /// The full `{ errno, data, msg, time }` envelope when this was a protected direct API call.
    pub envelope: Option<Value>,
}

impl TestResponse {
    pub fn error_code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or("")
    }

    pub fn error_message(&self) -> &str {
        self.body["error"]["message"].as_str().unwrap_or("")
    }

    /// Every response must be cookie-free (zero-cookie design).
    pub fn assert_no_cookie(&self) -> &Self {
        assert!(
            !self.headers.contains_key(header::SET_COOKIE),
            "response must not set any cookie: {}",
            self.text
        );
        self
    }

    /// `/api/*` must not emit CORS headers.
    pub fn assert_no_cors(&self) -> &Self {
        assert!(
            !self.headers.contains_key("access-control-allow-origin"),
            "no CORS headers allowed"
        );
        assert!(
            !self
                .headers
                .contains_key("access-control-allow-credentials"),
            "no CORS headers allowed"
        );
        self
    }

    pub fn assert_status(&self, expected: StatusCode) -> &Self {
        assert_eq!(
            self.status, expected,
            "unexpected status; body: {}",
            self.text
        );
        self
    }

    pub fn assert_error(&self, expected_status: StatusCode, expected_code: &str) -> &Self {
        self.assert_status(expected_status);
        assert_eq!(
            self.error_code(),
            expected_code,
            "unexpected error code; body: {}",
            self.text
        );
        assert!(
            self.body.get("error").is_some(),
            "error envelope missing: {}",
            self.text
        );
        if self.envelope.is_some() {
            let envelope = self.envelope.as_ref().unwrap();
            assert_eq!(envelope["errno"], expected_status.as_u16());
            assert_eq!(envelope["msg"], self.error_message());
            assert!(
                envelope["time"].as_i64().is_some(),
                "envelope time missing: {}",
                self.text
            );
        }
        assert_no_cookie(self);
        self
    }
}

fn assert_no_cookie(response: &TestResponse) {
    assert!(
        !response.headers.contains_key(header::SET_COOKIE),
        "response must not set any cookie: {}",
        response.text
    );
}

/// Protected direct JSON responses are wrapped in `{ errno, data, msg, time }`.  Existing tests
/// assert handler payloads, so expose `data` as `body` and keep the full object in `envelope`.
pub(crate) fn split_envelope(parsed: Value) -> (Value, Option<Value>) {
    let is_envelope = parsed.as_object().is_some_and(|object| {
        object.len() == 4
            && object.contains_key("errno")
            && object.contains_key("data")
            && object.contains_key("msg")
            && object.contains_key("time")
    });
    if is_envelope {
        let data = parsed["data"].clone();
        (data, Some(parsed))
    } else {
        (parsed, None)
    }
}
