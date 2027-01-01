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
