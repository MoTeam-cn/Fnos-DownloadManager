//! RPC token model, validation and row mapping (api_tokens table).
//! Plaintext format: `mdl_` + 32 CSPRNG bytes base64url (47 chars). Only SHA-256 is stored.

mod constants;
mod model;
mod patch;
mod secrets;
mod store;
mod validation;

pub use constants::{
    ALL_SCOPES, TOKEN_ID_PREFIX, TOKEN_LAST_USED_THROTTLE_SECONDS, TOKEN_NAME_MAX_CHARS,
};
pub use model::{ApiToken, TokenPatch, TokenRecord, ValidatedTokenInput};
pub use patch::apply_token_patch;
pub use secrets::{generate_secret, generate_token_id, hash_secret, secret_prefix};
pub use store::{find_by_hash, find_by_id, list_tokens, touch_last_used};
pub use validation::{
    validate_allowed_dirs, validate_expires_at, validate_name, validate_scopes,
    validate_token_create,
};

#[cfg(test)]
mod tests;
