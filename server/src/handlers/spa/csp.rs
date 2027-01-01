//! Static-response CSP policy: response header, iframe frame-ancestors and cache constants.

use axum::http::header::{self, HeaderValue};
use axum::http::uri::Authority;
use axum::response::Response;

use crate::state::AppState;

/// CSP for static responses. frame-ancestors is appended per request (fnOS iframe support).
pub(super) const CSP_PREFIX: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self' https://api.github.com; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors ";
/// index.html (and any HTML) must never be cached.
pub(super) const CACHE_INDEX: &str = "no-cache, no-store, must-revalidate";
/// Content-hashed JS/CSS/font assets are immutable for a year.
pub(super) const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// Other static files revalidate each time.
pub(super) const CACHE_REVALIDATE: &str = "no-cache";

/// CSP frame-ancestors: 'self' plus the request Host on any port, for both http and https.
/// (fnOS embeds the app in an iframe on the same host, usually a different port.)
pub(super) fn frame_ancestors_for_host(host: Option<&str>) -> String {
    let Some(raw) = host.map(str::trim).filter(|value| !value.is_empty()) else {
        return "'self'".to_string();
    };
    let Ok(authority) = raw.parse::<Authority>() else {
        return "'self'".to_string();
    };
    let hostname = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if hostname.is_empty()
        || hostname.len() > 255
        || !hostname
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ':' | '%'))
    {
        return "'self'".to_string();
    }
    let authority = if hostname.contains(':') {
        format!("[{hostname}]")
    } else {
        hostname.to_string()
    };
    format!("'self' http://{authority}:* https://{authority}:*")
}

/// Full CSP value for static responses; MODL_FRAME_ANCESTORS overrides only frame-ancestors.
pub(super) fn csp_for(state: &AppState, host: Option<&str>) -> String {
    let frame_ancestors = match state.config.frame_ancestors.as_deref().map(str::trim) {
        Some(custom)
            if !custom.is_empty()
                && HeaderValue::from_str(custom).is_ok()
                && !custom.contains(['\r', '\n']) =>
        {
            custom.to_string()
        }
        _ => frame_ancestors_for_host(host),
    };
    format!("{CSP_PREFIX}{frame_ancestors}")
}

pub(super) fn attach_csp(response: &mut Response, state: &AppState, host: Option<&str>) {
    if let Ok(value) = HeaderValue::from_str(&csp_for(state, host)) {
        response.headers_mut().insert(
            header::HeaderName::from_static("content-security-policy"),
            value,
        );
    }
}
