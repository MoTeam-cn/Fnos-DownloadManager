//! Persistent app settings (SQLite `settings` row) and aria2 global-option mapping.
//! Shape matches web/src/types/api.ts AppSettings / SettingsPayload.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;

use crate::paths;

pub const SETTINGS_KEY: &str = "app_settings";
pub const PIKPAK_DEFAULT_ORIGIN: &str = "https://pikpak-web-8dq.pages.dev";

pub const MAX_CONCURRENT_MIN: i64 = 1;
pub const MAX_CONCURRENT_MAX: i64 = 5;
pub const SPLIT_MIN: i64 = 1;
pub const SPLIT_MAX: i64 = 16;
pub const MAX_CONN_MIN: i64 = 1;
pub const MAX_CONN_MAX: i64 = 16;
pub const LISTEN_PORT_MIN: i64 = 1024;
pub const LISTEN_PORT_MAX: i64 = 65535;

/// aria2 `file-allocation` values accepted by the settings UI: preallocate the whole file
/// (`falloc`, default; matches Motrix/Round 13) or allocate as data arrives (`none`).
pub const FILE_ALLOCATION_FALLOC: &str = "falloc";
pub const FILE_ALLOCATION_NONE: &str = "none";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub default_dir: String,
    #[serde(default = "default_max_concurrent")]
    pub max_concurrent: u32,
    #[serde(default)]
    pub global_download_limit: u64,
    #[serde(default = "default_split")]
    pub split: u32,
    #[serde(default = "default_max_connection_per_server")]
    pub max_connection_per_server: u32,
    #[serde(default = "default_file_allocation")]
    pub file_allocation: String,
    #[serde(default = "default_listen_port")]
    pub listen_port: u16,
    #[serde(default = "default_allowed_origins")]
    pub allowed_origins: Vec<String>,
}

fn default_max_concurrent() -> u32 {
    2
}
fn default_split() -> u32 {
    5
}
fn default_max_connection_per_server() -> u32 {
    5
}
fn default_file_allocation() -> String {
    FILE_ALLOCATION_FALLOC.to_string()
}
fn default_listen_port() -> u16 {
    16800
}
fn default_allowed_origins() -> Vec<String> {
    vec![PIKPAK_DEFAULT_ORIGIN.to_string()]
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            default_dir: String::new(),
            max_concurrent: default_max_concurrent(),
            global_download_limit: 0,
            split: default_split(),
            max_connection_per_server: default_max_connection_per_server(),
            file_allocation: default_file_allocation(),
            listen_port: default_listen_port(),
            allowed_origins: default_allowed_origins(),
        }
    }
}

impl AppSettings {
    /// Defaults for a fresh DB: default_dir = first authorized dir (or empty), listen port
    /// = the port this process is actually configured to listen on.
    pub fn initial(authorized: &[PathBuf], listen_port: u16) -> Self {
        Self {
            default_dir: authorized
                .first()
                .map(|p| paths::display_path(p))
                .unwrap_or_default(),
            listen_port,
            ..Self::default()
        }
    }
}

/// Partial PATCH body; numeric fields use i64 so range errors become 422 fields (not 400s).
#[derive(Debug, Default, Deserialize)]
pub struct SettingsPatch {
    pub default_dir: Option<String>,
    pub max_concurrent: Option<i64>,
    pub global_download_limit: Option<i64>,
    pub split: Option<i64>,
    pub max_connection_per_server: Option<i64>,
    pub file_allocation: Option<String>,
    pub listen_port: Option<i64>,
    pub allowed_origins: Option<Vec<String>>,
}

impl SettingsPatch {
    pub fn is_empty(&self) -> bool {
        self.default_dir.is_none()
            && self.max_concurrent.is_none()
            && self.global_download_limit.is_none()
            && self.split.is_none()
            && self.max_connection_per_server.is_none()
            && self.file_allocation.is_none()
            && self.listen_port.is_none()
            && self.allowed_origins.is_none()
    }
}

