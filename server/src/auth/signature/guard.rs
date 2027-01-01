//! Per-process signature verification: time window, keyed MAC check and one-time nonce cache.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::error::AppError;

use super::constants::SIGN_WINDOW_SECS;
use super::headers::SignedHeaders;
use super::request::expected_signature;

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
