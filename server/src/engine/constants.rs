//! Timeouts and restart/backoff tuning shared by the aria2 sidecar lifecycle and supervisor.

use std::time::Duration;

pub(super) const READY_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const RESTART_BASE_MS: u64 = 500;
pub(super) const RESTART_MAX_MS: u64 = 30_000;
#[cfg(windows)]
pub(super) const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;
