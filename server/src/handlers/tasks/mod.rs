//! Task REST API: snapshot, detail, add URI/torrent, pause/unpause/retry, remove/bulk,
//! pause-all/unpause-all. All writes validate directories against fnOS authorized roots.
//!
//! Implementation lives in focused submodules; the public paths of this module are preserved
//! through the re-exports below.

mod add_torrent;
mod add_uri;
mod bulk;
mod common;
mod confirm;
mod control;
mod files;
mod local_files;
mod meta_recheck;
mod read;
mod types;

pub use add_torrent::add_torrent;
pub use add_uri::add_uri;
pub use bulk::bulk_tasks;
pub use confirm::confirm_task;
pub use control::{pause_all, pause_task, retry_task, unpause_all, unpause_task};
pub use files::delete_task;
pub use local_files::list_local_files;
pub use meta_recheck::recheck_meta;
pub use read::{get_snapshot, get_task, get_task_file_context};
pub use types::{
    AddTaskOptions, AddTorrentOutcome, AddUriInput, AddUriOutcome, BulkInput, BulkOutcome,
    ConfirmInput, DeleteQuery, MAX_TORRENT_BYTES,
};
