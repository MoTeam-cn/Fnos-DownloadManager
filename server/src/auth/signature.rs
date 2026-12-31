//! Request-signature guard for direct `/api/*` calls (JSON-RPC and public endpoints are excluded).
//!
//! Canonical request (`\n`-joined):
//! `MODL-AUTH-V1`, uppercase method, raw path, raw query, body digest (or `-` for multipart),
//! X-Modl-Time (unix seconds), X-Modl-Nonce.
//!
//! The request-signature path uses **MODL-ARK-256**, a bespoke 512-bit ARX sponge (32-byte rate,
//! 20 ChaCha-style rounds) rather than SHA-256/HMAC: domain-separated body digests, a stretched
//! token KDF (`MODL-AUTH-KEY-V1:` label + 4 keyed stretch rounds) and a keyed MAC over the
//! canonical request. `body_digest` and `expected_signature` are mirrored by the per-boot
//! browser signer generated in `server/src/auth/signer_script.rs`.
use std::collections::HashMap;
use std::sync::Mutex;

use axum::http::HeaderMap;
use rand::rngs::OsRng;
use rand::RngCore;

use crate::error::AppError;

/// Accepted clock skew for `X-Modl-Time`, in seconds (both directions).
pub const SIGN_WINDOW_SECS: i64 = 300;
pub const SIGN_HEADER: &str = "x-modl-sign";
pub const NONCE_HEADER: &str = "x-modl-nonce";
pub const TIME_HEADER: &str = "x-modl-time";
pub(crate) const KEY_PREFIX: &str = "MODL-AUTH-KEY-V1:";
pub(crate) const MESSAGE_PREFIX: &str = "MODL-AUTH-V1\n";
/// Domain words for MODL-ARK-256 (ASCII values, tracked by the browser VM).
pub(crate) const DOMAIN_BODY: u32 = 0x424f4459; // "BODY"
pub(crate) const DOMAIN_KDF: u32 = 0x4b444631; // "KDF1"
pub(crate) const DOMAIN_STRETCH: u32 = 0x53545231; // "STR1"
pub(crate) const DOMAIN_SIGN: u32 = 0x53494731; // "SIG1"
pub(crate) const ARK_DOUBLE_ROUNDS: usize = 10; // 20 ChaCha-style rounds
pub(crate) const ARK_RATE_BYTES: usize = 32;
pub(crate) const ARK_KEY_STRETCH_ROUNDS: u8 = 4;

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
        body_digest_value: &str,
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
            body_digest_value,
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

/// Hex digest used inside the canonical request: MODL-ARK-256 for regular bodies, `-` for
/// multipart.
pub fn body_digest(bytes: &[u8]) -> String {
    hex_lower(&ark(domain_body(), &[0u8; 32], bytes))
}

// Keep these wrappers so the domain words stay in one place and are easy to mirror in JS.
fn domain_body() -> u32 {
    DOMAIN_BODY
}

fn domain_kdf() -> u32 {
    DOMAIN_KDF
}

fn domain_stretch() -> u32 {
    DOMAIN_STRETCH
}

fn domain_sign() -> u32 {
    DOMAIN_SIGN
}

/// Canonical request string. Must stay byte-for-byte in sync with the browser signer emitted by
/// `/assets/pre.js` -> `/preSign/[hash]/[time].js`.
pub fn canonical_request(
    method: &str,
    path: &str,
    query: &str,
    body_digest_value: &str,
    time: i64,
    nonce: &str,
) -> String {
    format!(
        "{MESSAGE_PREFIX}{}\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        path,
        query,
        body_digest_value,
        time,
        nonce
    )
}

/// Derive the 256-bit signing key with the bespoke MODL-ARK-256 KDF (not a standard hash).
pub fn derive_key(access_token: &str) -> [u8; 32] {
    let mut material = Vec::with_capacity(KEY_PREFIX.len() + access_token.len());
    material.extend_from_slice(KEY_PREFIX.as_bytes());
    material.extend_from_slice(access_token.as_bytes());
    let mut key = ark(domain_kdf(), &[0u8; 32], &material);
    for round in 1..=ARK_KEY_STRETCH_ROUNDS {
        key = ark(domain_stretch(), &key, &[round]);
    }
    key
}

