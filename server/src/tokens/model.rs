//! Token wire DTOs, internal DB record, validated input and PATCH body shapes.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clock::parse_rfc3339;

/// Matches web/src/types/api.ts ApiToken.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiToken {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub scopes: Vec<String>,
    pub allowed_dirs: Vec<String>,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub last_used_ip: Option<String>,
    pub created_at: String,
    pub disabled: bool,
}

/// Internal DB row (includes the hash and the revoked_at that becomes `disabled`).
#[derive(Debug, Clone)]
pub struct TokenRecord {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub token_hash: Vec<u8>,
    pub scopes: Vec<String>,
    pub allowed_dirs: Vec<String>,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub last_used_ip: Option<String>,
    pub created_at: String,
    pub revoked_at: Option<String>,
}

impl TokenRecord {
    pub fn to_api(&self) -> ApiToken {
        ApiToken {
            id: self.id.clone(),
            name: self.name.clone(),
            token_prefix: self.token_prefix.clone(),
            scopes: self.scopes.clone(),
            allowed_dirs: self.allowed_dirs.clone(),
            expires_at: self.expires_at.clone(),
            last_used_at: self.last_used_at.clone(),
            last_used_ip: self.last_used_ip.clone(),
            created_at: self.created_at.clone(),
            disabled: self.revoked_at.is_some(),
        }
    }

    pub fn is_disabled(&self) -> bool {
        self.revoked_at.is_some()
    }

    pub fn is_expired(&self, now: i64) -> bool {
        self.expires_at
            .as_deref()
            .and_then(parse_rfc3339)
            .map(|expiry| expiry <= now)
            .unwrap_or(false)
    }
}

/// Validated, normalized input for creating a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedTokenInput {
    pub name: String,
    pub scopes: Vec<String>,
    pub allowed_dirs: Vec<String>,
    pub expires_at: Option<String>,
}

/// Partial PATCH for a token. `expires_at` distinguishes absent (None) from explicit null
/// (Some(Value::Null) -> clear expiry) and a string (set expiry).
#[derive(Debug, Default, Deserialize)]
pub struct TokenPatch {
    pub name: Option<String>,
    pub scopes: Option<Vec<String>>,
    pub allowed_dirs: Option<Vec<String>>,
    pub expires_at: Option<Value>,
    pub disabled: Option<bool>,
}

impl TokenPatch {
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.scopes.is_none()
            && self.allowed_dirs.is_none()
            && self.expires_at.is_none()
            && self.disabled.is_none()
    }
}
