//! Client for fnOS's local open-API gateway (view the shared directories authorized for this app).
//!
//! The in-app directory picker (`@trimjs/web-app`'s `pickSharedFile`) runs in the WebView and
//! writes the fnOS shared-access authorization. The filesystem allow-list used by the Rust server
//! must then be refreshed from fnOS, not from the process' startup environment (which only
//! changes after a restart). This mirrors the mechanism used by fnos-motrix.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[cfg(unix)]
use http_body_util::{BodyExt, Full};
#[cfg(unix)]
use hyper::body::Bytes;
#[cfg(unix)]
use hyper::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, HOST};
#[cfg(unix)]
use hyper::{Method, Request};
#[cfg(unix)]
use hyper_util::rt::TokioIo;
use serde::Deserialize;
#[cfg(unix)]
use tokio::net::UnixStream;
#[cfg(unix)]
use tokio::time::timeout;

use crate::paths;

pub const GATEWAY_SOCKET_PATH: &str = "/var/run/trim_open_gateway_apiscope.socket";
const GATEWAY_HTTP_PATH: &str = "/api/v1/trimapp";
const SHARED_FOLDERS_REQUEST: &str = "trim.file.getSharedAccessibleFolders";
const APP_NAME: &str = "modl";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
#[cfg(unix)]
static REQUEST_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FnosGatewayError {
    TokenMissing,
    TokenInvalid,
    SocketUnavailable,
    Timeout,
    Transport,
    ResponseTooLarge,
    Rejected {
        http_status: Option<u16>,
        code: Option<i64>,
    },
    InvalidResponse,
    InvalidPath(String),
}

impl fmt::Display for FnosGatewayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TokenMissing => {
                f.write_str("fnOS 未注入开放 API Token，请从飞牛桌面或手机 App 打开 MoDL")
            }
            Self::TokenInvalid => f.write_str("fnOS 开放 API Token 格式无效"),
            Self::SocketUnavailable => f.write_str("fnOS 开放 API Socket 不可访问"),
            Self::Timeout => f.write_str("fnOS 开放 API 在 5 秒内未响应"),
            Self::Transport => f.write_str("调用 fnOS 开放 API 时发生传输错误"),
            Self::ResponseTooLarge => f.write_str("fnOS 开放 API 响应超过大小限制"),
            Self::Rejected { http_status, code } => write!(
                f,
                "fnOS 开放 API 拒绝请求（HTTP {}，业务码 {}）",
                http_status
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "未知".to_string()),
                code.map(|v| v.to_string())
                    .unwrap_or_else(|| "未知".to_string())
            ),
            Self::InvalidResponse => f.write_str("fnOS 开放 API 返回了无效响应"),
            Self::InvalidPath(path) => write!(f, "fnOS 返回了无效的授权目录：{path}"),
        }
    }
}

#[cfg(unix)]
#[derive(Debug, Deserialize)]
struct GatewayEnvelope {
    code: i64,
    #[serde(rename = "msg")]
    _message: String,
    data: Option<serde_json::Value>,
}

#[cfg(unix)]
#[derive(Debug, Deserialize)]
struct SharedFoldersData {
    paths: Vec<String>,
}

#[cfg(unix)]
struct GatewayResponse {
    http_status: u16,
    data: serde_json::Value,
}

/// Ask the fnOS gateway for the shared directories currently authorized for MoDL.
///
/// Returns cleaned absolute paths (deduplicated, no `..`). The caller decides whether to
/// replace the live allow-list; an error leaves the previous allow-list untouched.
pub async fn fetch_shared_accessible_dirs() -> Result<Vec<PathBuf>, FnosGatewayError> {
    #[cfg(not(unix))]
    {
        return Err(FnosGatewayError::SocketUnavailable);
    }
    #[cfg(unix)]
    {
        let token = std::env::var("TRIM_API_TOKEN").ok();
        let token = validate_token(token.as_deref())?;
        let response = timeout(REQUEST_TIMEOUT, request(token))
            .await
            .map_err(|_| FnosGatewayError::Timeout)??;
        let data = serde_json::from_value::<SharedFoldersData>(response.data)
            .map_err(|_| FnosGatewayError::InvalidResponse)?;
        let mut dirs: Vec<PathBuf> = Vec::with_capacity(data.paths.len());
        for raw in data.paths {
            let cleaned = paths::clean_absolute(&raw)
                .ok_or_else(|| FnosGatewayError::InvalidPath(raw.clone()))?;
            if !dirs.contains(&cleaned) {
                dirs.push(cleaned);
            }
        }
        tracing::debug!(
            http_status = response.http_status,
            count = dirs.len(),
            "refreshed fnOS shared directories"
        );
        Ok(dirs)
    }
}

