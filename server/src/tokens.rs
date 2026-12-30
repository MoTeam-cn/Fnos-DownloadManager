//! RPC token model, validation and row mapping (api_tokens table).
//! Plaintext format: `mdl_` + 32 CSPRNG bytes base64url (47 chars). Only SHA-256 is stored.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;

use crate::auth::jwt::{random_token, sha256};
use crate::clock::{format_rfc3339, parse_rfc3339};
use crate::paths;

pub const ALL_SCOPES: [&str; 4] = ["read", "add", "control", "manage"];
pub const TOKEN_NAME_MAX_CHARS: usize = 40;
pub const TOKEN_LAST_USED_THROTTLE_SECONDS: i64 = 30;
pub const TOKEN_ID_PREFIX: &str = "tok_";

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

type TokenRow = (
    String,
    String,
    String,
    Vec<u8>,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
);

const TOKEN_COLUMNS: &str = "id, name, token_prefix, token_hash, scopes, allowed_dirs, expires_at, last_used_at, last_used_ip, created_at, revoked_at";

fn row_to_record(row: TokenRow) -> TokenRecord {
    let (
        id,
        name,
        token_prefix,
        token_hash,
        scopes_json,
        allowed_dirs_json,
        expires_at,
        last_used_at,
        last_used_ip,
        created_at,
        revoked_at,
    ) = row;
    TokenRecord {
        id,
        name,
        token_prefix,
        token_hash,
        scopes: parse_scopes(&scopes_json),
        allowed_dirs: parse_string_list(&allowed_dirs_json),
        expires_at,
        last_used_at,
        last_used_ip,
        created_at,
        revoked_at,
    }
}

fn parse_scopes(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default()
}

fn parse_string_list(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default()
}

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

pub async fn list_tokens(pool: &SqlitePool) -> Result<Vec<ApiToken>, sqlx::Error> {
    let sql =
        format!("SELECT {TOKEN_COLUMNS} FROM api_tokens ORDER BY created_at DESC, rowid DESC");
    let rows: Vec<TokenRow> = sqlx::query_as(&sql).fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(row_to_record)
        .map(|record| record.to_api())
        .collect())
}

pub async fn find_by_id(pool: &SqlitePool, id: &str) -> Result<Option<TokenRecord>, sqlx::Error> {
    let sql = format!("SELECT {TOKEN_COLUMNS} FROM api_tokens WHERE id = ?");
    let row: Option<TokenRow> = sqlx::query_as(&sql).bind(id).fetch_optional(pool).await?;
    Ok(row.map(row_to_record))
}

pub async fn find_by_hash(
    pool: &SqlitePool,
    token_hash: &[u8],
) -> Result<Option<TokenRecord>, sqlx::Error> {
    let sql = format!("SELECT {TOKEN_COLUMNS} FROM api_tokens WHERE token_hash = ?");
    let row: Option<TokenRow> = sqlx::query_as(&sql)
        .bind(token_hash)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(row_to_record))
}

