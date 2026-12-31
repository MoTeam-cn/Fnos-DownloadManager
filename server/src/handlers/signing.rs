//! Per-boot signer delivery: `/assets/pre.js` loads the current `/preSign/[hash]/[time].js`,
//! whose VM bytecode + encrypted string table were freshly built for this application start.
//! Both routes are public by design (the script is not an authorization secret; it signs with
//! the in-memory access token after login).

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderValue};
use axum::response::{IntoResponse, Response};

use crate::error::AppError;
use crate::state::AppState;

pub async fn pre_js(State(state): State<AppState>) -> Response {
    js_response(&state.signer.pre_js)
}

pub async fn pre_sign_js(
    State(state): State<AppState>,
    Path((hash, time_js)): Path<(String, String)>,
) -> Response {
    if !state.signer.matches(&hash, &time_js) {
        return AppError::not_found().into_response();
    }
    js_response(&state.signer.script)
}

fn js_response(body: &str) -> Response {
    let mut response = Response::new(Body::from(body.to_owned()));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/javascript; charset=utf-8"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
