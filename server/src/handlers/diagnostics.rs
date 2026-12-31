//! /api/diagnostics (Bearer-protected): in-memory debug logs, log/usage info, clearing the ring,
//! and the redacted diagnostic bundle download.

use std::fs;

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::middleware::AuthContext;
use crate::debug_logs::{self, DebugLogEntry, DebugLogStats};
use crate::diagnostics::{self, BundleInput, BundleLimits, LogFileInfo};
use crate::error::AppError;
use crate::handlers::system::{collect_system_info, SystemInfo};
use crate::settings;
use crate::state::AppState;

const DEFAULT_LOG_LIMIT: usize = 200;
const MAX_LOG_LIMIT: usize = debug_logs::RING_CAPACITY;

/// Query string for GET /api/diagnostics/logs. Parsed manually so bad values get the JSON error
/// envelope instead of axum's plain-text Query rejection.
#[derive(Debug, Default, Deserialize)]
pub struct LogsQuery {
    pub level: Option<String>,
    pub limit: Option<String>,
}

/// Matches web/src/types/api.ts DiagnosticsLogsPayload.
#[derive(Debug, Serialize, Deserialize)]
pub struct LogsPayload {
    pub entries: Vec<DebugLogEntry>,
    pub stats: DebugLogStats,
}

/// Matches web/src/types/api.ts ClearDiagnosticsLogsResult.
#[derive(Debug, Serialize, Deserialize)]
pub struct ClearLogsPayload {
    pub cleared: usize,
    pub stats: DebugLogStats,
}

/// Matches web/src/types/api.ts DiagnosticsLogsInfo.
#[derive(Debug, Serialize, Deserialize)]
pub struct DiagnosticsLogsInfo {
    pub stats: DebugLogStats,
    pub files: Vec<LogFileInfo>,
    pub total_bytes: u64,
    pub file_count: usize,
}

/// Matches web/src/types/api.ts DiagnosticsProcessInfo.
#[derive(Debug, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub listen_port: u16,
}

/// Matches web/src/types/api.ts DiagnosticsInfo (GET /api/diagnostics/info).
#[derive(Debug, Serialize, Deserialize)]
pub struct DiagnosticsInfo {
    pub system: SystemInfo,
    pub logs: DiagnosticsLogsInfo,
    pub bundle: BundleLimits,
    pub data_dir: String,
    pub db_size_bytes: u64,
    pub process: ProcessInfo,
}

/// GET /api/diagnostics/logs?level=error|warn|info|debug|trace&limit=200
/// -> newest-first ring entries (optionally filtered to one exact level) + ring statistics.
pub async fn logs(Query(query): Query<LogsQuery>) -> Result<Json<LogsPayload>, AppError> {
    let level = match query.level.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() && !raw.eq_ignore_ascii_case("all") => {
            if !debug_logs::is_known_level(raw) {
                return Err(AppError::bad_request(format!("unknown log level: {raw}")));
            }
            Some(debug_logs::normalize_level(raw))
        }
        _ => None,
    };
    let limit = match query.limit.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => raw
            .parse::<usize>()
            .map_err(|_| AppError::bad_request("limit must be a positive integer"))?
            .clamp(1, MAX_LOG_LIMIT),
        _ => DEFAULT_LOG_LIMIT,
    };
    let entries = debug_logs::recent(level.as_deref(), limit);
    Ok(Json(LogsPayload {
        entries,
        stats: debug_logs::stats(),
    }))
}

/// DELETE /api/diagnostics/logs -> drop every in-memory debug log entry and reset the ring.
/// The on-disk modl.log is never modified.
pub async fn clear_logs(
    State(_state): State<AppState>,
    Extension(_ctx): Extension<AuthContext>,
) -> Json<ClearLogsPayload> {
    let cleared = debug_logs::clear();
    Json(ClearLogsPayload {
        cleared,
        stats: debug_logs::stats(),
    })
}

/// GET /api/diagnostics/info -> runtime/engine info, log ring stats, log-file usage and bundle
/// limits. Cheap: it never calls aria2 and never reads log contents.
pub async fn info(
    State(state): State<AppState>,
    Extension(_ctx): Extension<AuthContext>,
) -> Json<DiagnosticsInfo> {
    let system = collect_system_info(&state);
    let log_files = diagnostics::discover_log_files(&state.config.data_dir);
    let total_bytes: u64 = log_files.iter().map(|file| file.size_bytes).sum();
    let file_count = log_files.len();
    let db_size_bytes = fs::metadata(&state.config.db_path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    Json(DiagnosticsInfo {
        system,
        logs: DiagnosticsLogsInfo {
            stats: debug_logs::stats(),
            files: log_files,
            total_bytes,
            file_count,
        },
        bundle: diagnostics::bundle_limits(),
        data_dir: state.config.data_dir.display().to_string(),
        db_size_bytes,
        process: ProcessInfo {
            pid: std::process::id(),
            listen_port: state.listen_port(),
        },
    })
}

/// GET /api/diagnostics/bundle -> redacted ZIP attachment (<= 8 MiB).
pub async fn bundle(
    State(state): State<AppState>,
    Extension(_ctx): Extension<AuthContext>,
) -> Result<Response, AppError> {
    let system = collect_system_info(&state);
    let authorized = state.authorized_dirs();
    let authorized_dirs = crate::paths::display_list(&authorized);
    let loaded = settings::load_settings(&state.db, &authorized, state.config.listen.port()).await;
    let ring_entries = debug_logs::snapshot_all();
    let ring_stats = debug_logs::stats();
    let db_size_bytes = fs::metadata(&state.config.db_path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    let task_meta_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM task_meta")
        .fetch_one(&state.db)
        .await
        .unwrap_or(-1);
    let input = BundleInput {
        now_unix: state.clock.now_unix(),
        system: &system,
        listen_port: state.listen_port(),
        pid: std::process::id(),
        data_dir: &state.config.data_dir,
        db_size_bytes,
        task_meta_count,
        settings: &loaded,
        authorized_dirs: &authorized_dirs,
        ring_entries: &ring_entries,
        ring_stats: &ring_stats,
        max_bytes: diagnostics::MAX_BUNDLE_BYTES,
    };
    let bundle = diagnostics::build_bundle(&input).map_err(AppError::internal)?;

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    let disposition = format!("attachment; filename=\"{}\"", bundle.filename);
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).map_err(AppError::internal)?,
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok((StatusCode::OK, headers, bundle.bytes).into_response())
}
