//! Applying a partial token PATCH on top of the stored record.

use std::path::PathBuf;

use serde_json::Value;

use super::model::{TokenPatch, TokenRecord, ValidatedTokenInput};
use super::validation::{
    validate_allowed_dirs, validate_expires_at, validate_name, validate_scopes,
};

#[allow(clippy::type_complexity)]
pub fn apply_token_patch(
    record: &TokenRecord,
    patch: &TokenPatch,
    authorized: &[PathBuf],
    now: i64,
) -> Result<(ValidatedTokenInput, Option<bool>), Vec<(&'static str, String)>> {
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    let name = match &patch.name {
        Some(raw) => validate_name(raw, &mut fields),
        None => Some(record.name.clone()),
    };
    let scopes = match &patch.scopes {
        Some(raw) => validate_scopes(raw, &mut fields),
        None => Some(record.scopes.clone()),
    };
    let allowed_dirs = match &patch.allowed_dirs {
        Some(raw) => validate_allowed_dirs(raw, authorized, &mut fields),
        None => Some(record.allowed_dirs.clone()),
    };
    let expires_at = match &patch.expires_at {
        None => Some(record.expires_at.clone()),
        Some(Value::Null) => Some(None),
        Some(Value::String(text)) => validate_expires_at(Some(text), now, &mut fields),
        Some(_) => {
            fields.push((
                "expires_at",
                "有效期必须为 ISO 8601 时间字符串或 null。".to_string(),
            ));
            None
        }
    };
    match (name, scopes, allowed_dirs, expires_at) {
        (Some(name), Some(scopes), Some(allowed_dirs), Some(expires_at)) if fields.is_empty() => {
            Ok((
                ValidatedTokenInput {
                    name,
                    scopes,
                    allowed_dirs,
                    expires_at,
                },
                patch.disabled,
            ))
        }
        _ => Err(fields),
    }
}
