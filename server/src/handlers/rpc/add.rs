//! RPC add methods (`addUri`, `addTorrent`, `addMetalink`) with directory confinement.

#![allow(clippy::result_large_err)]

use serde_json::{json, Map, Value};

use crate::paths;
use crate::state::AppState;
use crate::tasks;
use crate::tokens::TokenRecord;

use super::error::CallError;
use super::execute::call_engine;
use super::options::{resolve_rpc_add_dir, token_dir_roots, validate_add_option_keys};

pub(super) async fn add_uri_via_rpc(
    state: &AppState,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let mut iter = params.into_iter();
    let Some(Value::Array(urls_value)) = iter.next() else {
        return Err(CallError::invalid_params("addUri expects [urls, options?]"));
    };
    if urls_value.is_empty() {
        return Err(CallError::invalid_params(
            "addUri requires at least one URI",
        ));
    }
    let mut urls: Vec<String> = Vec::with_capacity(urls_value.len());
    for value in urls_value {
        let Some(uri) = value.as_str() else {
            return Err(CallError::invalid_params("urls must be strings"));
        };
        if uri.trim().is_empty() {
            return Err(CallError::invalid_params("urls must not be empty"));
        }
        urls.push(uri.to_string());
    }
    let mut options: Map<String, Value> = match iter.next() {
        Some(Value::Object(map)) => map,
        None => Map::new(),
        Some(_) => return Err(CallError::invalid_params("options must be an object")),
    };
    if iter.next().is_some() {
        return Err(CallError::invalid_params("addUri received too many params"));
    }
    let token_dirs = token_dir_roots(token);
    let dir = resolve_rpc_add_dir(
        options.get("dir"),
        token,
        &state.authorized_dirs(),
        &token_dirs,
    )?;
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    validate_add_option_keys(&options)?;
    let options_json = serde_json::to_string(&Value::Object(options.clone())).ok();
    let result = call_engine(
        state,
        "aria2.addUri",
        vec![json!(urls), Value::Object(options)],
    )
    .await?;
    if let Some(gid) = result.as_str() {
        let source = urls
            .first()
            .and_then(|uri| tasks::source_kind_for_uri(uri))
            .unwrap_or("http");
        tasks::record_task_meta(&state.db, gid, now, Some(source), options_json.as_deref()).await;
        state.hub.notify();
    }
    Ok(result)
}

pub(super) async fn add_torrent_via_rpc(
    state: &AppState,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let mut iter = params.into_iter();
    let Some(Value::String(torrent)) = iter.next() else {
        return Err(CallError::invalid_params(
            "addTorrent expects [torrent(base64), uris?, options?]",
        ));
    };
    if torrent.is_empty() {
        return Err(CallError::invalid_params("torrent must not be empty"));
    }
    let (uris, mut options): (Vec<Value>, Map<String, Value>) = match iter.next() {
        None => (Vec::new(), Map::new()),
        Some(Value::Array(uris)) => match iter.next() {
            None => (uris, Map::new()),
            Some(Value::Object(map)) => (uris, map),
            Some(_) => return Err(CallError::invalid_params("options must be an object")),
        },
        Some(Value::Object(map)) => (Vec::new(), map),
        Some(_) => return Err(CallError::invalid_params("uris must be an array")),
    };
    if iter.next().is_some() {
        return Err(CallError::invalid_params(
            "addTorrent received too many params",
        ));
    }
    let token_dirs = token_dir_roots(token);
    let dir = resolve_rpc_add_dir(
        options.get("dir"),
        token,
        &state.authorized_dirs(),
        &token_dirs,
    )?;
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    validate_add_option_keys(&options)?;
    let options_json = serde_json::to_string(&Value::Object(options.clone())).ok();
    let result = call_engine(
        state,
        "aria2.addTorrent",
        vec![
            Value::String(torrent),
            Value::Array(uris),
            Value::Object(options),
        ],
    )
    .await?;
    if let Some(gid) = result.as_str() {
        tasks::record_task_meta(
            &state.db,
            gid,
            now,
            Some("torrent"),
            options_json.as_deref(),
        )
        .await;
        state.hub.notify();
    }
    Ok(result)
}

pub(super) async fn add_metalink_via_rpc(
    state: &AppState,
    params: Vec<Value>,
    token: Option<&TokenRecord>,
    now: i64,
) -> Result<Value, CallError> {
    let mut iter = params.into_iter();
    let Some(Value::String(metalink)) = iter.next() else {
        return Err(CallError::invalid_params(
            "addMetalink expects [metalink(base64), options?]",
        ));
    };
    if metalink.is_empty() {
        return Err(CallError::invalid_params("metalink must not be empty"));
    }
    let mut options: Map<String, Value> = match iter.next() {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        Some(_) => return Err(CallError::invalid_params("options must be an object")),
    };
    if iter.next().is_some() {
        return Err(CallError::invalid_params(
            "addMetalink received too many params",
        ));
    }
    let token_dirs = token_dir_roots(token);
    let dir = resolve_rpc_add_dir(
        options.get("dir"),
        token,
        &state.authorized_dirs(),
        &token_dirs,
    )?;
    options.insert("dir".to_string(), Value::String(paths::display_path(&dir)));
    validate_add_option_keys(&options)?;
    let options_json = serde_json::to_string(&Value::Object(options.clone())).ok();
    let result = call_engine(
        state,
        "aria2.addMetalink",
        vec![Value::String(metalink), Value::Object(options)],
    )
    .await?;
    if let Some(gids) = result.as_array() {
        for gid in gids {
            if let Some(gid) = gid.as_str() {
                tasks::record_task_meta(
                    &state.db,
                    gid,
                    now,
                    Some("torrent"),
                    options_json.as_deref(),
                )
                .await;
            }
        }
    }
    state.hub.notify();
    Ok(result)
}
