//! SQLite pool + declarative schema auto-migration (GORM `AutoMigrate` style).
//!
//! There are no hand-written SQL migration files anymore: the schema is declared by the
//! models in [`crate::models`] and reconciled with the database at startup by
//! [`crate::schema::auto_migrate`].

use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

use crate::error::StartupError;

/// Open (creating if missing) the SQLite database and run the declarative auto-migration.
///
/// Signature is kept from the SQLx-migrations era: callers still get a ready-to-use pool.
/// The migration plan/result is logged; use [`crate::schema::auto_migrate`] directly when
/// the structured report is needed (tests do).
pub async fn connect_and_migrate(db_path: &Path) -> Result<SqlitePool, StartupError> {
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
    let report = crate::schema::auto_migrate(&pool, crate::models::all()).await?;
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
    Ok(pool)
}