/// Load persisted settings. Missing row -> initial defaults. Values are sanitized against the
/// authorized dirs currently present in the environment (a removed root falls back to the first
/// remaining root; no roots -> empty default_dir).
pub async fn load_settings(
    db: &SqlitePool,
    authorized: &[PathBuf],
    listen_port: u16,
) -> AppSettings {
    let stored: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(SETTINGS_KEY)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    let mut value = match stored {
        Some(raw) => match serde_json::from_str::<AppSettings>(&raw) {
            Ok(parsed) => parsed,
            Err(error) => {
                tracing::warn!(%error, "stored app_settings JSON is invalid; using defaults");
                AppSettings::initial(authorized, listen_port)
            }
        },
        None => AppSettings::initial(authorized, listen_port),
    };
    sanitize_default_dir(&mut value, authorized);
    clamp_max_concurrent(&mut value);
    sanitize_file_allocation(&mut value);
    value
}

/// Clamp legacy stored `max_concurrent` values above the current upper bound (1–5) down to 5.
/// Values already within 1..=5 are preserved; this only guards old rows after the limit was lowered.
pub fn clamp_max_concurrent(settings: &mut AppSettings) {
    if settings.max_concurrent > MAX_CONCURRENT_MAX as u32 {
        settings.max_concurrent = MAX_CONCURRENT_MAX as u32;
    }
}

/// A missing `file_allocation` field already deserializes to `falloc` via serde; an invalid
/// stored value (old/hand-edited row) also falls back to `falloc` here before it can reach aria2.
pub fn sanitize_file_allocation(settings: &mut AppSettings) {
    if !valid_file_allocation(&settings.file_allocation) {
        settings.file_allocation = default_file_allocation();
    }
}

pub fn valid_file_allocation(value: &str) -> bool {
    value == FILE_ALLOCATION_FALLOC || value == FILE_ALLOCATION_NONE
}

pub fn sanitize_default_dir(settings: &mut AppSettings, authorized: &[PathBuf]) {
    if authorized.is_empty() {
        settings.default_dir.clear();
        return;
    }
    let still_allowed = paths::clean_absolute(&settings.default_dir)
        .map(|candidate| {
            let roots = paths::clean_roots(authorized);
            roots.iter().any(|root| candidate.starts_with(root))
        })
        .unwrap_or(false);
    if !still_allowed {
        settings.default_dir = paths::display_path(&authorized[0]);
    }
}

pub async fn save_settings(db: &SqlitePool, settings: &AppSettings) -> Result<(), sqlx::Error> {
    let value = serde_json::to_string(settings).expect("AppSettings serializes");
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(SETTINGS_KEY)
    .bind(value)
    .execute(db)
    .await?;
    Ok(())
}

/// Normalize an Origin string for the settings allow-list; `None` = invalid.
pub fn normalize_origin(raw: &str) -> Option<String> {
    let origin = raw.trim().trim_end_matches('/').to_ascii_lowercase();
    if origin.is_empty() {
        return None;
    }
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))?;
    if rest.is_empty()
        || rest
            .chars()
            .any(|c| c.is_whitespace() || c == '/' || c == '?' || c == '#' || c == '@')
    {
        return None;
    }
    Some(origin)
}

