//! aria2 task normalization (strict web contract), task_meta helpers, snapshot fetch, stats.

mod collection;
mod errors;
mod magnet;
mod meta;
mod model;
mod normalize;
mod revocation;
mod snapshot;

#[cfg(test)]
mod tests;

pub use collection::{build_tasks, stats};
pub use errors::engine_error_to_app;
pub use magnet::reconcile_pending_magnets;
pub use meta::{
    list_task_meta, load_one_task_meta, load_task_meta, record_task_meta, record_task_meta_full,
    remove_task_meta, update_confirm_state, update_task_options,
};
pub use model::{
    ApiErrorBody, OutcomeError, Snapshot, Task, TaskFile, TaskMeta, TaskStats, CONFIRM_CONFIRMED,
    CONFIRM_METADATA, CONFIRM_PENDING,
};
pub use normalize::{
    awaiting_confirmation, base_name, blocks_unpause, normalize_task, parse_opt_i64, parse_u64,
    source_kind_for_uri,
};
pub use revocation::pause_unauthorized_tasks;
pub use snapshot::{fetch_snapshot, fetch_task};
