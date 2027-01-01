//! Diagnostics support: redaction, log-file discovery/tailing and the redacted support bundle.
//!
//! The bundle is a plain ZIP (stored/deflated entries, no encryption) with a single root folder
//! 'modl-diagnostics-<UTC stamp>/'. It contains a summary, redacted settings, the in-memory debug
//! log ring, and tail slices of the server/app log files that are available in the data directory.
//! Total size is capped at 8 MiB (MAX_BUNDLE_BYTES) and each log file contributes at most the
//! last 512 KiB; the byte budget is enforced while the archive is assembled.
//!
//! Redaction runs on every dynamic text before it enters the ring or the bundle. Secrets are
//! never read from the database or key files in the first place: the bundle only contains an
//! allow-listed settings projection, ring entries and text log tails.

mod bundle;
mod limits;
mod log_files;
mod redaction;

#[cfg(test)]
mod tests;

pub use bundle::{build_bundle, bundle_limits, Bundle, BundleFile, BundleInput, BundleLimits};
pub use limits::{MAX_BUNDLE_BYTES, MAX_LOG_FILES, MAX_LOG_TAIL_BYTES, MAX_RING_EXPORT_BYTES};
pub use log_files::{discover_log_files, LogFileInfo};
pub use redaction::redact_text;
