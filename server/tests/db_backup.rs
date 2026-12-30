//! Integration tests for the automatic pre-migration SQLite backup in `db::connect_and_migrate`.
//!
//! Covered: no backup for a brand-new database; one consistent `VACUUM INTO` snapshot for an
//! existing database (including WAL-resident data); retention of the latest 5 snapshots; and an
//! old-schema database whose pre-migration snapshot survives the migration untouched.

use std::path::{Path, PathBuf};

use modl_server::db::connect_and_migrate;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use tempfile::TempDir;

fn backup_files(dir: &Path, db_file_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{db_file_name}.bak-");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.starts_with(&prefix))
                    .unwrap_or(false)
        })
        .collect();
    files.sort_by(|left, right| left.file_name().cmp(&right.file_name()));
    files
}

fn backup_names(files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_string())
        .collect()
}

async fn open_read_only(path: &Path) -> SqlitePool {
    let options = SqliteConnectOptions::new().filename(path).read_only(true);
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("open sqlite file read-only")
}

async fn setting(pool: &SqlitePool, key: &str) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await
        .unwrap()
}

async fn table_columns(pool: &SqlitePool, table: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
        .bind(table)
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn user_tables(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

// ---------------------------------------------------------------------------------------
// 1. New DB -> no backup. Existing DB -> one consistent snapshot that includes WAL data.
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn fresh_database_has_no_backup_and_existing_database_gets_a_wal_consistent_snapshot() {
    let dir: TempDir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("modl.db");

    let first = connect_and_migrate(&db_path).await.expect("fresh migrate");
    assert!(
        backup_files(dir.path(), "modl.db").is_empty(),
        "a brand-new database must not create a backup"
    );

    // Write through this pool and keep it open: the row can live only in the -wal file, so
    // a naive copy of just the main DB file would miss it. VACUUM INTO must include it.
    sqlx::query("INSERT INTO settings (key, value) VALUES ('theme', 'dark')")
        .execute(&first)
        .await
        .unwrap();

    let second = connect_and_migrate(&db_path)
        .await
        .expect("second startup on existing DB");
    let files = backup_files(dir.path(), "modl.db");
    assert_eq!(
        files.len(),
        1,
        "existing database should get exactly one backup: {files:?}"
    );
    let name = files[0].file_name().unwrap().to_str().unwrap().to_string();
    assert!(
        name.starts_with("modl.db.bak-"),
        "unexpected backup name: {name}"
    );
    assert!(
        name["modl.db.bak-".len()..]
            .chars()
            .all(|c| c.is_ascii_digit()),
        "backup name must carry a unix-ms timestamp: {name}"
    );

    let snapshot = open_read_only(&files[0]).await;
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&snapshot)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    assert_eq!(
        setting(&snapshot, "theme").await.as_deref(),
        Some("dark"),
        "the snapshot must include WAL-resident data"
    );
    let core_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('settings', 'admins', 'api_tokens')",
    )
    .fetch_one(&snapshot)
    .await
    .unwrap();
    assert_eq!(
        core_tables, 3,
        "backup must be a complete copy of the database"
    );
    snapshot.close().await;
    first.close().await;
    second.close().await;
}

// ---------------------------------------------------------------------------------------
// 2. Retention: latest 5 backups kept, oldest pruned, newest present with latest data
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn retention_keeps_the_latest_five_backups() {
    let dir: TempDir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("modl.db");

    let first = connect_and_migrate(&db_path).await.unwrap();
    sqlx::query("INSERT INTO settings (key, value) VALUES ('gen', 'v0')")
        .execute(&first)
        .await
        .unwrap();
    first.close().await;

    let mut names_after_five = Vec::new();
    for generation in 1..=6u32 {
        let pool = connect_and_migrate(&db_path)
            .await
            .unwrap_or_else(|error| panic!("generation {generation} startup failed: {error}"));
        let files = backup_files(dir.path(), "modl.db");
        if generation == 5 {
            assert_eq!(
                files.len(),
                5,
                "five backups before pruning starts: {files:?}"
            );
            names_after_five = backup_names(&files);
        }
        // The backup taken by this startup saw the marker written by the previous one.
        sqlx::query("UPDATE settings SET value = ? WHERE key = 'gen'")
            .bind(format!("v{generation}"))
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    }

    let files = backup_files(dir.path(), "modl.db");
    assert_eq!(
        files.len(),
        5,
        "only the latest 5 backups may remain: {files:?}"
    );
    let names = backup_names(&files);
    let newest = names.last().unwrap().clone();
    assert!(
        !names_after_five.contains(&newest),
        "the 6th startup must have created a new newest backup {newest}; had {names_after_five:?}"
    );
    assert!(
        !names.contains(&names_after_five[0]),
        "the oldest backup {} must have been pruned; kept {names:?}",
        names_after_five[0]
    );

    // Backup k contains the marker written just before startup k: after pruning the kept
    // snapshots hold v1..v5 (v0's snapshot was the oldest and got deleted).
    let mut markers = Vec::new();
    for file in &files {
        let snapshot = open_read_only(file).await;
        markers.push(setting(&snapshot, "gen").await.expect("marker in backup"));
        let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&snapshot)
            .await
            .unwrap();
        assert_eq!(
            integrity,
            "ok",
            "backup {} is not a valid database",
            file.display()
        );
        snapshot.close().await;
    }
    assert_eq!(markers, vec!["v1", "v2", "v3", "v4", "v5"]);

    // The newest backup is the one taken by the 6th startup? No: the 6th startup backed up
    // the state after generation 5 (marker v5) *before* it wrote v6, so the newest snapshot
    // must contain v5 while the live database holds v6.
    let newest_snapshot = open_read_only(&files[files.len() - 1]).await;
    assert_eq!(
        setting(&newest_snapshot, "gen").await.as_deref(),
        Some("v5")
    );
    newest_snapshot.close().await;
    let live = open_read_only(&db_path).await;
    assert_eq!(setting(&live, "gen").await.as_deref(), Some("v6"));
    live.close().await;
}

