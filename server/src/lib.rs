//! MoDL backend: single-port admin API (zero cookies, Bearer JWT), aria2 sidecar gateway,
//! task REST + SSE, settings, RPC tokens with scope + authorized-directory enforcement.

// Lets `modl_macro::Model` expansions inside this crate refer to `::modl_server::schema`.
extern crate self as modl_server;

pub mod api_envelope;
pub mod audit;
pub mod auth;
pub mod authorized_dirs;
pub mod clock;
pub mod config;
pub mod db;
pub mod debug_logs;
pub mod diagnostics;
pub mod engine;
pub mod error;
pub mod extract;
pub mod file_context;
pub mod fnos;
pub mod handlers;
pub mod hub;
pub mod local_files;
pub mod ltx_suffix;
pub mod models;
pub mod paths;
pub mod router;
pub mod schema;
pub mod settings;
pub mod state;
pub mod task_meta_recheck;
pub mod tasks;
pub mod tokens;

pub use config::AppConfig;
pub use router::build_router;
pub use state::AppState;
