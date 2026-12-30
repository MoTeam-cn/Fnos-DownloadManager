//! `/api/tokens` CRUD (Bearer-protected): create/rotate show the secret exactly once;
//! only SHA-256 is stored. Token operations are written to the audit log.

use std::net::IpAddr;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::audit::{self, AuditEntry};
use crate::clock::format_rfc3339;
use crate::error::AppError;
use crate::extract::{ApiJson, ClientIp};
use crate::state::AppState;
use crate::tokens::{self, ApiToken, TokenPatch, TokenRecord};

#[derive(Debug, Serialize, Deserialize)]
pub struct TokensPayload {
    pub tokens: Vec<ApiToken>,
    pub activity: Vec<AuditEntry>,
}

#[derive(Debug, Deserialize)]
pub struct TokenCreateInput {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub allowed_dirs: Vec<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TokenSecretResult {
    pub token: ApiToken,
    pub secret: String,
}

fn ip_text(ip: IpAddr) -> String {
    ip.to_string()
}

fn json_list(values: &[String]) -> String {
    serde_json::to_string(values).unwrap_or_else(|_| "[]".to_string())
}

/// GET /api/tokens -> {tokens, activity} (tokens newest first, activity newest first, max 100).
pub async fn list_tokens(State(state): State<AppState>) -> Result<Json<TokensPayload>, AppError> {
    let tokens = tokens::list_tokens(&state.db)
        .await
        .map_err(AppError::internal)?;
    let activity = audit::recent(&state.db).await;
    Ok(Json(TokensPayload { tokens, activity }))
}

/// POST /api/tokens -> {token, secret}; plaintext is returned only here.
pub async fn create_token(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(input): ApiJson<TokenCreateInput>,
) -> Result<Json<TokenSecretResult>, AppError> {
    let now = state.clock.now_unix();
    let validated = tokens::validate_token_create(
        &input.name,
        &input.scopes,
        &input.allowed_dirs,
        input.expires_at.as_deref(),
        &state.config.authorized_dirs,
        now,
    )
    .map_err(AppError::validation)?;
    let id = tokens::generate_token_id();
    let secret = tokens::generate_secret();
    let prefix = tokens::secret_prefix(&secret);
    let hash = tokens::hash_secret(&secret);
    let created_at = format_rfc3339(now);
    sqlx::query(
        "INSERT INTO api_tokens (id, name, token_prefix, token_hash, scopes, allowed_dirs, \
         expires_at, last_used_at, last_used_ip, created_at, revoked_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, NULL, NULL, ?, NULL)",
    )
    .bind(&id)
    .bind(&validated.name)
    .bind(&prefix)
    .bind(&hash)
    .bind(json_list(&validated.scopes))
    .bind(json_list(&validated.allowed_dirs))
    .bind(&validated.expires_at)
    .bind(&created_at)
    .execute(&state.db)
    .await
    .map_err(AppError::internal)?;

    let token = ApiToken {
        id: id.clone(),
        name: validated.name.clone(),
        token_prefix: prefix,
        scopes: validated.scopes,
        allowed_dirs: validated.allowed_dirs,
        expires_at: validated.expires_at,
        last_used_at: None,
        last_used_ip: None,
        created_at,
        disabled: false,
    };
    audit::record(
        &state.db,
        now,
        "token",
        "ok",
        "token.create",
        Some(&id),
        Some(&validated.name),
        &ip_text(ip),
        Some(&format!("创建凭据「{}」", validated.name)),
    )
    .await;
    Ok(Json(TokenSecretResult { token, secret }))
}

/// POST /api/tokens/:id/rotate -> {token, secret}; old secret stops working immediately.
pub async fn rotate_token(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Result<Json<TokenSecretResult>, AppError> {
    let now = state.clock.now_unix();
    let Some(record) = tokens::find_by_id(&state.db, &id)
        .await
        .map_err(AppError::internal)?
    else {
        return Err(AppError::not_found_code(
            "token_not_found",
            "凭据不存在或已被删除。",
        ));
    };
    if record.is_disabled() {
        return Err(AppError::conflict(
            "token_disabled",
            "凭据已禁用，无法轮换；请先启用该凭据。",
        ));
    }
    let secret = tokens::generate_secret();
    let prefix = tokens::secret_prefix(&secret);
    let hash = tokens::hash_secret(&secret);
    // Expired credentials get a fresh 30-day window on rotate (mirrors the mock).
    let expires_at = if record.is_expired(now) {
        Some(format_rfc3339(now + 30 * 24 * 60 * 60))
    } else {
        record.expires_at.clone()
    };
    sqlx::query(
        "UPDATE api_tokens SET token_prefix = ?, token_hash = ?, expires_at = ?, \
         last_used_at = NULL, last_used_ip = NULL WHERE id = ?",
    )
    .bind(&prefix)
    .bind(&hash)
    .bind(&expires_at)
    .bind(&id)
    .execute(&state.db)
    .await
    .map_err(AppError::internal)?;

    let mut token = record.to_api();
    token.token_prefix = prefix;
    token.expires_at = expires_at;
    token.last_used_at = None;
    token.last_used_ip = None;
    audit::record(
        &state.db,
        now,
        "token",
        "ok",
        "token.rotate",
        Some(&id),
        Some(&record.name),
        &ip_text(ip),
        Some(&format!("轮换凭据「{}」", record.name)),
    )
    .await;
    Ok(Json(TokenSecretResult { token, secret }))
}

/// PATCH /api/tokens/:id -> updated ApiToken. Supports disabled / name / scopes /
/// allowed_dirs / expires_at (null clears).
pub async fn patch_token(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    ApiJson(patch): ApiJson<TokenPatch>,
) -> Result<Json<ApiToken>, AppError> {
    let now = state.clock.now_unix();
    let Some(record) = tokens::find_by_id(&state.db, &id)
        .await
        .map_err(AppError::internal)?
    else {
        return Err(AppError::not_found_code(
            "token_not_found",
            "凭据不存在或已被删除。",
        ));
    };
    let (validated, disabled) =
        tokens::apply_token_patch(&record, &patch, &state.config.authorized_dirs, now)
            .map_err(AppError::validation)?;
    let new_revoked_at: Option<String> = match disabled {
        Some(true) => Some(
            record
                .revoked_at
                .clone()
                .unwrap_or_else(|| format_rfc3339(now)),
        ),
        Some(false) => None,
        None => record.revoked_at.clone(),
    };
    sqlx::query(
        "UPDATE api_tokens SET name = ?, scopes = ?, allowed_dirs = ?, expires_at = ?, \
         revoked_at = ? WHERE id = ?",
    )
    .bind(&validated.name)
    .bind(json_list(&validated.scopes))
    .bind(json_list(&validated.allowed_dirs))
    .bind(&validated.expires_at)
    .bind(&new_revoked_at)
    .bind(&id)
    .execute(&state.db)
    .await
    .map_err(AppError::internal)?;

    let mut token = record.to_api();
    token.name = validated.name.clone();
    token.scopes = validated.scopes;
    token.allowed_dirs = validated.allowed_dirs;
    token.expires_at = validated.expires_at;
    token.disabled = new_revoked_at.is_some();

    let (method, note) = match disabled {
        Some(true) => ("token.disable", format!("禁用凭据「{}」", validated.name)),
        Some(false) => ("token.enable", format!("启用凭据「{}」", validated.name)),
        None => ("token.update", format!("更新凭据「{}」", validated.name)),
    };
    audit::record(
        &state.db,
        now,
        "token",
        "ok",
        method,
        Some(&id),
        Some(&validated.name),
        &ip_text(ip),
        Some(&note),
    )
    .await;
    Ok(Json(token))
}

/// DELETE /api/tokens/:id -> 204. The credential is removed from the audit "token_name"
/// snapshot only via existing rows; later auth attempts with it become Unauthorized.
pub async fn delete_token(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    let now = state.clock.now_unix();
    let Some(record): Option<TokenRecord> = tokens::find_by_id(&state.db, &id)
        .await
        .map_err(AppError::internal)?
    else {
        return Err(AppError::not_found_code(
            "token_not_found",
            "凭据不存在或已被删除。",
        ));
    };
    sqlx::query("DELETE FROM api_tokens WHERE id = ?")
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(AppError::internal)?;
    audit::record(
        &state.db,
        now,
        "token",
        "ok",
        "token.delete",
        Some(&id),
        Some(&record.name),
        &ip_text(ip),
        Some(&format!("删除凭据「{}」", record.name)),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
