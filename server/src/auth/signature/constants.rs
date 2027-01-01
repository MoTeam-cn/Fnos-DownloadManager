//! Wire constants and MODL-ARK-256 domain words shared by the signature guard.

/// Accepted clock skew for `X-Modl-Time`, in seconds (both directions).
pub const SIGN_WINDOW_SECS: i64 = 300;
pub const SIGN_HEADER: &str = "x-modl-sign";
pub const NONCE_HEADER: &str = "x-modl-nonce";
pub const TIME_HEADER: &str = "x-modl-time";
pub(crate) const KEY_PREFIX: &str = "MODL-AUTH-KEY-V1:";
pub(crate) const MESSAGE_PREFIX: &str = "MODL-AUTH-V1\n";
/// Domain words for MODL-ARK-256 (ASCII values, tracked by the browser VM).
pub(super) const DOMAIN_BODY: u32 = 0x424f4459; // "BODY"
pub(super) const DOMAIN_KDF: u32 = 0x4b444631; // "KDF1"
pub(super) const DOMAIN_STRETCH: u32 = 0x53545231; // "STR1"
pub(super) const DOMAIN_SIGN: u32 = 0x53494731; // "SIG1"
pub(super) const ARK_DOUBLE_ROUNDS: usize = 10; // 20 ChaCha-style rounds
pub(super) const ARK_RATE_BYTES: usize = 32;
pub(super) const ARK_KEY_STRETCH_ROUNDS: u8 = 4;

// Keep these wrappers so the domain words stay in one place and are easy to mirror in JS.
pub(super) fn domain_body() -> u32 {
    DOMAIN_BODY
}

pub(super) fn domain_kdf() -> u32 {
    DOMAIN_KDF
}

pub(super) fn domain_stretch() -> u32 {
    DOMAIN_STRETCH
}

pub(super) fn domain_sign() -> u32 {
    DOMAIN_SIGN
}
