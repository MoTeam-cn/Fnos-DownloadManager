//! Authorized method dispatch for the JSON-RPC gateway.

#![allow(clippy::result_large_err)]

use serde_json::Value;

use crate::settings;
use crate::state::AppState;
use crate::tokens::TokenRecord;

use super::add::{add_metalink_via_rpc, add_torrent_via_rpc, add_uri_via_rpc};
use super::error::CallError;
use super::options::{
    filter_option_object, settings_option_error, token_dir_roots, validate_change_options,
};
use super::policy::{is_mutating, policy_for, scope_for, Policy};

pub(super) async fn call_engine(
    state: &AppState,
    method: &str,
    params: Vec<Value>,
) -> Result<Value, CallError> {
    state
        .engine
        .call(method, params)
        .await
        .map_err(CallError::engine)
}

pub(super) async fn execute_allowed(
    state: &AppState,
    method: &str,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let token_dirs = token_dir_roots(token);
    let authorized = &state.authorized_dirs();
    match method {
        "aria2.getVersion" => call_engine(state, method, params).await,
        "aria2.getGlobalOption" => {
            let result = call_engine(state, method, params).await?;
            Ok(filter_option_object(result))
        }
        "aria2.getOption" => {
            if params.is_empty() {
                return Err(CallError::invalid_params("getOption requires a gid"));
            }
            let result = call_engine(state, method, params).await?;
            Ok(filter_option_object(result))
        }
        "aria2.addUri" => add_uri_via_rpc(state, params, token, now).await,
        "aria2.addTorrent" => add_torrent_via_rpc(state, params, token, now).await,
        "aria2.addMetalink" => add_metalink_via_rpc(state, params, token, now).await,
        "aria2.changeGlobalOption" => {
            let mut iter = params.into_iter();
            let Some(Value::Object(mut options)) = iter.next() else {
                return Err(CallError::invalid_params(
                    "changeGlobalOption expects [options]",
                ));
            };
            if iter.next().is_some() {
                return Err(CallError::invalid_params(
                    "changeGlobalOption received too many params",
                ));
            }
            validate_change_options(&mut options, authorized, &token_dirs)?;
            // Validate the settings-mappable subset BEFORE touching the engine, so a value we
            // cannot persist is never applied. Nothing is written to app_settings until aria2's
            // changeGlobalOption succeeds; only then are the mapped fields saved.
            let next_settings = match settings::settings_patch_from_rpc_global_options(&options) {
                Ok(None) => None,
                Ok(Some(patch)) => {
                    let saved =
                        settings::load_settings(&state.db, authorized, state.config.listen.port())
                            .await;
                    match settings::apply_patch(&saved, &patch, authorized) {
                        Ok(next) => Some(next),
                        Err(fields) => return Err(settings_option_error(&fields)),
                    }
                }
                Err(fields) => return Err(settings_option_error(&fields)),
            };
            let result = call_engine(
                state,
                "aria2.changeGlobalOption",
                vec![Value::Object(options)],
            )
            .await?;
            if let Some(next) = next_settings {
                if let Err(error) = settings::save_settings(&state.db, &next).await {
                    // The engine already accepted the change; report the persistence failure
                    // instead of returning OK with a stale settings row.
                    tracing::error!(%error, "failed to persist settings after aria2.changeGlobalOption");
                    return Err(CallError::new(
                        -32603,
                        "下载引擎已应用选项，但保存设置失败",
                        false,
                        "settings persist failed",
                    ));
                }
            }
            state.hub.notify();
            Ok(result)
        }
        "aria2.changeOption" => {
            let mut iter = params.into_iter();
            let Some(Value::String(gid)) = iter.next() else {
                return Err(CallError::invalid_params(
                    "changeOption expects [gid, options]",
                ));
            };
            let Some(Value::Object(mut options)) = iter.next() else {
                return Err(CallError::invalid_params(
                    "changeOption expects [gid, options]",
                ));
            };
            if iter.next().is_some() {
                return Err(CallError::invalid_params(
                    "changeOption received too many params",
                ));
            }
            validate_change_options(&mut options, authorized, &token_dirs)?;
            let result = call_engine(
                state,
                "aria2.changeOption",
                vec![Value::String(gid), Value::Object(options)],
            )
            .await?;
            state.hub.notify();
            Ok(result)
        }
        "aria2.changePosition" | "aria2.changeUri" => {
            if params.len() < 2 {
                return Err(CallError::invalid_params("invalid params"));
            }
            let result = call_engine(state, method, params).await?;
            state.hub.notify();
            Ok(result)
        }
        _ => {
            let mutating = is_mutating(method);
            let result = call_engine(state, method, params).await?;
            if mutating {
                state.hub.notify();
            }
            Ok(result)
        }
    }
}

pub(super) async fn authorize_and_execute(
    state: &AppState,
    method: &str,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let policy = policy_for(method);
    if policy == Policy::Hidden {
        return Err(CallError::method_not_found(method));
    }
    if let Some(scope) = scope_for(policy) {
        match token {
            None => return Err(CallError::unauthorized()),
            Some(record) if !record.scopes.iter().any(|item| item == scope) => {
                return Err(CallError::forbidden(scope));
            }
            _ => {}
        }
    }
    execute_allowed(state, method, params, token, now).await
}
