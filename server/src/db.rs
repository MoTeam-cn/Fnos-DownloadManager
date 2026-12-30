//! SQLite pool, pre-migration backup and declarative schema auto-migration
//! (GORM `AutoMigrate` style).
//!
//! There are no hand-written SQL migration files anymore: the schema is declared by the
//! models in [`crate::models`] and reconciled with the database at startup by
//! [`crate::schema::auto_migrate`]. Before an *existing* database is migrated it is
//! snapshotted with SQLite `VACUUM INTO` into the same directory
//! (`<db-file>.bak-<unix-ms>`); the latest [`BACKUP_RETENTION`] snapshots are kept. If the
//! backup cannot be created, startup aborts and the migration does not run.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

use crate::error::StartupError;

/// How many pre-migration backups are kept per database file.
pub const BACKUP_RETENTION: usize = 5;
/// Infix between the database file name and the unix-millisecond timestamp.
const BACKUP_INFIX: &str = ".bak-";

/// Open (creating if missing) the SQLite database and run the declarative auto-migration.
///
/// Signature is kept from the SQLx-migrations era: callers still get a ready-to-use pool.
/// If the database file already existed before this call, a consistent `VACUUM INTO`
/// snapshot is written next to it first; a failed backup aborts startup before any schema
/// change. The migration plan/result is logged; use [`crate::schema::auto_migrate`] directly
/// when the structured report is needed (tests do).
pub async fn connect_and_migrate(db_path: &Path) -> Result<SqlitePool, StartupError> {
    let backup_dir = match db_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    connect_and_migrate_with_backup_dir(db_path, &backup_dir).await
}

/// Shared implementation; `backup_dir` is the database file's directory in production and
/// is injectable so tests can force a backup failure without touching filesystem ACLs.
async fn connect_and_migrate_with_backup_dir(
    db_path: &Path,
    backup_dir: &Path,
) -> Result<SqlitePool, StartupError> {
    // Decide before connecting: a brand-new database (file missing) needs no backup.
    let existed_before_connect = db_path.exists();
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let options = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(options)
        .await?;

    if existed_before_connect {
        // Back up the existing database *before* auto_migrate can touch the schema. A
        // failure here is fatal: startup must never migrate without a snapshot.
        match create_backup(&pool, db_path, backup_dir).await {
            Ok(path) => tracing::info!(
                backup = %path.display(),
                "pre-migration database backup created (VACUUM INTO snapshot)"
            ),
            Err(error) => {
                pool.close().await;
                return Err(error);
            }
        }
    }

    let report = match crate::schema::auto_migrate(&pool, crate::models::all()).await {
        Ok(report) => report,
        Err(error) => {
            pool.close().await;
            return Err(error.into());
        }
    };
    if report.is_empty() {
        tracing::info!("database schema is up to date (declarative auto-migrate, 0 changes)");
    } else {
        tracing::info!(
            tables_created = ?report.tables_created,
            columns_added = report.columns_added.len(),
            tables_rebuilt = ?report.tables_rebuilt.iter().map(|rebuild| rebuild.table.as_str()).collect::<Vec<_>>(),
            indexes_created = ?report.indexes_created,
            changes = report.change_count(),
            "declarative schema auto-migration applied"
        );
    }

    // Startup/migration succeeded: enforce the retention limit for this database's backups
    // (also cleans stale snapshots left next to a recreated database file). Pruning problems
    // are only warnings — they must never fail an otherwise healthy startup.
    match prune_backups(db_path, backup_dir, BACKUP_RETENTION) {
        Ok(removed) if removed > 0 => {
            tracing::info!(
                removed,
                keep = BACKUP_RETENTION,
                "pruned old pre-migration database backups"
            );
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(
            dir = %backup_dir.display(),
            %error,
            "failed to prune old pre-migration database backups (continuing)"
        ),
    }
    Ok(pool)
}

/// Prefix shared by every backup of `db_path`: `<db-file>.bak-` + unix milliseconds.
fn backup_prefix(db_path: &Path) -> String {
    let file_name = db_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("modl.db");
    format!("{file_name}{BACKUP_INFIX}")
}

/// Milliseconds since the Unix epoch (0 if the clock is before the epoch).
fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0)
}

/// First unused `<prefix><ms>` in `backup_dir`, starting at `start_ms` and bumping the
/// timestamp on collision. This avoids the classic same-millisecond `VACUUM INTO` failure
/// (`output file already exists`) and keeps names in creation order for retention sorting.
fn next_free_backup_path(backup_dir: &Path, prefix: &str, start_ms: u128) -> Option<PathBuf> {
    let mut ms = start_ms;
    for _ in 0..100_000 {
        let candidate = backup_dir.join(format!("{prefix}{ms}"));
        if !candidate.exists() {
            return Some(candidate);
        }
        ms += 1;
    }
    None
}

