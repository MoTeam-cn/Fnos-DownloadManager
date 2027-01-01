//! aria2 sidecar lifecycle + engine info shared by `/api/system`, snapshots and SSE.
//!
//! `MODL_ARIA2_BIN` points at aria2c. When unset/missing the engine is simply `not_configured`
//! (no crash, no spawn). When set, a supervisor task writes a 0600 runtime conf file with a
//! random loopback port + random `rpc-secret`, spawns `aria2c --conf-path <conf>` (so the secret
//! and port never appear in argv or logs), waits for `aria2.getVersion`, and watches the child:
//! crashes are restarted with exponential backoff while EngineInfo reports status/restarting/
//! restartCount/lastError. On shutdown it calls `aria2.saveSession` + `aria2.shutdown`.

pub mod rpc;

mod config;
mod constants;
mod info;
mod lifecycle;
mod orphan;
mod state;
mod supervisor;
#[cfg(test)]
mod tests;

pub use info::EngineInfo;
pub use rpc::{Endpoint, EngineError};
pub use state::Aria2Manager;
