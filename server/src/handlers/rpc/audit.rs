//! RPC audit logging, bearer parsing and token resolution helpers.

#![allow(clippy::result_large_err)]

use axum::http::header::AUTHORIZATION;
use axum::http::HeaderMap;
use serde_json::Value;

use crate::state::AppState;
use crate::tokens::{self, TokenRecord};

use super::error::CallError;

#[allow(clippy::too_many_arguments)]
pub(super) async fn audit_call(
    state: &AppState,
    now: i64,
    ip: &str,
    method: &str,
    outcome: &str,
    token_name: Option<&str>,
    token_id: Option<&str>,
    note: Option<&str>,
) {
    let method_short: String = method.chars().take(100).collect();
    crate::audit::record(
        &state.db,
        now,
        "rpc",
        outcome,
        &method_short,
        token_id,
        token_name,
        ip,
        note,
    )
    .await;
}

pub(super) fn bearer_from_headers(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(AUTHORIZATION)?.to_str().ok()?.trim();
    if raw.len() >= 7 && raw[..7].eq_ignore_ascii_case("bearer ") {
        Some(raw[7..].trim().to_string())
    } else if raw.eq_ignore_ascii_case("bearer") {
        Some(String::new())
    } else {
        None
    }
}

/// Resolve a plaintext RPC token to an active record (hash lookup + expiry/disabled check).
pub(super) async fn resolve_token(
    state: &AppState,
    secret: &str,
    ip: &str,
    now: i64,
) -> Result<TokenRecord, CallError> {
    if secret.is_empty() {
        return Err(CallError::unauthorized());
    }
    let hash = tokens::hash_secret(secret);
    let record = match tokens::find_by_hash(&state.db, &hash).await {
        Ok(record) => record,
        Err(error) => {
            tracing::error!(%error, "RPC token lookup failed");
            return Err(CallError::new(
                -32603,
                "Internal error",
                false,
                "token lookup failed",
            ));
        }
    };
    let Some(record) = record else {
        return Err(CallError::unauthorized());
    };
    if record.is_disabled() {
        return Err(CallError::token_invalid(&record, false));
    }
    if record.is_expired(now) {
        return Err(CallError::token_invalid(&record, true));
    }
    tokens::touch_last_used(&state.db, &record, ip, now).await;
    Ok(record)
}

/// Remove a leading `token:<secret>` parameter and return the secret.
pub(super) fn take_token_param(params: &mut Vec<Value>) -> Option<String> {
    match params.first().and_then(Value::as_str) {
        Some(first) if first.starts_with("token:") => {
            let secret = first["token:".len()..].to_string();
            params.remove(0);
            Some(secret)
        }
        _ => None,
    }
}