#[cfg(unix)]
async fn request(token: &str) -> Result<GatewayResponse, FnosGatewayError> {
    let stream = UnixStream::connect(GATEWAY_SOCKET_PATH)
        .await
        .map_err(classify_socket_error)?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| FnosGatewayError::Transport)?;
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let body = serde_json::to_vec(&serde_json::json!({
        "reqId": format!("modl-{}-{}", std::process::id(), REQUEST_ID.fetch_add(1, Ordering::Relaxed)),
        "req": SHARED_FOLDERS_REQUEST,
        "appName": APP_NAME,
        "data": {}
    }))
    .map_err(|_| FnosGatewayError::InvalidResponse)?;
    let request = Request::builder()
        .method(Method::POST)
        .uri(GATEWAY_HTTP_PATH)
        .header(HOST, "localhost")
        .header(CONTENT_TYPE, "application/json")
        .header(CONTENT_LENGTH, body.len())
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Full::new(Bytes::from(body)))
        .map_err(|_| FnosGatewayError::TokenInvalid)?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|_| FnosGatewayError::Transport)?;
    let http_status = response.status().as_u16();
    let response_body = read_limited_body(response.into_body(), MAX_RESPONSE_BYTES).await?;
    let envelope = serde_json::from_slice::<GatewayEnvelope>(&response_body);
    if !(200..=299).contains(&http_status) {
        return Err(FnosGatewayError::Rejected {
            http_status: Some(http_status),
            code: envelope.ok().map(|value| value.code),
        });
    }
    let envelope = envelope.map_err(|_| FnosGatewayError::InvalidResponse)?;
    if envelope.code != 0 {
        return Err(FnosGatewayError::Rejected {
            http_status: Some(http_status),
            code: Some(envelope.code),
        });
    }
    let data = envelope.data.ok_or(FnosGatewayError::InvalidResponse)?;
    Ok(GatewayResponse { http_status, data })
}

fn validate_token(token: Option<&str>) -> Result<&str, FnosGatewayError> {
    let token = token.ok_or(FnosGatewayError::TokenMissing)?;
    if token.is_empty() || token.trim() != token || token.contains(['\r', '\n']) {
        return Err(FnosGatewayError::TokenInvalid);
    }
    Ok(token)
}

#[cfg(unix)]
fn classify_socket_error(error: std::io::Error) -> FnosGatewayError {
    match error.kind() {
        std::io::ErrorKind::NotFound
        | std::io::ErrorKind::PermissionDenied
        | std::io::ErrorKind::ConnectionRefused => FnosGatewayError::SocketUnavailable,
        _ => FnosGatewayError::Transport,
    }
}

#[cfg(unix)]
async fn read_limited_body(
    mut body: hyper::body::Incoming,
    max_bytes: usize,
) -> Result<Vec<u8>, FnosGatewayError> {
    let mut output = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| FnosGatewayError::Transport)?;
        if let Some(data) = frame.data_ref() {
            if output.len().saturating_add(data.len()) > max_bytes {
                return Err(FnosGatewayError::ResponseTooLarge);
            }
            output.extend_from_slice(data);
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_validation_rejects_empty_and_multiline_values() {
        assert!(matches!(
            validate_token(None),
            Err(FnosGatewayError::TokenMissing)
        ));
        assert!(matches!(
            validate_token(Some("")),
            Err(FnosGatewayError::TokenInvalid)
        ));
        assert!(matches!(
            validate_token(Some(" a ")),
            Err(FnosGatewayError::TokenInvalid)
        ));
        assert!(matches!(
            validate_token(Some("a\nb")),
            Err(FnosGatewayError::TokenInvalid)
        ));
        assert_eq!(validate_token(Some("good-token")).unwrap(), "good-token");
    }
}
