//! Persistent app settings (SQLite `settings` row) and aria2 global-option mapping.
//! Shape matches web/src/types/api.ts AppSettings / SettingsPayload.

mod aria2;
mod constants;
mod model;
mod patch;
mod persistence;
mod sanitize;

pub use aria2::{
    aria2_global_options, aria2_related_change, effective_from_global_option,
    effective_without_engine, settings_patch_from_rpc_global_options,
};
pub use constants::{
    FILE_ALLOCATION_FALLOC, FILE_ALLOCATION_NONE, LISTEN_PORT_MAX, LISTEN_PORT_MIN,
    MAX_CONCURRENT_MAX, MAX_CONCURRENT_MIN, MAX_CONN_MAX, MAX_CONN_MIN, PIKPAK_DEFAULT_ORIGIN,
    SETTINGS_KEY, SPLIT_MAX, SPLIT_MIN,
};
pub use model::{AppSettings, SettingsPatch};
pub use patch::{apply_patch, normalize_origin};
pub use persistence::{load_settings, save_settings};
pub use sanitize::{
    clamp_max_concurrent, sanitize_default_dir, sanitize_file_allocation, valid_file_allocation,
};

#[cfg(test)]
mod tests;
