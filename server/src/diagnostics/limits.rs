//! Size and count limits shared by log-file discovery, ring export and bundle assembly.

/// Hard upper bound for a diagnostic bundle download.
pub const MAX_BUNDLE_BYTES: usize = 8 * 1024 * 1024;
/// Longest tail kept from a single server/app log file.
pub const MAX_LOG_TAIL_BYTES: usize = 512 * 1024;
/// At most this many log files are tailed into one bundle (newest / most relevant first).
pub const MAX_LOG_FILES: usize = 6;
/// Cap for the exported in-memory debug log text.
pub const MAX_RING_EXPORT_BYTES: usize = 2_500_000;
pub(super) const MAX_DISCOVERED_LOG_FILES: usize = 32;
pub(super) const MIN_LOG_TAIL_BYTES: usize = 4 * 1024;
pub(super) const META_RESERVE: usize = 64 * 1024;
pub(super) const MIN_BUNDLE_BUDGET: usize = 256 * 1024;