/// Full expected signature (lowercase hex) for one canonical request.
pub fn expected_signature(
    access_token: &str,
    method: &str,
    path: &str,
    query: &str,
    body_digest_value: &str,
    time: i64,
    nonce: &str,
) -> String {
    let key = derive_key(access_token);
    let canonical = canonical_request(method, path, query, body_digest_value, time, nonce);
    hex_lower(&ark(domain_sign(), &key, canonical.as_bytes()))
}

/// Return `(time, nonce, signature)` for tests / tooling. The production browser signer is JS.
pub fn sign_parts(
    access_token: &str,
    method: &str,
    path: &str,
    query: &str,
    body_digest_value: &str,
    time: i64,
    nonce: &str,
) -> (i64, String, String) {
    (
        time,
        nonce.to_string(),
        expected_signature(
            access_token,
            method,
            path,
            query,
            body_digest_value,
            time,
            nonce,
        ),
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

/// MODL-ARK-256: absorb `key` (256-bit) and `message` into a 512-bit state using a 32-byte rate,
/// then squeeze the first 256 bits. The state starts with the magic words, domain word and
/// message length; this differs from SHA-256/HMAC and gives a clean keyed-hash construction.
fn ark(domain: u32, key: &[u8; 32], message: &[u8]) -> [u8; 32] {
    let mut state = [0u32; 16];
    state[0] = 0x4d4f444c; // "MODL"
    state[1] = 0x41524b31; // "ARK1"
    state[2] = domain;
    state[3] = message.len() as u32;
    for index in 0..8 {
        let offset = index * 4;
        state[4 + index] = u32::from_le_bytes([
            key[offset],
            key[offset + 1],
            key[offset + 2],
            key[offset + 3],
        ]);
    }
    state[12] = 0x53504f4e; // "SPON"
    state[13] = 0x47452d31; // "GE-1"
    state[14] = domain.rotate_left(7) ^ 0xa5a5a5a5;
    state[15] = 0x524f554e; // "ROUN"

    // pad10* at the 32-byte rate; an empty message still absorbs one 0x80 block.
    let mut padded = Vec::with_capacity(message.len() + ARK_RATE_BYTES);
    padded.extend_from_slice(message);
    padded.push(0x80);
    while padded.len() % ARK_RATE_BYTES != 0 {
        padded.push(0);
    }
    for block in padded.chunks(ARK_RATE_BYTES) {
        for word in 0..ARK_RATE_BYTES / 4 {
            state[word] ^= u32::from_le_bytes([
                block[word * 4],
                block[word * 4 + 1],
                block[word * 4 + 2],
                block[word * 4 + 3],
            ]);
        }
        state = ark_permute(state);
    }
    let mut out = [0u8; 32];
    for (index, word) in state.iter().take(8).enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// 20 ARX rounds (10 double rounds): column quarter-rounds then diagonal quarter-rounds.
fn ark_permute(mut state: [u32; 16]) -> [u32; 16] {
    for _ in 0..ARK_DOUBLE_ROUNDS {
        ark_quarter_round(&mut state, 0, 4, 8, 12);
        ark_quarter_round(&mut state, 1, 5, 9, 13);
        ark_quarter_round(&mut state, 2, 6, 10, 14);
        ark_quarter_round(&mut state, 3, 7, 11, 15);
        ark_quarter_round(&mut state, 0, 5, 10, 15);
        ark_quarter_round(&mut state, 1, 6, 11, 12);
        ark_quarter_round(&mut state, 2, 7, 8, 13);
        ark_quarter_round(&mut state, 3, 4, 9, 14);
    }
    state
}

#[inline]
fn ark_quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(12);
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(7);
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
    fn body_digest_matches_custom_ark_golden() {
        // Cross-checked with the browser-side MODL-ARK-256 prototype (not SHA-256).
        assert_eq!(
            body_digest(b""),
            "26f34fb2835bdeee8ab379aeb1ec9e2093421685ed2fe92628bca4001be53794"
        );
        assert_eq!(
            body_digest(b"{}"),
            "e6fc78c8523edd97eee83086be47a1dcbf9881b6e2b2f14d6d0d290ce8466885"
        );
    }

    #[test]
    fn custom_kdf_matches_browser_golden() {
        assert_eq!(
            hex_lower(&derive_key("test-access-token")),
            "6c03025d5e9aeab5af7297cca8e41639121a26e4fbefb20f2381f711958dfd4b"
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
        // Generated by the MODL-ARK-256 ARX sponge/VM and cross-checked in Node.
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
            "4cce54f562c66b282a18cbd2401d80d75b3e4102512607251d8a67cc903818a5"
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
