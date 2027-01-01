//! In-memory debug log ring + a `tracing` layer that fills it.
//!
//! `main` attaches [`DebugLogLayer`] to the same subscriber that writes to stdout, so recent
//! log events stay available to the authenticated diagnostics API without changing the existing
//! stdout / `modl.log` pipeline. Entries are capped (a ring of [`RING_CAPACITY`]) and redacted
//! before they enter memory; they are redacted again when exported.

mod global_ring;
mod layer;
mod model;
mod ring;

#[cfg(test)]
mod tests;

pub use global_ring::{clear, global, push, recent, snapshot_all, stats};
pub use layer::{capture_layer, DebugLogLayer};
pub use model::{is_known_level, normalize_level, DebugLogEntry, DebugLogStats};
pub use model::{LEVELS, MAX_MESSAGE_CHARS, RING_CAPACITY};
pub use ring::DebugLogRing;
