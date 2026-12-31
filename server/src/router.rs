//! Router assembly, Origin guard for writes, security headers, unified 404/405.

use axum::extract::DefaultBodyLimit;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderValue};
use axum::http::uri::Authority;
use axum::http::{HeaderMap, Method, Uri};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;

use crate::api_envelope::api_envelope;
use crate::auth;
use crate::auth::middleware::require_auth;
use crate::error::AppError;
use crate::handlers::{
    diagnostics, events, rpc, settings, setup, signing, spa, system, tasks, tokens,
};
use crate::state::AppState;

/// Raised global body cap (torrent multipart + base64 JSON-RPC addTorrent). JSON API bodies
/// are still capped at `MAX_JSON_BODY_BYTES` (64 KiB) by the `ApiJson` extractor itself.
const MAX_REQUEST_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Build the complete application router (state already attached).
pub fn build_router(state: AppState) -> Router {
    // Public: GET/POST /api/setup, login, refresh. Nothing else is reachable without a Bearer JWT.
    let public = Router::new()
        .route("/api/setup", get(setup::get_setup).post(setup::post_setup))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/refresh", post(auth::refresh))
        // Per-boot signer delivery: /assets/pre.js loads /preSign/[hash]/[time].js. Public by
        // design; neither path is under /api, so the envelope/signature guard does not apply.
        .route("/assets/pre.js", get(signing::pre_js))
        .route("/preSign/{hash}/{time_js}", get(signing::pre_sign_js));

    // Everything below requires a valid admin access JWT (and an active, non-revoked session).
    let protected = Router::new()
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/logout-all", post(auth::logout_all))
        .route("/api/auth/password", post(auth::change_password))
        .route("/api/auth/me", get(auth::me))
        .route("/api/system", get(system::system))
        .route("/api/diagnostics/info", get(diagnostics::info))
        .route(
            "/api/diagnostics/logs",
            get(diagnostics::logs).delete(diagnostics::clear_logs),
        )
        .route("/api/diagnostics/bundle", get(diagnostics::bundle))
        .route(
            "/api/settings",
            get(settings::get_settings).patch(settings::patch_settings),
        )
        .route(
            "/api/settings/refresh-authorized-dirs",
            post(settings::refresh_authorized_dirs),
        )
        .route("/api/snapshot", get(tasks::get_snapshot))
        .route("/api/events", get(events::events))
        .route("/api/tasks/uri", post(tasks::add_uri))
        .route("/api/tasks/torrent", post(tasks::add_torrent))
        .route("/api/tasks/bulk", post(tasks::bulk_tasks))
        .route("/api/tasks/pause-all", post(tasks::pause_all))
        .route("/api/tasks/unpause-all", post(tasks::unpause_all))
        .route(
            "/api/tasks/{gid}",
            get(tasks::get_task).delete(tasks::delete_task),
        )
        .route(
            "/api/tasks/{gid}/file-context",
            get(tasks::get_task_file_context),
        )
        .route("/api/tasks/{gid}/pause", post(tasks::pause_task))
        .route("/api/tasks/{gid}/unpause", post(tasks::unpause_task))
        .route("/api/tasks/{gid}/retry", post(tasks::retry_task))
        .route("/api/tasks/{gid}/confirm", post(tasks::confirm_task))
        .route(
            "/api/tokens",
            get(tokens::list_tokens).post(tokens::create_token),
        )
        .route(
            "/api/tokens/{id}",
            axum::routing::patch(tokens::patch_token).delete(tokens::delete_token),
        )
        .route("/api/tokens/{id}/rotate", post(tokens::rotate_token))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth));

    Router::new()
        .merge(public)
        .merge(protected)
        // aria2-compatible JSON-RPC gateway: its own token auth + CORS (not the admin JWT).
        .route("/jsonrpc", post(rpc::rpc_post).options(rpc::rpc_options))
        // Unknown API routes stay JSON 404s; other paths are served by the SPA (when
        // MODL_WEB_DIR holds an index.html) or fall back to the same JSON 404.
        .fallback(spa::fallback)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(middleware::from_fn_with_state(state.clone(), origin_guard))
        .layer(middleware::from_fn(security_headers))
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        // Outermost: normalize protected direct JSON responses to { errno, data, msg, time }.
        .layer(middleware::from_fn_with_state(state.clone(), api_envelope))
        .with_state(state)
}

