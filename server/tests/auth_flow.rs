//! Auth flow integration tests, split by topic into `auth_flow/`.
//! The module root keeps `common` and the submodule wiring.

mod common;

#[path = "auth_flow/mod.rs"]
mod auth_flow;
