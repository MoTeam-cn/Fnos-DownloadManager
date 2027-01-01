//! `api_tokens` row mapping and queries, including throttled last-used updates.

use sqlx::SqlitePool;

use crate::clock::{format_rfc3339, parse_rfc3339};

use super::constants::TOKEN_LAST_USED_THROTTLE_SECONDS;
use super::model::{ApiToken, TokenRecord};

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
