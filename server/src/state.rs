//! Shared application state and first-run signing-key handling.

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, RwLock};

use rand::rngs::OsRng;
use rand::RngCore;
use sqlx::SqlitePool;

use crate::auth::jwt::JwtService;
use crate::auth::limiter::LoginLimiter;
use crate::auth::password::PasswordService;
use crate::clock::{Clock, SystemClock};
use crate::config::AppConfig;
use crate::db;
use crate::engine::Aria2Manager;
use crate::error::StartupError;
use crate::hub::Hub;

/// Cloneable handle shared by all Axum handlers (cheap: one `Arc`).
#[derive(Clone)]
pub struct AppState {
    inner: Arc<AppInner>,
}

pub struct AppInner {
    pub config: AppConfig,
    pub db: SqlitePool,
    pub clock: Arc<dyn Clock>,
    pub jwt: JwtService,
    pub passwords: PasswordService,
    pub limiter: LoginLimiter,
    pub started_at_unix: i64,
    pub engine: Arc<Aria2Manager>,
    pub hub: Arc<Hub>,
    /// Live fnOS shared-directory allow-list. Seeded from TRIM_DATA_ACCESSIBLE_PATHS and
    /// replaced atomically after an in-app picker refresh via the fnOS gateway.
    pub authorized_dirs: Arc<RwLock<Vec<PathBuf>>>,
    /// The port this process actually listens on (set from the bound listener in main).
    pub listen_port: AtomicU16,
}

impl Deref for AppState {
    type Target = AppInner;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl AppState {
    /// Production entry point: real system clock, file-backed signing key, SQLite pool.
    pub async fn initialize(config: AppConfig) -> Result<Self, StartupError> {
        Self::initialize_with_clock(config, Arc::new(SystemClock)).await
    }

    /// Same as `initialize`, with an injected clock (tests advance time without sleeping).
    pub async fn initialize_with_clock(
        config: AppConfig,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, StartupError> {
        fs::create_dir_all(&config.data_dir)?;
        let signing_secret = load_or_create_signing_key(&config.jwt_key_path)?;
        let db = db::connect_and_migrate(&config.db_path).await?;
        let started_at_unix = clock.now_unix();
        let state = Self::from_parts(config, db, signing_secret, clock, started_at_unix);
        state.engine.start();
        state.hub.start(state.clone());
        Ok(state)
    }

    /// Assemble state from already-initialized parts.
    pub fn from_parts(
        config: AppConfig,
        db: SqlitePool,
        signing_secret: [u8; 32],
        clock: Arc<dyn Clock>,
        started_at_unix: i64,
    ) -> Self {
        let jwt = JwtService::new(signing_secret, config.access_ttl_seconds);
        let passwords = PasswordService::new(config.argon2);
        let limiter = LoginLimiter::new(config.login_limit);
        let authorized_dirs = Arc::new(RwLock::new(config.authorized_dirs.clone()));
        let engine = Aria2Manager::new(&config, db.clone(), authorized_dirs.clone());
        let hub = Hub::new();
        let listen_port = config.listen.port();
        Self {
            inner: Arc::new(AppInner {
                config,
                db,
                clock,
                jwt,
                passwords,
                limiter,
                started_at_unix,
                engine,
                hub,
                authorized_dirs,
                listen_port: AtomicU16::new(listen_port),
            }),
        }
    }

    /// Port this process is actually listening on (updated after bind in `main`).
    pub fn listen_port(&self) -> u16 {
        self.inner.listen_port.load(Ordering::SeqCst)
    }

    /// Called by `main` once the TCP listener is bound (resolves `:0` to the real port).
    pub fn set_listen_port(&self, port: u16) {
        self.inner.listen_port.store(port, Ordering::SeqCst);
    }

    /// Snapshot of the currently authorized directories (cheap; these lists are tiny).
    pub fn authorized_dirs(&self) -> Vec<PathBuf> {
        self.inner
            .authorized_dirs
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Replace the allow-list after a successful fnOS gateway refresh. The engine shares the
    /// same allocation, so its next settings sanitisation sees the same authoritative list.
    pub fn replace_authorized_dirs(&self, dirs: Vec<PathBuf>) {
        *self
            .inner
            .authorized_dirs
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = dirs;
    }
}

/// Load the 32-byte HS256 signing key from disk, or generate it once with the OS CSPRNG.
/// The key is stored raw in the app-private data directory and is never written to the DB or logs.
/// A corrupt key file (wrong length) aborts startup instead of silently rotating the key.
pub fn load_or_create_signing_key(path: &Path) -> Result<[u8; 32], StartupError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    for _ in 0..3 {
        match fs::read(path) {
            Ok(bytes) => return key_from_bytes(path, &bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let mut key = [0u8; 32];
                OsRng.fill_bytes(&mut key);
                let mut options = fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                match options.open(path) {
                    Ok(mut file) => {
                        use std::io::Write;
                        file.write_all(&key)?;
                        file.sync_all()?;
                        return Ok(key);
                    }
                    // Another process won the creation race: loop and read its key.
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(err) => return Err(err.into()),
                }
            }
            Err(err) => return Err(err.into()),
        }
    }
    Err(StartupError::Config(format!(
        "could not load or create JWT signing key at {}",
        path.display()
    )))
}

fn key_from_bytes(path: &Path, bytes: &[u8]) -> Result<[u8; 32], StartupError> {
    if bytes.len() != 32 {
        return Err(StartupError::Config(format!(
            "JWT signing key at {} must be exactly 32 bytes, found {}; refusing to start",
            path.display(),
            bytes.len()
        )));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(bytes);
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_then_reuses_the_same_signing_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("jwt-signing.key");
        let first = load_or_create_signing_key(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap().len(), 32);
        let second = load_or_create_signing_key(&path).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn refuses_a_corrupt_key_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jwt-signing.key");
        fs::write(&path, b"too short").unwrap();
        assert!(load_or_create_signing_key(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"too short");
    }
}
