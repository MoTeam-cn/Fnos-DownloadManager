//! Request-signature guard for direct `/api/*` calls (JSON-RPC and public endpoints are excluded).
//!
//! Canonical request (`\n`-joined):
//! `MODL-AUTH-V1`, uppercase method, raw path, raw query, body SHA-256 (or `-` for multipart),
//! X-Modl-Time (unix seconds), X-Modl-Nonce.
//! Key material = lowercase hex of SHA-256("MODL-AUTH-KEY-V1:" + access_token).
//! Signature = lowercase hex of HMAC-SHA256(key material as ASCII bytes, canonical request).

use std::collections::HashMap;
use std::sync::Mutex;

use axum::http::HeaderMap;
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::error::AppError;

/// Accepted clock skew for `X-Modl-Time`, in seconds (both directions).
pub const SIGN_WINDOW_SECS: i64 = 300;
pub const SIGN_HEADER: &str = "x-modl-sign";
pub const NONCE_HEADER: &str = "x-modl-nonce";
pub const TIME_HEADER: &str = "x-modl-time";
const KEY_PREFIX: &str = "MODL-AUTH-KEY-V1:";
const MESSAGE_PREFIX: &str = "MODL-AUTH-V1\n";

/// Per-process one-time-nonce cache.  Expired entries are pruned on every verification.
pub struct SignatureGuard {
    nonces: Mutex<HashMap<String, i64>>,
}

impl Default for SignatureGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl SignatureGuard {
    pub fn new() -> Self {
        Self {
            nonces: Mutex::new(HashMap::new()),
        }
    }

    /// Verify a direct API request after the access token has already been verified.
    #[allow(clippy::too_many_arguments)]
    pub fn verify(
        &self,
        access_token: &str,
        method: &str,
        path: &str,
        query: &str,
        body_sha256: &str,
        signed: &SignedHeaders,
        now_unix: i64,
    ) -> Result<(), AppError> {
        if signed.time <= 0 || (now_unix - signed.time).abs() > SIGN_WINDOW_SECS {
            return Err(AppError::signature_expired());
        }
        let expected = expected_signature(
            access_token,
            method,
            path,
            query,
            body_sha256,
            signed.time,
            &signed.nonce,
        );
        if !constant_time_eq(signed.sign.as_bytes(), expected.as_bytes()) {
            return Err(AppError::invalid_signature());
        }
        self.remember_nonce(&signed.nonce, signed.time, now_unix)
    }

    fn remember_nonce(&self, nonce: &str, signed_at: i64, now_unix: i64) -> Result<(), AppError> {
        let mut map = self
            .nonces
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.retain(|_, expires_at| *expires_at > now_unix);
        if map.contains_key(nonce) {
            return Err(AppError::nonce_replayed());
        }
        let expires_at = signed_at
            .max(now_unix)
            .saturating_add(SIGN_WINDOW_SECS + 30);
        map.insert(nonce.to_string(), expires_at);
        Ok(())
    }
}

/// Required signature headers, parsed and structurally validated.
#[derive(Debug, Clone)]
pub struct SignedHeaders {
    pub sign: String,
    pub nonce: String,
    pub time: i64,
}

impl SignedHeaders {
    pub fn from_headers(headers: &HeaderMap) -> Result<Self, AppError> {
        let sign = headers
            .get(SIGN_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim);
        let nonce = headers
            .get(NONCE_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim);
        let time = headers
            .get(TIME_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim);
        let (Some(sign), Some(nonce), Some(time)) = (sign, nonce, time) else {
            return Err(AppError::missing_signature());
        };
        if sign.len() != 64 || !sign.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::invalid_signature());
        }
        if nonce.len() < 16 || nonce.len() > 64 || !nonce.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err(AppError::invalid_signature());
        }
        let time: i64 = time.parse().map_err(|_| AppError::invalid_signature())?;
        Ok(Self {
            sign: sign.to_ascii_lowercase(),
            nonce: nonce.to_string(),
            time,
        })
    }
}

/// Lowercase hex SHA-256 of arbitrary bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_lower(&Sha256::digest(bytes))
}

