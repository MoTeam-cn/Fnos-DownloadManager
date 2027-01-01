//! Scope list, name limit and token-id/prefix constants.

pub const ALL_SCOPES: [&str; 4] = ["read", "add", "control", "manage"];
pub const TOKEN_NAME_MAX_CHARS: usize = 40;
pub const TOKEN_LAST_USED_THROTTLE_SECONDS: i64 = 30;
pub const TOKEN_ID_PREFIX: &str = "tok_";