/// Create a consistent SQLite snapshot of the currently open database via `VACUUM INTO`.
///
/// `VACUUM INTO` reads one consistent snapshot of the live database (including committed
/// WAL content, unlike a raw file copy) and writes a standalone database file. The target
/// must not exist; names are allocated collision-free above.
async fn create_backup(
    pool: &SqlitePool,
    db_path: &Path,
    backup_dir: &Path,
) -> Result<PathBuf, StartupError> {
    let prefix = backup_prefix(db_path);
    for _attempt in 0..8 {
        let Some(candidate) = next_free_backup_path(backup_dir, &prefix, unix_ms()) else {
            return Err(StartupError::Backup(format!(
                "could not allocate a backup file name with prefix `{prefix}` in `{}`",
                backup_dir.display()
            )));
        };
        let Some(candidate_str) = candidate.to_str() else {
            return Err(StartupError::Backup(format!(
                "backup path is not valid UTF-8: {}",
                candidate.display()
            )));
        };
        // `VACUUM INTO` takes an SQL expression; the path is a bound parameter, never
        // interpolated, so there is no quoting/injection concern for unusual directories.
        match sqlx::query("VACUUM INTO ?")
            .bind(candidate_str)
            .execute(pool)
            .await
        {
            Ok(_) => return Ok(candidate),
            Err(error) => {
                // Another process/connection may have created this exact name between our
                // exists() check and VACUUM INTO; retry with the next free timestamp.
                let message = error.to_string();
                if candidate.exists() && message.to_ascii_lowercase().contains("already exists") {
                    continue;
                }
                return Err(StartupError::Backup(format!(
                    "VACUUM INTO `{}` failed for database `{}`: {error}",
                    candidate.display(),
                    db_path.display()
                )));
            }
        }
    }
    Err(StartupError::Backup(format!(
        "could not create a pre-migration backup with prefix `{prefix}` in `{}` after 8 attempts",
        backup_dir.display()
    )))
}

/// Keep the newest `keep` backups matching the database's prefix and delete older ones.
/// Individual delete failures are logged as warnings and do not fail the caller.
fn prune_backups(db_path: &Path, backup_dir: &Path, keep: usize) -> Result<usize, std::io::Error> {
    let prefix = backup_prefix(db_path);
    let mut backups: Vec<(String, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(backup_dir)? {
        let Ok(entry) = entry else { continue };
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if !name.starts_with(&prefix) {
            continue;
        }
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        backups.push((name.to_string(), path));
    }
    // Names embed a fixed-width unix-ms timestamp, so lexical order == creation order.
    backups.sort_by(|left, right| left.0.cmp(&right.0));
    let remove_count = backups.len().saturating_sub(keep);
    let mut removed = 0usize;
    for (_, path) in backups.into_iter().take(remove_count) {
        match std::fs::remove_file(&path) {
            Ok(()) => {
                removed += 1;
                tracing::info!(backup = %path.display(), "removed old pre-migration database backup");
            }
            Err(error) => tracing::warn!(
                backup = %path.display(),
                %error,
                "failed to remove old pre-migration database backup (continuing)"
            ),
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn seed_old_db(path: &Path) {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('legacy', 'yes')")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    }

    fn backup_files(dir: &Path) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(|name| name.contains(BACKUP_INFIX))
                        .unwrap_or(false)
            })
            .collect();
        files.sort();
        files
    }

    #[tokio::test]
    async fn backup_failure_aborts_startup_before_migration() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("modl.db");
        seed_old_db(&db_path).await;

        // Point backups at a directory that does not exist: VACUUM INTO cannot create the
        // target, so the backup fails and startup must abort without running auto_migrate.
        let missing_backup_dir = dir.path().join("no-such-backup-dir");
        let error = connect_and_migrate_with_backup_dir(&db_path, &missing_backup_dir)
            .await
            .expect_err("startup must fail when the pre-migration backup cannot be created");
        assert!(
            matches!(error, StartupError::Backup(_)),
            "unexpected error: {error}"
        );
        let text = error.to_string();
        assert!(
            text.contains("backup"),
            "error lacks backup context: {text}"
        );

        // No migration ran: only the old settings table exists and its row is intact.
        let options = SqliteConnectOptions::new()
            .filename(&db_path)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            tables,
            vec!["settings"],
            "auto_migrate must not run after a failed backup"
        );
        let legacy: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'legacy'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(legacy, "yes");
        pool.close().await;
        assert!(
            backup_files(dir.path()).is_empty(),
            "no backup file should exist"
        );
    }

    #[test]
    fn backup_names_avoid_same_millisecond_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = "modl.db.bak-";
        let first = next_free_backup_path(dir.path(), prefix, 1_700_000_000_000).unwrap();
        assert_eq!(
            first.file_name().unwrap().to_str().unwrap(),
            "modl.db.bak-1700000000000"
        );
        std::fs::write(&first, b"occupied").unwrap();
        let second = next_free_backup_path(dir.path(), prefix, 1_700_000_000_000).unwrap();
        assert_eq!(
            second.file_name().unwrap().to_str().unwrap(),
            "modl.db.bak-1700000000001"
        );
        std::fs::write(&second, b"occupied").unwrap();
        let third = next_free_backup_path(dir.path(), prefix, 1_700_000_000_000).unwrap();
        assert_eq!(
            third.file_name().unwrap().to_str().unwrap(),
            "modl.db.bak-1700000000002"
        );
    }
}
