//! Required signature headers, parsed and structurally validated.

use axum::http::HeaderMap;

use crate::error::AppError;

use super::constants::{NONCE_HEADER, SIGN_HEADER, TIME_HEADER};

/// Required signature headers, parsed and structurally validated.
#[derive(Debug, Clone)]
pub struct SignedHeaders {
    pub sign: String,
    pub nonce: String,
    pub time: i64,
}

impl SignedHeaders {
    pub fn from_headers(headers: &HeaderMap) -> Result<Self, AppError> {
        let sign = headers
            .get(SIGN_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim);
        let nonce = headers
            .get(NONCE_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim);
        let time = headers
            .get(TIME_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim);
        let (Some(sign), Some(nonce), Some(time)) = (sign, nonce, time) else {
            return Err(AppError::missing_signature());
        };
        if sign.len() != 64 || !sign.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::invalid_signature());
        }
        if nonce.len() < 16 || nonce.len() > 64 || !nonce.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err(AppError::invalid_signature());
        }
        let time: i64 = time.parse().map_err(|_| AppError::invalid_signature())?;
        Ok(Self {
            sign: sign.to_ascii_lowercase(),
            nonce: nonce.to_string(),
            time,
        })
    }
}