/// Hex digest used inside the canonical request: SHA-256 for regular bodies, `-` for multipart.
pub fn body_digest(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

/// Canonical request string. Must stay byte-for-byte in sync with the browser signer in
/// `server/scripts/build-auth-hash.mjs` / `/api/hash.js`.
pub fn canonical_request(
    method: &str,
    path: &str,
    query: &str,
    body_sha256: &str,
    time: i64,
    nonce: &str,
) -> String {
    format!(
        "{MESSAGE_PREFIX}{}\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        path,
        query,
        body_sha256,
        time,
        nonce
    )
}

/// Full expected signature (lowercase hex) for one canonical request.
pub fn expected_signature(
    access_token: &str,
    method: &str,
    path: &str,
    query: &str,
    body_sha256: &str,
    time: i64,
    nonce: &str,
) -> String {
    let key_hex = sha256_hex(format!("{KEY_PREFIX}{access_token}").as_bytes());
    let canonical = canonical_request(method, path, query, body_sha256, time, nonce);
    hex_lower(&hmac_sha256(key_hex.as_bytes(), canonical.as_bytes()))
}

/// Return `(time, nonce, signature)` for tests / tooling. The production browser signer is JS.
pub fn sign_parts(
    access_token: &str,
    method: &str,
    path: &str,
    query: &str,
    body_sha256: &str,
    time: i64,
    nonce: &str,
) -> (i64, String, String) {
    (
        time,
        nonce.to_string(),
        expected_signature(access_token, method, path, query, body_sha256, time, nonce),
    )
}

/// Random 16-byte hex nonce (32 chars) for clients/tests.
pub fn new_nonce() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    hex_lower(&bytes)
}

/// Parse the request target into `(path, query)` exactly as it appears on the wire (without `?`).
pub fn split_target(target: &str) -> (&str, &str) {
    match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    for byte in &key_block {
        inner.update([byte ^ 0x36]);
    }
    inner.update(message);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    for byte in &key_block {
        outer.update([byte ^ 0x5c]);
    }
    outer.update(inner);
    let digest = outer.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_rfc4231_vector() {
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex_lower(&mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn sha256_of_empty_is_known() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn canonical_request_is_newline_terminated_shape() {
        let c = canonical_request(
            "get",
            "/api/system",
            "",
            "abc",
            1700000000,
            "0123456789abcdef0123456789abcdef",
        );
        assert_eq!(
            c,
            "MODL-AUTH-V1\nGET\n/api/system\n\nabc\n1700000000\n0123456789abcdef0123456789abcdef"
        );
    }

    #[test]
    fn golden_signature_is_stable() {
        // Generated by the browser-facing algorithm and cross-checked against Node HMAC.
        let token = "test-access-token";
        let body = body_digest(b"{}");
        let nonce = "0123456789abcdef0123456789abcdef";
        let sig = expected_signature(
            token,
            "POST",
            "/api/tasks/uri",
            "x=1",
            &body,
            1700000000,
            nonce,
        );
        assert_eq!(
            sig,
            "91da62ca0051add1e045e0a7f3ab947df958f16ba37afe7493482e585f1df2a2"
        );
    }

    #[test]
    fn nonce_is_single_use_and_replay_is_rejected() {
        let guard = SignatureGuard::new();
        let token = "tok";
        let nonce = "0123456789abcdef0123456789abcdef";
        let digest = body_digest(b"");
        let sign = expected_signature(token, "GET", "/api/system", "", &digest, 1000, nonce);
        let headers = SignedHeaders {
            sign: sign.clone(),
            nonce: nonce.to_string(),
            time: 1000,
        };
        guard
            .verify(token, "GET", "/api/system", "", &digest, &headers, 1000)
            .unwrap();
        let err = guard
            .verify(token, "GET", "/api/system", "", &digest, &headers, 1000)
            .unwrap_err();
        assert_eq!(err.code, "nonce_replayed");
    }

    #[test]
    fn expired_time_is_rejected() {
        let guard = SignatureGuard::new();
        let token = "tok";
        let nonce = "0123456789abcdef0123456789abcdef";
        let digest = body_digest(b"");
        let sign = expected_signature(token, "GET", "/api/system", "", &digest, 1000, nonce);
        let headers = SignedHeaders {
            sign,
            nonce: nonce.to_string(),
            time: 1000,
        };
        assert_eq!(
            guard
                .verify(
                    token,
                    "GET",
                    "/api/system",
                    "",
                    &digest,
                    &headers,
                    1000 + SIGN_WINDOW_SECS + 1
                )
                .unwrap_err()
                .code,
            "signature_expired"
        );
    }
}
