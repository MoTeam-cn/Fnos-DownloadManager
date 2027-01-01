//! fnOS authorized directories (`TRIM_DATA_ACCESSIBLE_PATHS`) and safe path resolution.
//!
//! Rules (design §5.4): a download directory is only accepted when it is inside one of the
//! authorized roots, on a component boundary, with no `..` components and no symlink escape.
//! fnOS uses colon-separated paths; on Windows a drive-letter colon ("E:/dir") is not a separator.

mod clean;
mod error;
mod parse;
mod resolve;
#[cfg(test)]
mod tests;

pub use clean::{clean_absolute, clean_roots, display_list, display_path};
pub use error::DirError;
pub use parse::{parse_authorized_paths, split_path_list, validate_authorized_roots};
pub use resolve::{resolve_dir_for_token, resolve_dir_in_roots};
