//! Canonical request construction, body digests, key derivation and signature helpers.

use rand::rngs::OsRng;
use rand::RngCore;

use super::ark::ark;
use super::constants::{
    domain_body, domain_kdf, domain_sign, domain_stretch, ARK_KEY_STRETCH_ROUNDS, KEY_PREFIX,
    MESSAGE_PREFIX,
};

/// Hex digest used inside the canonical request: MODL-ARK-256 for regular bodies, `-` for
/// multipart.
pub fn body_digest(bytes: &[u8]) -> String {
    hex_lower(&ark(domain_body(), &[0u8; 32], bytes))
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

pub(super) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}
