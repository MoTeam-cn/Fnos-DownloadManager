//! JSON-RPC error type and response envelope helpers.

#![allow(clippy::result_large_err)]

use serde_json::{json, Map, Value};

use crate::engine::EngineError;
use crate::tokens::TokenRecord;

#[derive(Debug)]
pub(super) struct CallError {
    pub(super) code: i64,
    pub(super) message: String,
    pub(super) data: Option<Value>,
    pub(super) denied: bool,
    pub(super) note: String,
    pub(super) token_name: Option<String>,
    pub(super) token_id: Option<String>,
}

impl CallError {
    pub(super) fn new(code: i64, message: impl Into<String>, denied: bool, note: &str) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
            denied,
            note: note.to_string(),
            token_name: None,
            token_id: None,
        }
    }

    pub(super) fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(-32602, message, false, "invalid params")
    }

    pub(super) fn unauthorized() -> Self {
        Self::new(-32001, "Unauthorized", true, "unauthorized")
    }

    pub(super) fn token_invalid(record: &TokenRecord, expired: bool) -> Self {
        let mut error = Self::new(
            -32002,
            "Token expired or disabled",
            true,
            if expired {
                "token expired"
            } else {
                "token disabled"
            },
        );
        error.token_name = Some(record.name.clone());
        error.token_id = Some(record.id.clone());
        error
    }

    pub(super) fn forbidden(scope: &str) -> Self {
        let mut error = Self::new(
            -32003,
            format!("Forbidden: requires scope {scope}"),
            true,
            &format!("requires scope {scope}"),
        );
        error.data = Some(json!({ "requiredScope": scope }));
        error
    }

    pub(super) fn directory() -> Self {
        Self::new(
            -32004,
            "Directory not allowed",
            true,
            "directory not allowed",
        )
    }

    pub(super) fn method_not_found(method: &str) -> Self {
        Self::new(
            -32601,
            format!("Method not found: {method}"),
            false,
            "method not found",
        )
    }

    pub(super) fn engine(error: EngineError) -> Self {
        match error {
            EngineError::NotRunning => {
                Self::new(-32603, "下载引擎尚未就绪", false, "engine unavailable")
            }
            EngineError::Rpc { code, message } => Self::new(code, message, false, "engine error"),
            EngineError::Transport(_) => {
                Self::new(-32603, "下载引擎通信失败", false, "engine transport error")
            }
        }
    }
}

pub(super) fn error_object(error: &CallError) -> Value {
    let mut map = Map::new();
    map.insert("code".into(), Value::from(error.code));
    map.insert("message".into(), Value::String(error.message.clone()));
    if let Some(data) = &error.data {
        map.insert("data".into(), data.clone());
    }
    Value::Object(map)
}

pub(super) fn rpc_success_value(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub(super) fn rpc_error_value(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

pub(super) fn rpc_error_from(id: Value, error: &CallError) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": error_object(error) })
}

pub(super) fn outcome_and_note(
    result: &Result<Value, CallError>,
) -> (&'static str, Option<String>) {
    match result {
        Ok(_) => ("ok", None),
        Err(error) => (
            if error.denied { "denied" } else { "error" },
            Some(format!("{} · {}", error.note, error.code)),
        ),
    }
}
