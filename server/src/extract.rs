//! Small custom extractors: consistent JSON errors and best-effort client IP.

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, FromRequest, FromRequestParts, Request};
use axum::http::header::CONTENT_TYPE;
use axum::http::request::Parts;
use serde::de::DeserializeOwned;

use crate::error::AppError;

/// Upper bound for JSON request bodies on the auth foundation (all bodies are tiny).
pub const MAX_JSON_BODY_BYTES: usize = 64 * 1024;

/// JSON body extractor that turns every rejection into the unified `{error:{...}}` shape.
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let content_type = req
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        let media_type = content_type.split(';').next().unwrap_or("").trim();
        if !media_type.eq_ignore_ascii_case("application/json") {
            return Err(AppError::unsupported_media_type());
        }
        let bytes = Bytes::from_request(req, state)
            .await
            .map_err(|_| AppError::payload_too_large())?;
        if bytes.len() > MAX_JSON_BODY_BYTES {
            return Err(AppError::payload_too_large());
        }
        let value = serde_json::from_slice::<T>(&bytes)
            .map_err(|err| AppError::bad_request(format!("Invalid JSON body: {err}")))?;
        Ok(ApiJson(value))
    }
}

/// Client IP for login rate limiting: the TCP peer address from `ConnectInfo<SocketAddr>`.
/// Never trusts `X-Forwarded-For`; deployments behind a local reverse proxy all share the proxy IP.
#[derive(Debug, Clone, Copy)]
pub struct ClientIp(pub IpAddr);

impl<S> FromRequestParts<S> for ClientIp
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        if let Some(ConnectInfo(addr)) = parts.extensions.get::<ConnectInfo<SocketAddr>>() {
            return Ok(ClientIp(addr.ip()));
        }
        // No ConnectInfo (e.g. a bare oneshot router): bucket every caller together.
        Ok(ClientIp(IpAddr::V4(Ipv4Addr::UNSPECIFIED)))
    }
}
