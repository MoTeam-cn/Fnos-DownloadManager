//! Sanitizing persisted and legacy settings against current bounds and authorized dirs.

use std::path::PathBuf;

use crate::paths;

use super::constants::{FILE_ALLOCATION_FALLOC, FILE_ALLOCATION_NONE, MAX_CONCURRENT_MAX};
use super::model::{default_file_allocation, AppSettings};

/// Clamp legacy stored `max_concurrent` values above the current upper bound (1–5) down to 5.
/// Values already within 1..=5 are preserved; this only guards old rows after the limit was lowered.
pub fn clamp_max_concurrent(settings: &mut AppSettings) {
    if settings.max_concurrent > MAX_CONCURRENT_MAX as u32 {
        settings.max_concurrent = MAX_CONCURRENT_MAX as u32;
    }
}

/// A missing `file_allocation` field already deserializes to `falloc` via serde; an invalid
/// stored value (old/hand-edited row) also falls back to `falloc` here before it can reach aria2.
pub fn sanitize_file_allocation(settings: &mut AppSettings) {
    if !valid_file_allocation(&settings.file_allocation) {
        settings.file_allocation = default_file_allocation();
    }
}

pub fn valid_file_allocation(value: &str) -> bool {
    value == FILE_ALLOCATION_FALLOC || value == FILE_ALLOCATION_NONE
}

pub fn sanitize_default_dir(settings: &mut AppSettings, authorized: &[PathBuf]) {
    if authorized.is_empty() {
        settings.default_dir.clear();
        return;
    }
    let still_allowed = paths::clean_absolute(&settings.default_dir)
        .map(|candidate| {
            let roots = paths::clean_roots(authorized);
            roots.iter().any(|root| candidate.starts_with(root))
        })
        .unwrap_or(false);
    if !still_allowed {
        settings.default_dir = paths::display_path(&authorized[0]);
    }
}
