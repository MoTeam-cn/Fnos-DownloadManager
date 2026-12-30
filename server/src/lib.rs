//! MoDL backend foundation (S0/S1 auth slice).
//!
//! Single port, zero cookies: short-lived HS256 access JWTs in `Authorization: Bearer`,
//! opaque rotating refresh tokens stored hashed in SQLite, Argon2id admin password.
//! No aria2 integration yet; see README.md for the HTTP contract and run instructions.

pub mod auth;
pub mod clock;
pub mod config;
pub mod db;
pub mod error;
pub mod extract;
pub mod handlers;
pub mod router;
pub mod state;

pub use config::AppConfig;
pub use router::build_router;
pub use state::AppState;
