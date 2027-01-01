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

mod ark;
mod constants;
mod guard;
mod headers;
mod request;
#[cfg(test)]
mod tests;

pub(crate) use self::constants::{KEY_PREFIX, MESSAGE_PREFIX};
pub use self::constants::{NONCE_HEADER, SIGN_HEADER, SIGN_WINDOW_SECS, TIME_HEADER};
pub use self::guard::SignatureGuard;
pub use self::headers::SignedHeaders;
pub use self::request::{
    body_digest, canonical_request, derive_key, expected_signature, new_nonce, sign_parts,
    split_target,
};
