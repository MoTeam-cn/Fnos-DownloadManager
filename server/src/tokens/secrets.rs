//! Secret and token-id generation, display prefix and SHA-256 hashing.

use crate::auth::jwt::{random_token, sha256};

use super::constants::TOKEN_ID_PREFIX;

pub fn generate_secret() -> String {
    format!("mdl_{}", random_token(32))
}

pub fn generate_token_id() -> String {
    format!("{TOKEN_ID_PREFIX}{}", random_token(12))
}

pub fn secret_prefix(secret: &str) -> String {
    secret.chars().take(8).collect()
}

pub fn hash_secret(secret: &str) -> Vec<u8> {
    sha256(secret.as_bytes()).to_vec()
}
