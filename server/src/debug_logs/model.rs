//! Core debug log data types, constants and level normalization.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Number of entries kept in the in-memory debug log ring.
pub const RING_CAPACITY: usize = 500;
/// Longest single message kept in memory (characters, after redaction).
pub const MAX_MESSAGE_CHARS: usize = 4000;
pub(super) const MAX_TARGET_CHARS: usize = 96;

/// Known log levels, from most to least severe.
pub const LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// One in-memory debug log entry. Matches `web/src/types/api.ts` `DebugLogEntry`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DebugLogEntry {
    /// Monotonic sequence number (newest = largest) within the current ring generation.
    pub seq: u64,
    /// Last time this message was seen (RFC 3339 UTC, millisecond precision).
    pub at: String,
    /// First time this message was seen.
    pub first_at: String,
    /// Lower-case level: error | warn | info | debug | trace.
    pub level: String,
    /// Module / tracing target (the `module` of the entry).
    pub target: String,
    /// Redacted message text (other tracing fields are appended as `key=value`).
    pub message: String,
    /// Consecutive identical messages are merged; this is how many occurrences were seen.
    pub repeat_count: u32,
}

/// Ring statistics exposed by `GET /api/diagnostics/logs` and `/api/diagnostics/info`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DebugLogStats {
    pub capacity: usize,
    pub count: usize,
    /// Entries evicted from the front of the ring because it was full (cumulative).
    pub dropped: u64,
    /// Total `push` calls since the ring was created or last cleared.
    pub total_pushed: u64,
    pub next_seq: u64,
    /// Rough memory footprint of the entries (message + target + fixed overhead).
    pub approx_bytes: usize,
    /// Number of ring entries per level (merged repeats count once).
    pub counts_by_level: BTreeMap<String, usize>,
}

/// Lower-case canonical level name; unknown values fall back to `info`.
pub fn normalize_level(level: &str) -> String {
    let lower = level.trim().to_ascii_lowercase();
    if LEVELS.contains(&lower.as_str()) {
        lower
    } else {
        "info".to_string()
    }
}

/// True when `level` is one of [`LEVELS`] (case-insensitive).
pub fn is_known_level(level: &str) -> bool {
    LEVELS.contains(&level.trim().to_ascii_lowercase().as_str())
}