/// Apply a PATCH to the current settings, validating every supplied field.
/// Returns field errors (for 422 validation_error) without mutating `current`.
pub fn apply_patch(
    current: &AppSettings,
    patch: &SettingsPatch,
    authorized: &[PathBuf],
) -> Result<AppSettings, Vec<(&'static str, String)>> {
    let mut next = current.clone();
    let mut fields: Vec<(&'static str, String)> = Vec::new();

    if let Some(value) = patch.max_concurrent {
        if !(MAX_CONCURRENT_MIN..=MAX_CONCURRENT_MAX).contains(&value) {
            fields.push(("max_concurrent", "并发下载数需为 1–5 的整数。".to_string()));
        } else {
            next.max_concurrent = value as u32;
        }
    }
    if let Some(value) = patch.global_download_limit {
        if value < 0 {
            fields.push((
                "global_download_limit",
                "全局限速不能为负数（KiB/s，0 = 不限）。".to_string(),
            ));
        } else {
            next.global_download_limit = value as u64;
        }
    }
    if let Some(value) = patch.split {
        if !(SPLIT_MIN..=SPLIT_MAX).contains(&value) {
            fields.push(("split", "每任务连接数需为 1–16 的整数。".to_string()));
        } else {
            next.split = value as u32;
        }
    }
    if let Some(value) = patch.max_connection_per_server {
        if !(MAX_CONN_MIN..=MAX_CONN_MAX).contains(&value) {
            fields.push((
                "max_connection_per_server",
                "每服务器连接数需为 1–16 的整数。".to_string(),
            ));
        } else {
            next.max_connection_per_server = value as u32;
        }
    }
    if let Some(value) = &patch.file_allocation {
        if valid_file_allocation(value) {
            next.file_allocation = value.clone();
        } else {
            fields.push((
                "file_allocation",
                "文件预分配方式仅支持 falloc（预占空间）或 none（边下边占）。".to_string(),
            ));
        }
    }
    if let Some(value) = patch.listen_port {
        if !(LISTEN_PORT_MIN..=LISTEN_PORT_MAX).contains(&value) {
            fields.push(("listen_port", "监听端口需在 1024–65535 之间。".to_string()));
        } else {
            next.listen_port = value as u16;
        }
    }
    if let Some(dir) = &patch.default_dir {
        if authorized.is_empty() {
            if !dir.trim().is_empty() {
                fields.push((
                    "default_dir",
                    "当前没有 fnOS 授权目录，default_dir 只能为空。".to_string(),
                ));
            } else {
                next.default_dir = String::new();
            }
        } else {
            match paths::resolve_dir_in_roots(dir, authorized, false) {
                Ok(cleaned) => next.default_dir = paths::display_path(&cleaned),
                Err(error) => fields.push(("default_dir", error.message())),
            }
        }
    }
    if let Some(origins) = &patch.allowed_origins {
        let mut normalized: Vec<String> = Vec::new();
        let mut invalid: Option<String> = None;
        for raw in origins {
            match normalize_origin(raw) {
                Some(origin) => {
                    if !normalized.iter().any(|existing| existing == &origin) {
                        normalized.push(origin);
                    }
                }
                None => {
                    invalid = Some(format!(
                        "来源格式不正确：{raw}。请填写完整的 http(s)://主机[:端口]。"
                    ));
                    break;
                }
            }
        }
        if let Some(message) = invalid {
            fields.push(("allowed_origins", message));
        } else {
            next.allowed_origins = normalized;
        }
    }

    if fields.is_empty() {
        Ok(next)
    } else {
        Err(fields)
    }
}

/// Global options pushed into aria2 for the settings we own.
pub fn aria2_global_options(settings: &AppSettings) -> serde_json::Map<String, Value> {
    let mut options = serde_json::Map::new();
    options.insert(
        "max-concurrent-downloads".to_string(),
        Value::String(settings.max_concurrent.to_string()),
    );
    options.insert(
        "max-overall-download-limit".to_string(),
        Value::String(
            settings
                .global_download_limit
                .saturating_mul(1024)
                .to_string(),
        ),
    );
    options.insert(
        "split".to_string(),
        Value::String(settings.split.to_string()),
    );
    options.insert(
        "max-connection-per-server".to_string(),
        Value::String(settings.max_connection_per_server.to_string()),
    );
    options.insert(
        "file-allocation".to_string(),
        Value::String(settings.file_allocation.clone()),
    );
    if !settings.default_dir.is_empty() {
        options.insert(
            "dir".to_string(),
            Value::String(settings.default_dir.clone()),
        );
    }
    options
}

/// Settings fields that require a call to aria2.changeGlobalOption when changed.
pub fn aria2_related_change(old: &AppSettings, new: &AppSettings) -> bool {
    old.default_dir != new.default_dir
        || old.max_concurrent != new.max_concurrent
        || old.global_download_limit != new.global_download_limit
        || old.split != new.split
        || old.max_connection_per_server != new.max_connection_per_server
        || old.file_allocation != new.file_allocation
}

/// Build the "effective" settings from aria2 getGlobalOption output (fallback: saved values).
pub fn effective_from_global_option(
    saved: &AppSettings,
    global: &serde_json::Map<String, Value>,
    actual_listen_port: u16,
) -> AppSettings {
    let read_str = |key: &str| -> Option<&str> { global.get(key).and_then(|value| value.as_str()) };
    let mut effective = saved.clone();
    effective.listen_port = actual_listen_port;
    if let Some(value) = read_str("max-concurrent-downloads").and_then(|s| s.parse::<u32>().ok()) {
        effective.max_concurrent = value;
    }
    if let Some(value) = read_str("max-overall-download-limit").and_then(|s| s.parse::<u64>().ok())
    {
        effective.global_download_limit = value / 1024;
    }
    if let Some(value) = read_str("split").and_then(|s| s.parse::<u32>().ok()) {
        effective.split = value;
    }
    if let Some(value) = read_str("max-connection-per-server").and_then(|s| s.parse::<u32>().ok()) {
        effective.max_connection_per_server = value;
    }
    if let Some(value) = read_str("file-allocation") {
        if valid_file_allocation(value) {
            effective.file_allocation = value.to_string();
        }
    }
    if let Some(value) = read_str("dir") {
        if !value.is_empty() {
            effective.default_dir = value.to_string();
        }
    }
    effective
}

/// Build the effective payload when no aria2 global options are available.
pub fn effective_without_engine(saved: &AppSettings, actual_listen_port: u16) -> AppSettings {
    let mut effective = saved.clone();
    effective.listen_port = actual_listen_port;
    effective
}

/// Convert the settings-relevant subset of aria2 `changeGlobalOption` options into a
/// SettingsPatch (not yet validated against the current settings). Numeric options accept JSON
/// strings (aria2 convention) or JSON integers. `max-overall-download-limit` is bytes/s in
/// aria2 and KiB/s in settings, so it is divided by 1024 (0 stays 0). Returns Ok(None) when no
/// persisted option is present.
pub fn settings_patch_from_rpc_global_options(
    options: &serde_json::Map<String, Value>,
) -> Result<Option<SettingsPatch>, Vec<(&'static str, String)>> {
    fn as_u64(value: &Value) -> Option<u64> {
        match value {
            Value::String(text) => text.trim().parse::<u64>().ok(),
            Value::Number(number) => number.as_u64(),
            _ => None,
        }
    }

    let mut patch = SettingsPatch::default();
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    let mut present = false;

    if let Some(raw) = options.get("max-concurrent-downloads") {
        present = true;
        match as_u64(raw).and_then(|value| i64::try_from(value).ok()) {
            Some(value) => patch.max_concurrent = Some(value),
            None => fields.push(("max_concurrent", "需为 1–5 的整数。".to_string())),
        }
    }
    if let Some(raw) = options.get("max-overall-download-limit") {
        present = true;
        match as_u64(raw) {
            Some(bytes) => {
                let kib = bytes / 1024;
                if let Ok(value) = i64::try_from(kib) {
                    patch.global_download_limit = Some(value);
                } else {
                    fields.push(("global_download_limit", "限速值过大。".to_string()));
                }
            }
            None => fields.push((
                "global_download_limit",
                "需为非负整数（bytes/s）。".to_string(),
            )),
        }
    }
    if let Some(raw) = options.get("split") {
        present = true;
        match as_u64(raw).and_then(|value| i64::try_from(value).ok()) {
            Some(value) => patch.split = Some(value),
            None => fields.push(("split", "每任务连接数需为 1–16 的整数。".to_string())),
        }
    }
    if let Some(raw) = options.get("max-connection-per-server") {
        present = true;
        match as_u64(raw).and_then(|value| i64::try_from(value).ok()) {
            Some(value) => patch.max_connection_per_server = Some(value),
            None => fields.push((
                "max_connection_per_server",
                "每服务器连接数需为 1–16 的整数。".to_string(),
            )),
        }
    }
    if let Some(raw) = options.get("file-allocation") {
        present = true;
        match raw {
            Value::String(value) if valid_file_allocation(value) => {
                patch.file_allocation = Some(value.clone());
            }
            _ => fields.push((
                "file_allocation",
                "仅支持 falloc（预占空间）或 none（边下边占）。".to_string(),
            )),
        }
    }
    if let Some(raw) = options.get("dir") {
        present = true;
        match raw {
            Value::String(dir) if !dir.is_empty() => patch.default_dir = Some(dir.clone()),
            _ => fields.push(("default_dir", "需为字符串。".to_string())),
        }
    }

    if !fields.is_empty() {
        Err(fields)
    } else if present {
        Ok(Some(patch))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        PathBuf::from("/vol1/1000/Downloads")
    }

    #[test]
    fn max_concurrent_defaults_to_two_and_range_is_one_to_five() {
        let authorized = vec![root()];
        assert_eq!(AppSettings::default().max_concurrent, 2);
        assert_eq!(AppSettings::initial(&authorized, 16800).max_concurrent, 2);

        let legacy: AppSettings = serde_json::from_str("{}").expect("legacy JSON with defaults");
        assert_eq!(
            legacy.max_concurrent, 2,
            "missing field falls back to the new default"
        );

        let current = AppSettings::initial(&authorized, 16800);
        for valid in [1, 5] {
            let next = apply_patch(
                &current,
                &SettingsPatch {
                    max_concurrent: Some(valid),
                    ..Default::default()
                },
                &authorized,
            )
            .expect("1..=5 must be accepted");
            assert_eq!(next.max_concurrent, valid as u32);
        }
        for invalid in [0, 6] {
            let errors = apply_patch(
                &current,
                &SettingsPatch {
                    max_concurrent: Some(invalid),
                    ..Default::default()
                },
                &authorized,
            )
            .expect_err("outside 1..=5 must be rejected");
            assert_eq!(errors[0].0, "max_concurrent");
            assert!(errors[0].1.contains("1–5"), "message: {}", errors[0].1);
        }

        // Legacy rows above the new upper bound clamp on load; in-range values stay untouched.
        let mut clamped = AppSettings {
            max_concurrent: 9,
            ..AppSettings::default()
        };
        clamp_max_concurrent(&mut clamped);
        assert_eq!(clamped.max_concurrent, 5);
        for kept in [1, 2, 5] {
            let mut settings = AppSettings {
                max_concurrent: kept,
                ..AppSettings::default()
            };
            clamp_max_concurrent(&mut settings);
            assert_eq!(settings.max_concurrent, kept);
        }
    }

    #[test]
    fn patch_validates_ranges_and_origins() {
        let authorized = vec![root()];
        let current = AppSettings::initial(&authorized, 16800);
        let patch = SettingsPatch {
            max_concurrent: Some(6),
            split: Some(0),
            max_connection_per_server: Some(17),
            file_allocation: Some("posix".to_string()),
            listen_port: Some(80),
            allowed_origins: Some(vec!["not-an-origin".to_string()]),
            ..Default::default()
        };
        let errors = apply_patch(&current, &patch, &authorized).unwrap_err();
        let keys: Vec<&str> = errors.iter().map(|(key, _)| *key).collect();
        for expected in [
            "max_concurrent",
            "split",
            "max_connection_per_server",
            "file_allocation",
            "listen_port",
            "allowed_origins",
        ] {
            assert!(
                keys.contains(&expected),
                "missing field error {expected}: {keys:?}"
            );
        }
    }

    #[test]
    fn patch_normalizes_and_validates_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let authorized_root = dir.path().join("Downloads");
        std::fs::create_dir_all(&authorized_root).unwrap();
        let authorized = vec![authorized_root.clone()];
        let current = AppSettings::initial(&authorized, 16800);

        let patch = SettingsPatch {
            default_dir: Some(
                authorized_root
                    .join("movies")
                    .to_string_lossy()
                    .into_owned(),
            ),
            ..Default::default()
        };
        let next = apply_patch(&current, &patch, &authorized).unwrap();
        assert!(next.default_dir.ends_with("movies"));

        let outside = dir.path().join("elsewhere");
        let patch = SettingsPatch {
            default_dir: Some(outside.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let errors = apply_patch(&current, &patch, &authorized).unwrap_err();
        assert_eq!(errors[0].0, "default_dir");

        // No authorized dirs: empty default_dir is allowed, non-empty is rejected.
        let current = AppSettings::initial(&[], 16800);
        let ok = apply_patch(
            &current,
            &SettingsPatch {
                default_dir: Some(String::new()),
                ..Default::default()
            },
            &[],
        )
        .unwrap();
        assert_eq!(ok.default_dir, "");
        assert!(apply_patch(
            &current,
            &SettingsPatch {
                default_dir: Some("/vol1/x".to_string()),
                ..Default::default()
            },
            &[],
        )
        .is_err());
    }

    #[test]
    fn aria2_option_mapping_round_trips() {
        let settings = AppSettings {
            default_dir: "/vol1/1000/Downloads".to_string(),
            max_concurrent: 4,
            global_download_limit: 100,
            split: 8,
            max_connection_per_server: 6,
            file_allocation: "falloc".to_string(),
            listen_port: 16800,
            allowed_origins: vec![PIKPAK_DEFAULT_ORIGIN.to_string()],
        };
        let options = aria2_global_options(&settings);
        assert_eq!(options["max-concurrent-downloads"], "4");
        assert_eq!(options["max-overall-download-limit"], "102400");
        assert_eq!(options["split"], "8");
        assert_eq!(options["max-connection-per-server"], "6");
        assert_eq!(options["file-allocation"], "falloc");
        assert_eq!(options["dir"], "/vol1/1000/Downloads");

        let mut global = serde_json::Map::new();
        global.insert("max-concurrent-downloads".into(), Value::String("3".into()));
        global.insert(
            "max-overall-download-limit".into(),
            Value::String("2048".into()),
        );
        global.insert("split".into(), Value::String("2".into()));
        global.insert(
            "max-connection-per-server".into(),
            Value::String("4".into()),
        );
        global.insert("file-allocation".into(), Value::String("none".into()));
        global.insert(
            "dir".into(),
            Value::String("/vol1/1000/Downloads/actual".into()),
        );
        let effective = effective_from_global_option(&settings, &global, 16999);
        assert_eq!(effective.max_concurrent, 3);
        assert_eq!(effective.global_download_limit, 2);
        assert_eq!(effective.split, 2);
        assert_eq!(effective.max_connection_per_server, 4);
        assert_eq!(effective.file_allocation, "none");
        assert_eq!(effective.default_dir, "/vol1/1000/Downloads/actual");
        assert_eq!(effective.listen_port, 16999);
        assert_eq!(effective.allowed_origins, settings.allowed_origins);

        // An invalid engine value never overrides the saved value.
        global.insert("file-allocation".into(), Value::String("posix".into()));
        let fallback = effective_from_global_option(&settings, &global, 16999);
        assert_eq!(fallback.file_allocation, "falloc");
    }

    #[test]
    fn rpc_global_options_map_to_settings_patch() {
        let options = serde_json::json!({
            "max-concurrent-downloads": "5",
            "max-overall-download-limit": "204800",
            "max-connection-per-server": 6,
            "file-allocation": "none",
            "dir": "/vol1/1000/Downloads/rpc",
            "max-overall-upload-limit": "1024"
        });
        let patch = settings_patch_from_rpc_global_options(options.as_object().unwrap())
            .expect("mapped options")
            .expect("some settings patch");
        assert_eq!(patch.max_concurrent, Some(5));
        assert_eq!(patch.global_download_limit, Some(200));
        assert_eq!(patch.split, None);
        assert_eq!(patch.max_connection_per_server, Some(6));
        assert_eq!(patch.file_allocation.as_deref(), Some("none"));
        assert_eq!(
            patch.default_dir.as_deref(),
            Some("/vol1/1000/Downloads/rpc")
        );
        assert_eq!(patch.listen_port, None);
        assert_eq!(patch.allowed_origins, None);

        let zero = serde_json::json!({"max-overall-download-limit": "0"});
        let patch = settings_patch_from_rpc_global_options(zero.as_object().unwrap())
            .expect("mapped zero")
            .expect("some settings patch");
        assert_eq!(patch.global_download_limit, Some(0));

        let unrelated = serde_json::json!({"max-overall-upload-limit": "1024", "user-agent": "UA"});
        assert!(
            settings_patch_from_rpc_global_options(unrelated.as_object().unwrap())
                .expect("no mapped fields")
                .is_none()
        );

        let bad = serde_json::json!({"max-concurrent-downloads": "abc"});
        assert!(settings_patch_from_rpc_global_options(bad.as_object().unwrap()).is_err());

        let bad_allocation = serde_json::json!({"file-allocation": "posix"});
        let errors = settings_patch_from_rpc_global_options(bad_allocation.as_object().unwrap())
            .expect_err("invalid file-allocation must be a field error");
        assert_eq!(errors[0].0, "file_allocation");
        let bad_type = serde_json::json!({"file-allocation": 1});
        assert!(settings_patch_from_rpc_global_options(bad_type.as_object().unwrap()).is_err());
    }

    #[test]
    fn file_allocation_defaults_sanitizes_and_validates() {
        assert_eq!(AppSettings::default().file_allocation, "falloc");
        let legacy: AppSettings = serde_json::from_str("{}").expect("missing field defaults");
        assert_eq!(legacy.file_allocation, "falloc");

        let mut invalid: AppSettings =
            serde_json::from_str(r#"{"file_allocation":"posix"}"#).unwrap();
        sanitize_file_allocation(&mut invalid);
        assert_eq!(invalid.file_allocation, "falloc");
        let mut none = AppSettings {
            file_allocation: "none".to_string(),
            ..AppSettings::default()
        };
        sanitize_file_allocation(&mut none);
        assert_eq!(none.file_allocation, "none");

        let authorized = vec![root()];
        let current = AppSettings::initial(&authorized, 16800);
        for allocation in ["none", "falloc"] {
            let next = apply_patch(
                &current,
                &SettingsPatch {
                    file_allocation: Some(allocation.to_string()),
                    ..Default::default()
                },
                &authorized,
            )
            .expect("falloc/none accepted");
            assert_eq!(next.file_allocation, allocation);
        }
        let errors = apply_patch(
            &current,
            &SettingsPatch {
                file_allocation: Some("posix".to_string()),
                ..Default::default()
            },
            &authorized,
        )
        .expect_err("other values rejected");
        assert_eq!(errors[0].0, "file_allocation");
        assert!(errors[0].1.contains("falloc") && errors[0].1.contains("none"));

        let saved_none = AppSettings {
            file_allocation: "none".to_string(),
            ..current.clone()
        };
        assert!(aria2_related_change(&current, &saved_none));
        assert_eq!(
            effective_without_engine(&saved_none, 16999).file_allocation,
            "none"
        );
    }

    #[test]
    fn origin_normalization_matches_web_validation() {
        assert_eq!(
            normalize_origin(" HTTPS://PikPak-Web-8dq.pages.dev/ "),
            Some("https://pikpak-web-8dq.pages.dev".to_string())
        );
        assert_eq!(
            normalize_origin("http://localhost:5173"),
            Some("http://localhost:5173".to_string())
        );
        assert_eq!(normalize_origin("https://example.com/path"), None);
        assert_eq!(normalize_origin("ftp://example.com"), None);
        assert_eq!(normalize_origin(""), None);
    }
}