/// Best-effort 30-second-throttled last_used_at / last_used_ip update.
pub async fn touch_last_used(pool: &SqlitePool, record: &TokenRecord, ip: &str, now: i64) {
    let due = match record.last_used_at.as_deref().and_then(parse_rfc3339) {
        Some(previous) => now.saturating_sub(previous) >= TOKEN_LAST_USED_THROTTLE_SECONDS,
        None => true,
    };
    if !due {
        return;
    }
    let at = format_rfc3339(now);
    if let Err(error) = sqlx::query(
        "UPDATE api_tokens SET last_used_at = ?, last_used_ip = ?, revoked_at = revoked_at WHERE id = ?",
    )
    .bind(at)
    .bind(ip)
    .bind(&record.id)
    .execute(pool)
    .await
    {
        tracing::warn!(%error, "failed to update token last_used fields");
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

pub fn validate_name(raw: &str, fields: &mut Vec<(&'static str, String)>) -> Option<String> {
    let name = raw.trim();
    if name.is_empty() {
        fields.push(("name", "请输入凭据名称。".to_string()));
        return None;
    }
    if name.chars().count() > TOKEN_NAME_MAX_CHARS {
        fields.push(("name", "名称不能超过 40 个字符。".to_string()));
        return None;
    }
    Some(name.to_string())
}

pub fn validate_scopes(
    raw: &[String],
    fields: &mut Vec<(&'static str, String)>,
) -> Option<Vec<String>> {
    let mut invalid: Option<String> = None;
    for scope in raw {
        if !ALL_SCOPES.contains(&scope.as_str()) {
            invalid = Some(scope.clone());
            break;
        }
    }
    if let Some(scope) = invalid {
        fields.push((
            "scopes",
            format!("权限范围无效：{scope}。可选值为 read / add / control / manage。"),
        ));
        return None;
    }
    let scopes: Vec<String> = ALL_SCOPES
        .iter()
        .filter(|scope| raw.iter().any(|item| item == **scope))
        .map(|scope| scope.to_string())
        .collect();
    if scopes.is_empty() {
        fields.push(("scopes", "至少选择一个权限范围。".to_string()));
        return None;
    }
    Some(scopes)
}

pub fn validate_allowed_dirs(
    raw: &[String],
    authorized: &[PathBuf],
    fields: &mut Vec<(&'static str, String)>,
) -> Option<Vec<String>> {
    if raw.is_empty() {
        fields.push(("allowed_dirs", "至少选择一个允许的目录。".to_string()));
        return None;
    }
    if authorized.is_empty() {
        fields.push((
            "allowed_dirs",
            "当前没有 fnOS 授权目录，请先在飞牛应用设置中授权目录。".to_string(),
        ));
        return None;
    }
    let mut dirs: Vec<String> = Vec::new();
    for raw_dir in raw {
        match paths::resolve_dir_in_roots(raw_dir, authorized, false) {
            Ok(cleaned) => {
                let text = paths::display_path(&cleaned);
                if !dirs.contains(&text) {
                    dirs.push(text);
                }
            }
            Err(_) => {
                fields.push((
                    "allowed_dirs",
                    format!("允许目录必须是 fnOS 已授权目录或其子目录：{raw_dir}。"),
                ));
                return None;
            }
        }
    }
    Some(dirs)
}

pub fn validate_expires_at(
    raw: Option<&str>,
    now: i64,
    fields: &mut Vec<(&'static str, String)>,
) -> Option<Option<String>> {
    let Some(text) = raw else {
        return Some(None);
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(None);
    }
    match parse_rfc3339(trimmed) {
        Some(ts) if ts > now => Some(Some(format_rfc3339(ts))),
        _ => {
            fields.push(("expires_at", "有效期必须晚于当前时间。".to_string()));
            None
        }
    }
}

pub fn validate_token_create(
    name: &str,
    scopes: &[String],
    allowed_dirs: &[String],
    expires_at: Option<&str>,
    authorized: &[PathBuf],
    now: i64,
) -> Result<ValidatedTokenInput, Vec<(&'static str, String)>> {
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    let name = validate_name(name, &mut fields);
    let scopes = validate_scopes(scopes, &mut fields);
    let allowed_dirs = validate_allowed_dirs(allowed_dirs, authorized, &mut fields);
    let expires_at = validate_expires_at(expires_at, now, &mut fields);
    match (name, scopes, allowed_dirs, expires_at) {
        (Some(name), Some(scopes), Some(allowed_dirs), Some(expires_at)) if fields.is_empty() => {
            Ok(ValidatedTokenInput {
                name,
                scopes,
                allowed_dirs,
                expires_at,
            })
        }
        _ => Err(fields),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_shape_and_hash() {
        let secret = generate_secret();
        assert!(secret.starts_with("mdl_"));
        assert_eq!(secret.len(), 4 + 43);
        assert_eq!(secret_prefix(&secret).len(), 8);
        assert!(secret_prefix(&secret).starts_with("mdl_"));
        assert_eq!(hash_secret(&secret).len(), 32);
        assert_ne!(secret, generate_secret());
    }

    #[test]
    fn token_validation_requires_scope_dir_and_future_expiry() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        std::fs::create_dir_all(&root).unwrap();
        let authorized = vec![root.clone()];
        let now = 1_800_000_000i64;

        let mut fields: Vec<(&'static str, String)> = Vec::new();
        assert!(validate_name("  ", &mut fields).is_none());
        assert!(validate_name(&"x".repeat(41), &mut fields).is_none());
        assert!(validate_scopes(&[], &mut fields).is_none());
        assert!(validate_scopes(&["read".into(), "bogus".into()], &mut fields).is_none());
        assert_eq!(
            validate_scopes(
                &["manage".into(), "read".into(), "read".into()],
                &mut fields
            )
            .unwrap(),
            vec!["read".to_string(), "manage".to_string()]
        );
        assert!(validate_allowed_dirs(&[], &authorized, &mut fields).is_none());
        assert!(validate_allowed_dirs(
            &[dir.path().join("outside").to_string_lossy().into_owned()],
            &authorized,
            &mut fields
        )
        .is_none());
        assert!(validate_allowed_dirs(
            &[root.to_string_lossy().into_owned()],
            &authorized,
            &mut fields
        )
        .is_some());
        assert!(validate_expires_at(Some("2020-01-01T00:00:00Z"), now, &mut fields).is_none());
        assert_eq!(validate_expires_at(None, now, &mut fields), Some(None));
        assert!(fields.len() >= 6);
    }

    #[test]
    fn record_expiry_and_disabled_flags() {
        let mut record = TokenRecord {
            id: "tok_x".into(),
            name: "n".into(),
            token_prefix: "mdl_abcd".into(),
            token_hash: vec![0; 32],
            scopes: vec!["read".into()],
            allowed_dirs: vec!["/x".into()],
            expires_at: Some("2027-01-01T00:00:00Z".into()),
            last_used_at: None,
            last_used_ip: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            revoked_at: None,
        };
        assert!(!record.is_expired(1_798_000_000));
        assert!(record.is_expired(1_800_000_000));
        assert!(!record.is_disabled());
        record.revoked_at = Some("2026-01-02T00:00:00Z".into());
        assert!(record.is_disabled());
        assert!(record.to_api().disabled);
    }
}
