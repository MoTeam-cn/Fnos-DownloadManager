//! Loading and saving the persisted `app_settings` row.

use std::path::PathBuf;

use sqlx::SqlitePool;

use super::constants::SETTINGS_KEY;
use super::model::AppSettings;
use super::sanitize::{clamp_max_concurrent, sanitize_default_dir, sanitize_file_allocation};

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
