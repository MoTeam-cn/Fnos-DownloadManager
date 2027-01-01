//! Empty-database creation and adoption of the legacy SQL-migrated schema.

use super::common::{
    assert_report_empty, column, count, table_exists, table_info, test_pool, unique_single_columns,
    LEGACY_SCHEMA,
};
use modl_server::models;
use modl_server::schema::auto_migrate;
use sqlx::Row;

// ---------------------------------------------------------------------------------------
// 1. Empty database: all tables + indexes from the models, then a no-op second run
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn empty_database_creates_all_tables_then_second_run_is_a_noop() {
    let (_dir, pool) = test_pool().await;
    let expected_tables = [
        "settings",
        "admins",
        "auth_sessions",
        "refresh_tokens",
        "api_tokens",
        "audit_log",
        "task_meta",
    ];
    assert_eq!(
        models::table_names(),
        expected_tables,
        "the declarative models must cover every legacy table"
    );

    let report = auto_migrate(&pool, models::all())
        .await
        .expect("first auto_migrate");
    assert_eq!(report.tables_created, expected_tables);
    assert!(report.columns_added.is_empty(), "{report:?}");
    assert!(report.tables_rebuilt.is_empty(), "{report:?}");
    assert_eq!(
        report.indexes_created,
        vec![
            "idx_auth_sessions_expires_at",
            "idx_refresh_tokens_sid",
            "idx_audit_log_kind",
        ]
    );
    assert_eq!(report.change_count(), 10);

    for table in expected_tables {
        assert!(table_exists(&pool, table).await, "missing table {table}");
    }
    // The declared columns are exactly the columns created, in declaration order.
    for model in models::all() {
        let actual: Vec<String> = table_info(&pool, model.table)
            .await
            .into_iter()
            .map(|column| column.name)
            .collect();
        let declared: Vec<String> = model
            .columns
            .iter()
            .map(|column| column.name.to_string())
            .collect();
        assert_eq!(actual, declared, "columns of {}", model.table);
    }

    // Schema details that the old SQL migrations encoded.
    let admin_id = column(&pool, "admins", "id").await;
    assert_eq!(admin_id.decl_type, "INTEGER");
    assert_eq!(admin_id.pk, 1);
    let auth_version = column(&pool, "admins", "auth_version").await;
    assert_eq!(auth_version.default.as_deref(), Some("1"));
    assert!(auth_version.not_null);
    assert!(column(&pool, "auth_sessions", "revoked_at")
        .await
        .default
        .is_none());
    assert!(!column(&pool, "auth_sessions", "revoked_at").await.not_null);
    let audit_id = column(&pool, "audit_log", "id").await;
    assert_eq!(audit_id.pk, 1);
    let audit_sql: String = sqlx::query_scalar(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'audit_log'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        audit_sql.to_uppercase().contains("AUTOINCREMENT"),
        "{audit_sql}"
    );

    let fk_rows = sqlx::query(
        "SELECT \"table\" AS ref_table, \"from\" AS from_col, \"to\" AS to_col, on_delete FROM pragma_foreign_key_list('refresh_tokens')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(fk_rows.len(), 1);
    let fk = &fk_rows[0];
    assert_eq!(fk.get::<String, _>("ref_table"), "auth_sessions");
    assert_eq!(fk.get::<String, _>("from_col"), "sid");
    assert_eq!(fk.get::<String, _>("to_col"), "sid");
    assert_eq!(fk.get::<String, _>("on_delete"), "CASCADE");

    let refresh_unique = unique_single_columns(&pool, "refresh_tokens").await;
    assert!(
        refresh_unique.contains(&"token_hash".to_string()),
        "{refresh_unique:?}"
    );
    let api_unique = unique_single_columns(&pool, "api_tokens").await;
    assert!(
        api_unique.contains(&"token_hash".to_string()),
        "{api_unique:?}"
    );

    let index_names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'index' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        index_names,
        vec![
            "idx_audit_log_kind",
            "idx_auth_sessions_expires_at",
            "idx_refresh_tokens_sid",
        ]
    );

    // A second run against the same DB must change nothing (AutoMigrate idempotency).
    let second = auto_migrate(&pool, models::all())
        .await
        .expect("second auto_migrate");
    assert_report_empty(&second, "second run on a fresh DB");
    assert_eq!(second.change_count(), 0);
}

// ---------------------------------------------------------------------------------------
// 2. Existing database created by the old SQL migrations is adopted without a rewrite
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn legacy_sql_schema_is_adopted_without_rebuild_or_data_loss() {
    let (_dir, pool) = test_pool().await;
    sqlx::raw_sql(LEGACY_SCHEMA)
        .execute(&pool)
        .await
        .expect("seed legacy schema");
    sqlx::query(
        "INSERT INTO admins (id, password_hash, auth_version, created_at) VALUES (1, 'hash', 3, 't0')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO auth_sessions (sid, created_at, expires_at) VALUES ('s1', 't0', 't1')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO refresh_tokens (id, sid, token_hash, created_at, expires_at) VALUES ('r1', 's1', X'deadbeef', 't0', 't1')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO api_tokens (id, name, token_prefix, token_hash, scopes, allowed_dirs, created_at) VALUES ('tk1', 'n', 'mdl_', X'00', 'read', '[]', 't0')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO audit_log (at, kind, outcome) VALUES ('t0', 'token.create', 'ok')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO task_meta (gid, added_at) VALUES ('g1', 't0')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO settings (key, value) VALUES ('theme', 'dark')")
        .execute(&pool)
        .await
        .unwrap();

    let report = auto_migrate(&pool, models::all())
        .await
        .expect("adopt legacy schema");
    assert_report_empty(&report, "legacy SQL schema already matches the models");

    // Every row survived.
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM admins WHERE auth_version = 3").await,
        1
    );
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM auth_sessions").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM refresh_tokens").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM api_tokens").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM audit_log").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM task_meta").await, 1);
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM settings WHERE key = 'theme'").await,
        1
    );
    // Unknown table from the SQLx era is left alone (AutoMigrate never drops tables).
    assert!(table_exists(&pool, "_sqlx_migrations").await);
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM _sqlx_migrations").await,
        2
    );

    // foreign_keys was switched off for the migration and restored afterwards.
    let fk_enabled: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        fk_enabled, 1,
        "PRAGMA foreign_keys must be restored after auto_migrate"
    );
    sqlx::query("DELETE FROM auth_sessions WHERE sid = 's1'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM refresh_tokens").await,
        0,
        "ON DELETE CASCADE must still work after auto_migrate"
    );

    let again = auto_migrate(&pool, models::all()).await.unwrap();
    assert_report_empty(&again, "legacy DB second run");
}