// ---------------------------------------------------------------------------------------
// 3. Old-schema DB: snapshot is taken before the migration and is not affected by it
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn legacy_database_backup_is_taken_before_migration_and_stays_readable() {
    let dir: TempDir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("modl.db");

    // An old database: only `settings` and an `admins` table without auth_version.
    {
        let options = SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::raw_sql(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);\n\
             INSERT INTO settings (key, value) VALUES ('legacy', 'yes');\n\
             CREATE TABLE admins (id INTEGER PRIMARY KEY, password_hash TEXT NOT NULL, created_at TEXT NOT NULL);\n\
             INSERT INTO admins (id, password_hash, created_at) VALUES (1, 'oldhash', 't0');",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    }

    let pool = connect_and_migrate(&db_path)
        .await
        .expect("migrate old database with backup");
    let files = backup_files(dir.path(), "modl.db");
    assert_eq!(
        files.len(),
        1,
        "existing old DB must be backed up: {files:?}"
    );
    assert!(files[0].exists());

    // The snapshot is the pre-migration schema: no S1 tables, old admins without auth_version.
    let snapshot = open_read_only(&files[0]).await;
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&snapshot)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    assert_eq!(
        user_tables(&snapshot).await,
        vec!["admins", "settings"],
        "the backup must be the pre-migration snapshot, untouched by the migration"
    );
    assert_eq!(
        table_columns(&snapshot, "admins").await,
        vec!["id", "password_hash", "created_at"],
        "backup must still have the old admins schema"
    );
    assert_eq!(setting(&snapshot, "legacy").await.as_deref(), Some("yes"));
    let old_hash: String = sqlx::query_scalar("SELECT password_hash FROM admins WHERE id = 1")
        .fetch_one(&snapshot)
        .await
        .unwrap();
    assert_eq!(old_hash, "oldhash");
    snapshot.close().await;

    // The live database was migrated: new tables exist and the old admin gained auth_version.
    let live = open_read_only(&db_path).await;
    let live_tables = user_tables(&live).await;
    for expected in [
        "admins",
        "api_tokens",
        "audit_log",
        "auth_sessions",
        "refresh_tokens",
        "settings",
        "task_meta",
    ] {
        assert!(
            live_tables.contains(&expected.to_string()),
            "missing {expected} in live DB"
        );
    }
    let admin_columns = table_columns(&live, "admins").await;
    assert!(
        admin_columns.contains(&"auth_version".to_string()),
        "{admin_columns:?}"
    );
    let auth_version: i64 = sqlx::query_scalar("SELECT auth_version FROM admins WHERE id = 1")
        .fetch_one(&live)
        .await
        .unwrap();
    assert_eq!(
        auth_version, 1,
        "old admin row must survive with the DEFAULT backfill"
    );
    assert_eq!(setting(&live, "legacy").await.as_deref(), Some("yes"));
    let live_hash: String = sqlx::query_scalar("SELECT password_hash FROM admins WHERE id = 1")
        .fetch_one(&live)
        .await
        .unwrap();
    assert_eq!(live_hash, "oldhash");
    live.close().await;
    pool.close().await;

    // The pre-migration backup is still there and still readable after the migration.
    assert!(files[0].exists(), "backup file must survive the migration");
    let snapshot = open_read_only(&files[0]).await;
    assert_eq!(user_tables(&snapshot).await, vec!["admins", "settings"]);
    snapshot.close().await;

    // A subsequent startup (schema already current) adds a second, now current snapshot;
    // the older pre-migration one is kept until the retention limit is exceeded.
    let again = connect_and_migrate(&db_path).await.unwrap();
    let files = backup_files(dir.path(), "modl.db");
    assert_eq!(files.len(), 2, "{files:?}");
    assert_eq!(files[0], backup_files(dir.path(), "modl.db")[0]);
    let newest = open_read_only(&files[1]).await;
    assert!(user_tables(&newest)
        .await
        .contains(&"api_tokens".to_string()));
    newest.close().await;
    again.close().await;
}
