//! Redacted ZIP support-bundle assembly: public types, content rendering and archive writing.

mod archive;
mod build;
mod log_tail;
mod render;
mod summary;
mod types;

pub use build::build_bundle;
pub use types::{bundle_limits, Bundle, BundleFile, BundleInput, BundleLimits};