fn is_write_method(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

/// Defence in depth (design §5.7 / §7.1): state-changing requests carrying an `Origin` header
/// must be same-origin (Origin authority == Host) or explicitly listed via MODL_ALLOWED_ORIGINS.
/// Requests without an Origin header (curl, same-origin navigations) are allowed. There is no CORS.
async fn origin_guard(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, AppError> {
    // Only the admin API is guarded here. `/jsonrpc` handles Origin itself against
    // settings.allowed_origins (it is a cross-origin API by design).
    if request.uri().path().starts_with("/api/") && is_write_method(request.method()) {
        if let Some(origin_header) = request.headers().get(header::ORIGIN) {
            let origin = origin_header
                .to_str()
                .map_err(|_| AppError::forbidden_origin())?;
            let host = request
                .headers()
                .get(header::HOST)
                .and_then(|value| value.to_str().ok());
            if !origin_is_allowed(&state.config.allowed_origins, origin, host)
                && !origin_has_gateway_proof(origin, request.headers())
            {
                return Err(AppError::forbidden_origin());
            }
        }
    }
    Ok(next.run(request).await)
}

/// 飞牛 FN Connect 中继 / 统一网关会把 Host 改写成 localhost 或局域网 IP，而浏览器里的
/// Origin 仍是外网入口域名（如 `https://xxx.app.example:37773`）。此时只按 Origin == Host
/// 判断会把登录 / 设置等写请求 403，页面常把这类失败显示成跨源 / CORS 错误。
///
/// 只接受浏览器或网关给出的「确实同源 / 确实经过网关」信号，不放宽到任意外部来源：
///  - `Sec-Fetch-Site: same-origin`：浏览器根据「发起页与请求 URL 同源」自己设置，JS 改不了；
///  - `X-Trim-Userid`：飞牛网关登录校验后注入的请求头；跨站页面带自定义头会先触发预检；
///  - `X-Forwarded-Host`：常见反代补的原始 Host，和 Origin 的 host:port 一致时等价同源。
fn origin_has_gateway_proof(origin: &str, headers: &HeaderMap) -> bool {
    let origin = origin.trim();
    if origin.is_empty() || origin.eq_ignore_ascii_case("null") {
        return false;
    }
    // 只信任能解析成 http(s) 来源的 Origin；file://、扩展来源、畸形值一律不豁免。
    match origin.parse::<Uri>() {
        Ok(uri) if matches!(uri.scheme_str(), Some("http") | Some("https")) => {}
        _ => return false,
    }
    if headers
        .get("sec-fetch-site")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("same-origin"))
    {
        return true;
    }
    if headers
        .get("x-trim-userid")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| !value.trim().is_empty())
    {
        return true;
    }
    if let Some(forwarded) = headers
        .get("x-forwarded-host")
        .and_then(|value| value.to_str().ok())
    {
        for host in forwarded.split(',') {
            if origin_is_allowed(&[], origin, Some(host.trim())) {
                return true;
            }
        }
    }
    false
}

