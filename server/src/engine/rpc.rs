//! Minimal aria2 JSON-RPC client used for every internal call (sidecar supervision, REST,
//! `/jsonrpc` forwarding). The internal `rpc-secret` is always passed as `params[0]` and is
//! never exposed to clients, argv or logs.

use std::fmt;
use std::time::Duration;

use serde_json::{json, Value};

/// Internal endpoint: loopback URL + aria2 `rpc-secret`. `Debug` redacts the secret.
#[derive(Clone)]
pub struct Endpoint {
    pub url: String,
    pub secret: String,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint")
            .field("url", &self.url)
            .field("secret", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum EngineError {
    #[error("下载引擎尚未就绪")]
    NotRunning,
    #[error("{message}")]
    Rpc { code: i64, message: String },
    #[error("下载引擎通信失败：{0}")]
    Transport(String),
}

impl EngineError {
    pub fn rpc_code(&self) -> Option<i64> {
        match self {
            EngineError::Rpc { code, .. } => Some(*code),
            _ => None,
        }
    }

    /// aria2 reports an unknown GID with a message like "GID#... is not found".
    pub fn is_not_found(&self) -> bool {
        match self {
            EngineError::Rpc { message, .. } => {
                let lower = message.to_ascii_lowercase();
                lower.contains("not found") || lower.contains("is not found")
            }
            _ => false,
        }
    }

    pub fn message(&self) -> String {
        self.to_string()
    }
}

/// One JSON-RPC call against aria2. Adds `token:<internal secret>` as the first param.
pub async fn call_raw(
    http: &reqwest::Client,
    endpoint: &Endpoint,
    method: &str,
    params: Vec<Value>,
    timeout: Duration,
) -> Result<Value, EngineError> {
    let mut full_params: Vec<Value> = Vec::with_capacity(params.len() + 1);
    full_params.push(Value::String(format!("token:{}", endpoint.secret)));
    full_params.extend(params);
    let body = json!({
        "jsonrpc": "2.0",
        "id": "modl",
        "method": method,
        "params": full_params,
    });
    let response = http
        .post(&endpoint.url)
        .timeout(timeout)
        .json(&body)
        .send()
        .await
        .map_err(|error| EngineError::Transport(error.to_string()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| EngineError::Transport(error.to_string()))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| {
        EngineError::Transport(format!("HTTP {status}: invalid JSON response: {error}"))
    })?;
    if let Some(error) = value.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(-1);
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("aria2 RPC error")
            .to_string();
        return Err(EngineError::Rpc { code, message });
    }
    if !status.is_success() {
        return Err(EngineError::Transport(format!(
            "aria2 returned HTTP {status}"
        )));
    }
    value
        .get("result")
        .cloned()
        .ok_or_else(|| EngineError::Transport("aria2 response has no result".to_string()))
}
