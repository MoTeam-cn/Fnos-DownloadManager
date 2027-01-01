//! Shared state for the aria2 manager and the inner handle used by its submodules.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use sqlx::SqlitePool;
use tokio::sync::Notify;

use super::info::EngineState;
use super::rpc::Endpoint;

pub struct Aria2Manager {
    pub(super) inner: Arc<Aria2Inner>,
}

pub(super) struct Aria2Inner {
    pub(super) bin: Option<PathBuf>,
    pub(super) conf_path: PathBuf,
    pub(super) session_path: PathBuf,
    pub(super) http: reqwest::Client,
    pub(super) db: SqlitePool,
    pub(super) authorized_dirs: Arc<RwLock<Vec<PathBuf>>>,
    pub(super) default_listen_port: u16,
    pub(super) state: RwLock<EngineState>,
    pub(super) endpoint: RwLock<Option<Endpoint>>,
    pub(super) shutdown: Notify,
    pub(super) stop_requested: AtomicBool,
    pub(super) supervisor: Mutex<Option<tokio::task::JoinHandle<()>>>,
    pub(super) started: AtomicBool,
}