/// Decide whether `origin` is allowed for a write request with the given `Host` header.
pub fn origin_is_allowed(allowed_origins: &[String], origin: &str, host: Option<&str>) -> bool {
    let origin = origin.trim();
    if origin.is_empty() || origin.eq_ignore_ascii_case("null") {
        return false;
    }
    if allowed_origins
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(origin.trim_end_matches('/')))
    {
        return true;
    }
    let Some(host) = host else {
        return false;
    };
    let Ok(uri) = origin.parse::<Uri>() else {
        return false;
    };
    let scheme = uri.scheme_str().unwrap_or("");
    if scheme != "http" && scheme != "https" {
        return false;
    }
    let path = uri.path();
    if !path.is_empty() && path != "/" {
        return false;
    }
    if uri.query().is_some() {
        return false;
    }
    let Some(origin_authority) = uri.authority() else {
        return false;
    };
    let origin_host = origin_authority.host();
    let Ok(host_authority) = host.trim().parse::<Authority>() else {
        return false;
    };
    let host_name = host_authority.host();
    if origin_host.is_empty()
        || host_name.is_empty()
        || !origin_host.eq_ignore_ascii_case(host_name)
    {
        return false;
    }
    let default_port = if scheme == "https" { 443 } else { 80 };
    let origin_port = origin_authority.port_u16().unwrap_or(default_port);
    let host_port = host_authority.port_u16().unwrap_or(default_port);
    origin_port == host_port
}

/// API responses get Cache-Control: no-store; static SPA handlers set their own cache policy
/// (index no-store/no-cache, hashed assets immutable) which this middleware preserves.
/// Always adds nosniff + no-referrer and never sets any cookie.
async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

async fn method_not_allowed() -> AppError {
    AppError::method_not_allowed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed() -> Vec<String> {
        vec!["http://localhost:5173".to_string()]
    }

    #[test]
    fn same_origin_authority_matches_host() {
        assert!(origin_is_allowed(
            &[],
            "http://127.0.0.1:16800",
            Some("127.0.0.1:16800")
        ));
        assert!(origin_is_allowed(
            &[],
            "http://nas.local:16800",
            Some("NAS.LOCAL:16800")
        ));
        assert!(origin_is_allowed(
            &[],
            "http://nas.local",
            Some("nas.local")
        ));
        assert!(origin_is_allowed(
            &[],
            "https://nas.local",
            Some("nas.local")
        ));
        assert!(origin_is_allowed(
            &[],
            "http://nas.local:80",
            Some("nas.local")
        ));
        assert!(origin_is_allowed(
            &[],
            "https://nas.local:443",
            Some("nas.local")
        ));
        assert!(origin_is_allowed(
            &[],
            "http://[::1]:16800",
            Some("[::1]:16800")
        ));
        // The external scheme is unknown behind a TLS-terminating reverse proxy; host:port decides.
        assert!(origin_is_allowed(
            &[],
            "https://nas.local:16800",
            Some("nas.local:16800")
        ));
    }

    #[test]
    fn cross_origin_is_rejected() {
        assert!(!origin_is_allowed(
            &[],
            "http://evil.example",
            Some("nas.local:16800")
        ));
        assert!(!origin_is_allowed(
            &[],
            "http://nas.local:16801",
            Some("nas.local:16800")
        ));
        assert!(!origin_is_allowed(
            &[],
            "http://nas.local:16800",
            Some("nas.local")
        ));
        assert!(!origin_is_allowed(
            &[],
            "https://nas.local",
            Some("nas.local:16800")
        ));
        assert!(!origin_is_allowed(&[], "null", Some("nas.local:16800")));
        assert!(!origin_is_allowed(
            &[],
            "http://nas.local:16800/path",
            Some("nas.local:16800")
        ));
        assert!(!origin_is_allowed(
            &[],
            "file:///etc/passwd",
            Some("nas.local:16800")
        ));
        assert!(!origin_is_allowed(&[], "http://nas.local:16800", None));
        assert!(!origin_is_allowed(&[], "", Some("nas.local:16800")));
    }

    #[test]
    fn explicitly_allowed_origin_passes() {
        assert!(origin_is_allowed(
            &allowed(),
            "http://localhost:5173",
            Some("127.0.0.1:16800")
        ));
        assert!(origin_is_allowed(
            &allowed(),
            "http://localhost:5173/",
            Some("127.0.0.1:16800")
        ));
        assert!(!origin_is_allowed(
            &allowed(),
            "http://localhost:5174",
            Some("127.0.0.1:16800")
        ));
    }
}
