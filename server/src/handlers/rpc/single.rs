//! Single-request JSON-RPC handling: auth, scope checks, audit and response envelope.

use serde_json::Value;

use crate::state::AppState;
use crate::tokens::TokenRecord;

use super::audit::{audit_call, resolve_token, take_token_param};
use super::error::{
    outcome_and_note, rpc_error_from, rpc_error_value, rpc_success_value, CallError,
};
use super::execute::authorize_and_execute;
use super::multicall::handle_multicall;

pub(super) async fn handle_single(
    state: &AppState,
    bearer: Option<&str>,
    request: &Value,
    ip: &str,
    now: i64,
) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let Some(object) = request.as_object() else {
        return rpc_error_value(Value::Null, -32600, "Invalid Request", None);
    };
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return rpc_error_value(id, -32600, "Invalid Request: missing method", None);
    };
    let params_value = object
        .get("params")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let Some(params_array) = params_value.as_array() else {
        return rpc_error_value(id, -32600, "Invalid Request: params must be an array", None);
    };
    let log_method: String = method.chars().take(100).collect();
    if method == "system.multicall" {
        return handle_multicall(state, bearer, id, params_array.clone(), ip, now).await;
    }

    let mut params = params_array.clone();
    let mut candidate = take_token_param(&mut params);
    if candidate.is_none() {
        candidate = bearer.map(str::to_string);
    }
    let (token, token_error): (Option<TokenRecord>, Option<CallError>) = match candidate.as_deref()
    {
        None => (None, None),
        Some(secret) => match resolve_token(state, secret, ip, now).await {
            Ok(record) => (Some(record), None),
            Err(error) => (None, Some(error)),
        },
    };
    let result = if let Some(error) = token_error {
        Err(error)
    } else {
        authorize_and_execute(state, method, params, token.as_ref(), now).await
    };
    let (outcome, note) = outcome_and_note(&result);
    let (audit_name, audit_id): (Option<String>, Option<String>) = match (&token, &result) {
        (Some(record), _) => (Some(record.name.clone()), Some(record.id.clone())),
        (None, Err(error)) => (error.token_name.clone(), error.token_id.clone()),
        _ => (None, None),
    };
    audit_call(
        state,
        now,
        ip,
        &log_method,
        outcome,
        audit_name.as_deref(),
        audit_id.as_deref(),
        note.as_deref(),
    )
    .await;
    match result {
        Ok(value) => rpc_success_value(id, value),
        Err(error) => rpc_error_from(id, &error),
    }
}
