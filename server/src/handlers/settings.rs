//! `GET/PATCH /api/settings` (Bearer-protected).

use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::AppError;
use crate::extract::ApiJson;
use crate::fnos;
use crate::paths;
use crate::settings::{self, AppSettings, SettingsPatch};
use crate::state::AppState;

/// Matches web/src/types/api.ts SettingsPayload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SettingsPayload {
    pub settings: AppSettings,
    pub effective: AppSettings,
    pub authorized_dirs: Vec<String>,
    pub restart_required: bool,
}

async fn build_payload(state: &AppState) -> Result<SettingsPayload, AppError> {
    let authorized = state.authorized_dirs();
    let saved = settings::load_settings(&state.db, &authorized, state.config.listen.port()).await;
    let actual_listen_port = state.listen_port();
    let effective = if state.engine.has_endpoint() {
        match state.engine.call("aria2.getGlobalOption", vec![]).await {
            Ok(Value::Object(global)) => {
                settings::effective_from_global_option(&saved, &global, actual_listen_port)
            }
            Ok(_) => settings::effective_without_engine(&saved, actual_listen_port),
            Err(error) => {
                tracing::warn!(error = %error, "getGlobalOption failed while building settings payload");
                settings::effective_without_engine(&saved, actual_listen_port)
            }
        }
    } else {
        settings::effective_without_engine(&saved, actual_listen_port)
    };
    let restart_required = saved.listen_port != actual_listen_port;
    Ok(SettingsPayload {
        settings: saved,
        effective,
        authorized_dirs: paths::display_list(&authorized),
        restart_required,
    })
}

/// POST /api/settings/refresh-authorized-dirs -> ask fnOS for the current shared allow-list and
/// replace the live list atomically. This is what makes a directory picked in the fnOS native
/// dialog usable immediately without visiting app settings or restarting the server.
pub async fn refresh_authorized_dirs(
    State(state): State<AppState>,
) -> Result<Json<SettingsPayload>, AppError> {
    let dirs = fnos::fetch_shared_accessible_dirs()
        .await
        .map_err(|error| {
            AppError::bad_gateway(
                "fnos_refresh_failed",
                format!("无法刷新 fnOS 授权目录：{error}"),
            )
        })?;
    let changed = state.authorized_dirs() != dirs;
    state.replace_authorized_dirs(dirs);
    if changed {
        state.hub.notify();
    }
    Ok(Json(build_payload(&state).await?))
}

/// GET /api/settings -> persisted settings + live effective values + authorized dirs.
pub async fn get_settings(
    State(state): State<AppState>,
) -> Result<Json<SettingsPayload>, AppError> {
    Ok(Json(build_payload(&state).await?))
}

/// PATCH /api/settings -> validate, persist, push aria2.changeGlobalOption when relevant.
/// `listen_port` changes only set restart_required (no hot rebind of the listener).
pub async fn patch_settings(
    State(state): State<AppState>,
    ApiJson(patch): ApiJson<SettingsPatch>,
) -> Result<Json<SettingsPayload>, AppError> {
    let authorized = state.authorized_dirs();
    let saved = settings::load_settings(&state.db, &authorized, state.config.listen.port()).await;
    let next = settings::apply_patch(&saved, &patch, &authorized).map_err(AppError::validation)?;

    let needs_engine_update = settings::aria2_related_change(&saved, &next);
    if needs_engine_update && state.engine.has_endpoint() {
        let options = Value::Object(settings::aria2_global_options(&next));
        state
            .engine
            .call("aria2.changeGlobalOption", vec![options])
            .await
            .map_err(|error| {
                AppError::bad_gateway(
                    "engine_error",
                    format!("应用设置到下载引擎失败：{}", error.message()),
                )
            })?;
    }

    settings::save_settings(&state.db, &next)
        .await
        .map_err(AppError::internal)?;
    state.hub.notify();
    Ok(Json(build_payload(&state).await?))
}
