//! Numeric bounds, storage keys and fixed option strings shared across settings submodules.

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
