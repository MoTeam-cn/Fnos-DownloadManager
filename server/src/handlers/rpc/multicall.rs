//! `system.multicall` handling: per-subcall auth, scope checks, audit and responses.

use serde_json::{json, Value};

use crate::state::AppState;
use crate::tokens::TokenRecord;

use super::audit::{audit_call, resolve_token, take_token_param};
use super::error::{
    error_object, outcome_and_note, rpc_error_from, rpc_error_value, rpc_success_value,
};
use super::execute::authorize_and_execute;

pub(super) async fn handle_multicall(
    state: &AppState,
    bearer: Option<&str>,
    id: Value,
    params: Vec<Value>,
    ip: &str,
    now: i64,
) -> Value {
    let mut params = params;
    let mut outer_candidate = take_token_param(&mut params);
    if outer_candidate.is_none() {
        outer_candidate = bearer.map(str::to_string);
    }
    let outer_token: Option<TokenRecord> = match outer_candidate.as_deref() {
        None => None,
        Some(secret) => match resolve_token(state, secret, ip, now).await {
            Ok(record) => Some(record),
            Err(error) => {
                audit_call(
                    state,
                    now,
                    ip,
                    "system.multicall",
                    if error.denied { "denied" } else { "error" },
                    error.token_name.as_deref(),
                    error.token_id.as_deref(),
                    Some(&format!("{} · {}", error.note, error.code)),
                )
                .await;
                return rpc_error_from(id, &error);
            }
        },
    };
    if params.len() != 1 || !params[0].is_array() {
        audit_call(
            state,
            now,
            ip,
            "system.multicall",
            "error",
            outer_token.as_ref().map(|record| record.name.as_str()),
            outer_token.as_ref().map(|record| record.id.as_str()),
            Some("invalid params · -32602"),
        )
        .await;
        return rpc_error_value(
            id,
            -32602,
            "system.multicall expects [[{methodName, params}...]]",
            None,
        );
    }
    let subcalls = params[0].as_array().cloned().unwrap_or_default();
    let mut responses: Vec<Value> = Vec::with_capacity(subcalls.len());
    for subcall in subcalls {
        let Some(object) = subcall.as_object() else {
            responses.push(json!({"error": {"code": -32600, "message": "Invalid Request"}}));
            continue;
        };
        let Some(sub_method) = object
            .get("methodName")
            .or_else(|| object.get("method"))
            .and_then(Value::as_str)
        else {
            responses.push(json!({"error": {"code": -32600, "message": "Invalid Request: missing methodName"}}));
            continue;
        };
        let sub_method_log: String = sub_method.chars().take(100).collect();
        let mut sub_params: Vec<Value> = match object.get("params") {
            None => Vec::new(),
            Some(Value::Array(values)) => values.clone(),
            Some(_) => {
                audit_call(
                    state,
                    now,
                    ip,
                    &sub_method_log,
                    "error",
                    outer_token.as_ref().map(|record| record.name.as_str()),
                    outer_token.as_ref().map(|record| record.id.as_str()),
                    Some("invalid params · -32602"),
                )
                .await;
                responses
                    .push(json!({"error": {"code": -32602, "message": "params must be an array"}}));
                continue;
            }
        };
        let mut sub_candidate = take_token_param(&mut sub_params);
        let sub_token: Option<TokenRecord> = if let Some(secret) = sub_candidate.take() {
            match resolve_token(state, &secret, ip, now).await {
                Ok(record) => Some(record),
                Err(error) => {
                    audit_call(
                        state,
                        now,
                        ip,
                        &sub_method_log,
                        if error.denied { "denied" } else { "error" },
                        error.token_name.as_deref(),
                        error.token_id.as_deref(),
                        Some(&format!("{} · {}", error.note, error.code)),
                    )
                    .await;
                    responses.push(json!({ "error": error_object(&error) }));
                    continue;
                }
            }
        } else {
            outer_token.clone()
        };
        let result =
            authorize_and_execute(state, sub_method, sub_params, sub_token.as_ref(), now).await;
        let (outcome, note) = outcome_and_note(&result);
        audit_call(
            state,
            now,
            ip,
            &sub_method_log,
            outcome,
            sub_token.as_ref().map(|record| record.name.as_str()),
            sub_token.as_ref().map(|record| record.id.as_str()),
            note.as_deref(),
        )
        .await;
        match result {
            Ok(value) => responses.push(Value::Array(vec![value])),
            Err(error) => responses.push(json!({ "error": error_object(&error) })),
        }
    }
    rpc_success_value(id, Value::Array(responses))
}
