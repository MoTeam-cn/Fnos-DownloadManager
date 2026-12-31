#![allow(dead_code)] // model structs are pure schema declarations; fields are read by SQL, not Rust

//! Tests for the declarative, GORM `AutoMigrate`-style schema system.
//!
//! `server/src/models.rs` is the source of truth for the schema (there are no SQL migration
//! files anymore). These tests exercise `schema::auto_migrate` directly against real SQLite
//! databases: empty-DB creation, idempotency, legacy-schema adoption, additive columns and
//! indexes, SQLite table rebuilds for type/nullability/unique/FK drift, FK safety, and the
//! rule that unknown tables/columns are never dropped.

use modl_macro::Model as ModelDerive;
use modl_server::models;
use modl_server::schema::{auto_migrate, MigrationReport, Model as _, SchemaError};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use tempfile::TempDir;

// ---------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------

async fn test_pool() -> (TempDir, SqlitePool) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("auto-migrate-test.db");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .expect("connect sqlite");
    (dir, pool)
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|error| panic!("query `{sql}` failed: {error}"))
}

#[derive(Debug)]
struct ColumnInfo {
    name: String,
    decl_type: String,
    not_null: bool,
    default: Option<String>,
    pk: i64,
}

async fn table_info(pool: &SqlitePool, table: &str) -> Vec<ColumnInfo> {
    let rows = sqlx::query(
        "SELECT name, \"type\" AS decl_type, \"notnull\" AS not_null, dflt_value AS default_value, pk FROM pragma_table_info(?) ORDER BY cid",
    )
    .bind(table)
    .fetch_all(pool)
    .await
    .unwrap();
    rows.iter()
        .map(|row| ColumnInfo {
            name: row.get::<String, _>("name"),
            decl_type: row.try_get::<String, _>("decl_type").unwrap_or_default(),
            not_null: row.get::<i64, _>("not_null") != 0,
            default: row
                .try_get::<Option<String>, _>("default_value")
                .unwrap_or(None),
            pk: row.get::<i64, _>("pk"),
        })
        .collect()
}

async fn column(pool: &SqlitePool, table: &str, name: &str) -> ColumnInfo {
    table_info(pool, table)
        .await
        .into_iter()
        .find(|column| column.name == name)
        .unwrap_or_else(|| panic!("column {table}.{name} not found"))
}

async fn table_exists(pool: &SqlitePool, table: &str) -> bool {
    count(
        pool,
        &format!("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = '{table}'"),
    )
    .await
        == 1
}

/// Names of unique indexes that cover exactly one column.
async fn unique_single_columns(pool: &SqlitePool, table: &str) -> Vec<String> {
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM pragma_index_list(?) WHERE \"unique\" = 1 ORDER BY seq",
    )
    .bind(table)
    .fetch_all(pool)
    .await
    .unwrap();
    let mut columns = Vec::new();
    for name in names {
        let info: Vec<Option<String>> =
            sqlx::query_scalar("SELECT name FROM pragma_index_info(?) ORDER BY seqno")
                .bind(&name)
                .fetch_all(pool)
                .await
                .unwrap();
        if info.len() == 1 {
            if let Some(column) = info.into_iter().next().flatten() {
                columns.push(column);
            }
        }
    }
    columns
}

fn assert_report_empty(report: &MigrationReport, context: &str) {
    assert!(
        report.is_empty(),
        "{context}: expected a no-op, got {report:?}"
    );
}

// ---------------------------------------------------------------------------------------
// Fixture: the schema the old hand-written 0001_init.sql + 0002_s1_tokens_audit_tasks.sql
// created (including sqlx's bookkeeping table, as on any real pre-auto-migrate install).
// ---------------------------------------------------------------------------------------

const LEGACY_SCHEMA: &str = r#"
CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE admins (
    id INTEGER PRIMARY KEY,
    password_hash TEXT NOT NULL,
    auth_version INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL
);
CREATE TABLE auth_sessions (
    sid TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    revoked_at TEXT,
    last_used_at TEXT,
    ip TEXT
);
CREATE INDEX idx_auth_sessions_expires_at ON auth_sessions (expires_at);
CREATE TABLE refresh_tokens (
    id TEXT PRIMARY KEY,
    sid TEXT NOT NULL REFERENCES auth_sessions (sid) ON DELETE CASCADE,
    token_hash BLOB NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    used_at TEXT,
    replaced_by TEXT
);
CREATE INDEX idx_refresh_tokens_sid ON refresh_tokens (sid);
INSERT OR IGNORE INTO settings (key, value) VALUES ('schema', '{\"version\":1}');
CREATE TABLE api_tokens (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    token_prefix TEXT NOT NULL,
    token_hash BLOB NOT NULL UNIQUE,
    scopes TEXT NOT NULL,
    allowed_dirs TEXT NOT NULL,
    expires_at TEXT,
    last_used_at TEXT,
    last_used_ip TEXT,
    created_at TEXT NOT NULL,
    revoked_at TEXT
);
CREATE TABLE audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    kind TEXT NOT NULL,
    token_id TEXT,
    token_name TEXT,
    ip TEXT,
    method TEXT,
    outcome TEXT NOT NULL,
    note TEXT
);
CREATE INDEX idx_audit_log_kind ON audit_log (kind, id);
CREATE TABLE task_meta (
    gid TEXT PRIMARY KEY,
    added_at TEXT NOT NULL,
    source TEXT,
    options_json TEXT,
    confirm_state TEXT,
    metadata_gid TEXT
);
CREATE TABLE _sqlx_migrations (
    version BIGINT PRIMARY KEY,
    description TEXT NOT NULL,
    installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    success BOOLEAN NOT NULL,
    checksum BLOB NOT NULL,
    execution_time BIGINT NOT NULL
);
INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
    VALUES (1, 'init', 1, X'00', 10), (2, 's1 tokens audit tasks', 1, X'01', 10);
"#;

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

// ---------------------------------------------------------------------------------------
// 3. Missing columns + index are added in place, old rows kept
// ---------------------------------------------------------------------------------------

#[derive(ModelDerive)]
#[model(table = "widgets", index(name = "idx_widgets_name", columns = "name"))]
struct Widget {
    #[model(primary_key)]
    id: String,
    name: Option<String>,
    #[model(default = "0")]
    quantity: i64,
}

#[tokio::test]
async fn missing_columns_and_index_are_added_preserving_rows() {
    let (_dir, pool) = test_pool().await;
    sqlx::query("CREATE TABLE widgets (id TEXT PRIMARY KEY)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO widgets (id) VALUES ('w1'), ('w2')")
        .execute(&pool)
        .await
        .unwrap();

    let report = auto_migrate(&pool, vec![Widget::model_def()])
        .await
        .expect("add missing columns");
    assert!(report.tables_created.is_empty(), "{report:?}");
    assert!(report.tables_rebuilt.is_empty(), "{report:?}");
    assert_eq!(report.columns_added.len(), 2, "{report:?}");
    assert!(report
        .columns_added
        .contains(&modl_server::schema::ColumnAdded {
            table: "widgets".into(),
            column: "name".into(),
        }));
    assert!(report
        .columns_added
        .contains(&modl_server::schema::ColumnAdded {
            table: "widgets".into(),
            column: "quantity".into(),
        }));
    assert_eq!(report.indexes_created, vec!["idx_widgets_name"]);

    let rows = sqlx::query("SELECT id, name, quantity FROM widgets ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        rows.len(),
        2,
        "old rows must survive ALTER TABLE ADD COLUMN"
    );
    for row in &rows {
        let name: Option<String> = row.get("name");
        let quantity: i64 = row.get("quantity");
        assert_eq!(name, None);
        assert_eq!(
            quantity, 0,
            "NOT NULL DEFAULT 0 must backfill existing rows"
        );
    }
    assert_eq!(rows[0].get::<String, _>("id"), "w1");
    assert_eq!(rows[1].get::<String, _>("id"), "w2");

    let info = table_info(&pool, "widgets").await;
    let names: Vec<&str> = info.iter().map(|column| column.name.as_str()).collect();
    assert_eq!(names, vec!["id", "name", "quantity"]);
    assert!(!column(&pool, "widgets", "name").await.not_null);
    let quantity = column(&pool, "widgets", "quantity").await;
    assert!(quantity.not_null);
    assert_eq!(quantity.default.as_deref(), Some("0"));
    assert_eq!(
        count(
            &pool,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_widgets_name'"
        )
        .await,
        1
    );

    let second = auto_migrate(&pool, vec![Widget::model_def()])
        .await
        .unwrap();
    assert_report_empty(&second, "widgets second run");
}

// ---------------------------------------------------------------------------------------
// 4. New NOT NULL DEFAULT columns backfill existing rows without a rebuild
// ---------------------------------------------------------------------------------------

#[derive(ModelDerive)]
#[model(table = "notes")]
struct NoteV1 {
    #[model(primary_key)]
    id: String,
    body: String,
}

#[derive(ModelDerive)]
#[model(table = "notes")]
struct NoteV2 {
    #[model(primary_key)]
    id: String,
    body: String,
    #[model(default = "'draft'")]
    status: String,
    #[model(default = "1")]
    revision: i64,
}

#[tokio::test]
async fn new_not_null_default_columns_backfill_old_rows() {
    let (_dir, pool) = test_pool().await;
    let first = auto_migrate(&pool, vec![NoteV1::model_def()])
        .await
        .unwrap();
    assert_eq!(first.tables_created, vec!["notes"]);
    sqlx::query("INSERT INTO notes (id, body) VALUES ('n1', 'hello'), ('n2', 'world')")
        .execute(&pool)
        .await
        .unwrap();

    let report = auto_migrate(&pool, vec![NoteV2::model_def()])
        .await
        .expect("add NOT NULL DEFAULT columns");
    assert!(report.tables_rebuilt.is_empty(), "{report:?}");
    assert_eq!(report.columns_added.len(), 2, "{report:?}");
    let added: Vec<&str> = report
        .columns_added
        .iter()
        .map(|added| added.column.as_str())
        .collect();
    assert_eq!(added, vec!["status", "revision"]);

    let rows = sqlx::query("SELECT id, status, revision FROM notes ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get::<String, _>("status"), "draft");
    assert_eq!(rows[0].get::<i64, _>("revision"), 1);
    assert_eq!(rows[1].get::<String, _>("status"), "draft");
    assert_eq!(rows[1].get::<i64, _>("revision"), 1);
    let status = column(&pool, "notes", "status").await;
    assert!(status.not_null);
    assert_eq!(status.default.as_deref(), Some("'draft'"));

    let second = auto_migrate(&pool, vec![NoteV2::model_def()])
        .await
        .unwrap();
    assert_report_empty(&second, "notes second run");
}

// ---------------------------------------------------------------------------------------
// 5. Nullability drift rebuilds the table; data, unknown columns and unknown tables survive
// ---------------------------------------------------------------------------------------

#[derive(ModelDerive)]
#[model(table = "records")]
struct RecordV1 {
    #[model(primary_key)]
    id: String,
    value: String,
    note: Option<String>,
}

#[derive(ModelDerive)]
#[model(table = "records")]
struct RecordV2 {
    #[model(primary_key)]
    id: String,
    value: Option<String>,
    note: Option<String>,
}

#[tokio::test]
async fn nullability_drift_rebuilds_and_preserves_data_and_unknown_columns() {
    let (_dir, pool) = test_pool().await;
    auto_migrate(&pool, vec![RecordV1::model_def()])
        .await
        .unwrap();
    sqlx::query("INSERT INTO records (id, value, note) VALUES ('a', 'x', 'n')")
        .execute(&pool)
        .await
        .unwrap();
    // An unknown extra column and an unknown table must survive a later rebuild.
    sqlx::query("ALTER TABLE records ADD COLUMN extra TEXT DEFAULT 'keep'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO records (id, value, note, extra) VALUES ('b', 'y', NULL, 'custom')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE TABLE legacy_notes (id INTEGER PRIMARY KEY, body TEXT)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO legacy_notes (id, body) VALUES (1, 'untouched')")
        .execute(&pool)
        .await
        .unwrap();

    let report = auto_migrate(&pool, vec![RecordV2::model_def()])
        .await
        .expect("rebuild for nullability drift");
    assert_eq!(report.tables_rebuilt.len(), 1, "{report:?}");
    assert_eq!(report.tables_rebuilt[0].table, "records");
    assert!(
        report.tables_rebuilt[0]
            .reasons
            .iter()
            .any(|reason| reason.contains("nullability drift")),
        "reasons: {:?}",
        report.tables_rebuilt[0].reasons
    );
    assert!(report.tables_created.is_empty(), "{report:?}");

    // Column definition now matches the model: nullable.
    let value = column(&pool, "records", "value").await;
    assert_eq!(value.decl_type, "TEXT");
    assert!(!value.not_null, "value must now be nullable");
    // Unknown column kept with its type, default and data.
    let extra = column(&pool, "records", "extra").await;
    assert_eq!(extra.decl_type, "TEXT");
    assert_eq!(extra.default.as_deref(), Some("'keep'"));

    let rows = sqlx::query("SELECT id, value, note, extra FROM records ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2, "both rows must survive the rebuild");
    let first = &rows[0];
    assert_eq!(first.get::<String, _>("id"), "a");
    assert_eq!(
        first.get::<Option<String>, _>("value").as_deref(),
        Some("x")
    );
    assert_eq!(first.get::<Option<String>, _>("note").as_deref(), Some("n"));
    assert_eq!(
        first.get::<Option<String>, _>("extra").as_deref(),
        Some("keep")
    );
    let second = &rows[1];
    assert_eq!(second.get::<String, _>("id"), "b");
    assert_eq!(
        second.get::<Option<String>, _>("value").as_deref(),
        Some("y")
    );
    assert_eq!(second.get::<Option<String>, _>("note"), None);
    assert_eq!(
        second.get::<Option<String>, _>("extra").as_deref(),
        Some("custom")
    );

    assert!(
        table_exists(&pool, "legacy_notes").await,
        "unknown table must be kept"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT COUNT(*) FROM legacy_notes WHERE body = 'untouched'"
        )
        .await,
        1
    );

    let second_run = auto_migrate(&pool, vec![RecordV2::model_def()])
        .await
        .unwrap();
    assert_report_empty(&second_run, "records second run after rebuild");
}

// ---------------------------------------------------------------------------------------
// 6. Type drift rebuilds the table and keeps (converts) the data
// ---------------------------------------------------------------------------------------

#[derive(ModelDerive)]
#[model(table = "metrics")]
struct MetricV1 {
    #[model(primary_key)]
    id: String,
    amount: String,
}

#[derive(ModelDerive)]
#[model(table = "metrics")]
struct MetricV2 {
    #[model(primary_key)]
    id: String,
    amount: i64,
}

#[tokio::test]
async fn type_drift_rebuilds_and_preserves_data() {
    let (_dir, pool) = test_pool().await;
    auto_migrate(&pool, vec![MetricV1::model_def()])
        .await
        .unwrap();
    sqlx::query("INSERT INTO metrics (id, amount) VALUES ('m1', '42'), ('m2', '7')")
        .execute(&pool)
        .await
        .unwrap();

    let report = auto_migrate(&pool, vec![MetricV2::model_def()])
        .await
        .expect("rebuild for type drift");
    assert_eq!(report.tables_rebuilt.len(), 1, "{report:?}");
    assert!(
        report.tables_rebuilt[0]
            .reasons
            .iter()
            .any(|reason| reason.contains("type drift")),
        "reasons: {:?}",
        report.tables_rebuilt[0].reasons
    );
    let amount = column(&pool, "metrics", "amount").await;
    assert_eq!(amount.decl_type, "INTEGER");
    assert!(amount.not_null);
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM metrics WHERE amount = 42").await,
        1
    );
    let sum: i64 = sqlx::query_scalar("SELECT SUM(amount) FROM metrics")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sum, 49, "rows must be copied and read back as integers");

    let second = auto_migrate(&pool, vec![MetricV2::model_def()])
        .await
        .unwrap();
    assert_report_empty(&second, "metrics second run");
}

// ---------------------------------------------------------------------------------------
// 7. Unique indexes / UNIQUE columns are created and enforced
// ---------------------------------------------------------------------------------------

#[derive(ModelDerive)]
#[model(
    table = "accounts",
    index(name = "idx_accounts_email", columns = "email", unique)
)]
struct Account {
    #[model(primary_key)]
    id: String,
    email: String,
}

#[derive(ModelDerive)]
#[model(table = "secret_digests")]
struct SecretDigest {
    #[model(primary_key)]
    id: String,
    #[model(unique)]
    digest: Vec<u8>,
}

#[tokio::test]
async fn unique_indexes_and_unique_columns_are_created_and_enforced() {
    let (_dir, pool) = test_pool().await;
    // (a) Missing named unique index on an existing table: created in place.
    sqlx::query("CREATE TABLE accounts (id TEXT PRIMARY KEY, email TEXT NOT NULL)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, email) VALUES ('a', 'x@example.com'), ('b', 'y@example.com')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let report = auto_migrate(&pool, vec![Account::model_def()])
        .await
        .expect("create unique index");
    assert!(report.tables_rebuilt.is_empty(), "{report:?}");
    assert_eq!(report.indexes_created, vec!["idx_accounts_email"]);
    let duplicate = sqlx::query("INSERT INTO accounts (id, email) VALUES ('c', 'x@example.com')")
        .execute(&pool)
        .await;
    let error = duplicate.expect_err("duplicate email must violate the unique index");
    assert!(
        error.to_string().to_uppercase().contains("UNIQUE"),
        "unexpected error: {error}"
    );
    sqlx::query("INSERT INTO accounts (id, email) VALUES ('c', 'z@example.com')")
        .execute(&pool)
        .await
        .unwrap();
    assert_report_empty(
        &auto_migrate(&pool, vec![Account::model_def()])
            .await
            .unwrap(),
        "accounts second run",
    );

    // (b) Inline UNIQUE declared on a column that exists without it: rebuild adds it.
    sqlx::query("CREATE TABLE secret_digests (id TEXT PRIMARY KEY, digest BLOB NOT NULL)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO secret_digests (id, digest) VALUES ('s1', X'01'), ('s2', X'02')")
        .execute(&pool)
        .await
        .unwrap();
    let rebuild = auto_migrate(&pool, vec![SecretDigest::model_def()])
        .await
        .expect("add inline UNIQUE via rebuild");
    assert_eq!(rebuild.tables_rebuilt.len(), 1, "{rebuild:?}");
    assert_eq!(rebuild.tables_rebuilt[0].table, "secret_digests");
    assert!(
        rebuild.tables_rebuilt[0]
            .reasons
            .iter()
            .any(|reason| reason.contains("UNIQUE")),
        "reasons: {:?}",
        rebuild.tables_rebuilt[0].reasons
    );
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM secret_digests").await, 2);
    let dup = sqlx::query("INSERT INTO secret_digests (id, digest) VALUES ('s3', X'01')")
        .execute(&pool)
        .await;
    assert!(dup
        .expect_err("duplicate digest must be rejected")
        .to_string()
        .to_uppercase()
        .contains("UNIQUE"));
    assert_report_empty(
        &auto_migrate(&pool, vec![SecretDigest::model_def()])
            .await
            .unwrap(),
        "secret_digests second run",
    );
}

// ---------------------------------------------------------------------------------------
// 8. Rebuilding a parent table does not cascade-delete children; FK is restored intact
// ---------------------------------------------------------------------------------------

#[derive(ModelDerive)]
#[model(table = "parents")]
struct ParentV1 {
    #[model(primary_key)]
    id: String,
    title: String,
}

#[derive(ModelDerive)]
#[model(table = "parents")]
struct ParentV2 {
    #[model(primary_key)]
    id: String,
    title: Option<String>,
}

#[derive(ModelDerive)]
#[model(table = "children")]
struct Child {
    #[model(primary_key)]
    id: String,
    #[model(references = "parents(id)", on_delete = "CASCADE")]
    parent_id: String,
}

#[derive(ModelDerive)]
#[model(table = "child_items")]
struct ChildV1 {
    #[model(primary_key)]
    id: String,
    parent_id: String,
}

#[derive(ModelDerive)]
#[model(table = "child_items")]
struct ChildV2 {
    #[model(primary_key)]
    id: String,
    #[model(references = "parents(id)", on_delete = "CASCADE")]
    parent_id: String,
}

#[tokio::test]
async fn parent_rebuild_keeps_children_and_foreign_keys() {
    let (_dir, pool) = test_pool().await;
    auto_migrate(&pool, vec![ParentV1::model_def(), Child::model_def()])
        .await
        .unwrap();
    sqlx::query("INSERT INTO parents (id, title) VALUES ('p1', 't')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO children (id, parent_id) VALUES ('c1', 'p1'), ('c2', 'p1')")
        .execute(&pool)
        .await
        .unwrap();

    let report = auto_migrate(&pool, vec![ParentV2::model_def(), Child::model_def()])
        .await
        .expect("rebuild parent table");
    assert_eq!(report.tables_rebuilt.len(), 1, "{report:?}");
    assert_eq!(report.tables_rebuilt[0].table, "parents");
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM children").await,
        2,
        "rebuilding the parent with foreign_keys briefly off must not cascade-delete children"
    );
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM parents").await, 1);
    assert!(!column(&pool, "parents", "title").await.not_null);

    let fk_enabled: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(fk_enabled, 1, "foreign_keys must be on after auto_migrate");
    let violations = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(violations.is_empty(), "foreign_key_check must be clean");

    // The child's FK still points at the rebuilt parent and ON DELETE CASCADE works.
    let fk_rows = sqlx::query(
        "SELECT \"table\" AS ref_table, on_delete FROM pragma_foreign_key_list('children')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(fk_rows.len(), 1);
    assert_eq!(fk_rows[0].get::<String, _>("ref_table"), "parents");
    assert_eq!(fk_rows[0].get::<String, _>("on_delete"), "CASCADE");
    sqlx::query("DELETE FROM parents WHERE id = 'p1'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM children").await,
        0,
        "ON DELETE CASCADE must still fire after the parent rebuild"
    );

    assert_report_empty(
        &auto_migrate(&pool, vec![ParentV2::model_def(), Child::model_def()])
            .await
            .unwrap(),
        "parents/children second run",
    );
}

#[tokio::test]
async fn foreign_key_drift_rebuilds_the_child_table() {
    let (_dir, pool) = test_pool().await;
    sqlx::query("CREATE TABLE parents (id TEXT PRIMARY KEY)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO parents (id) VALUES ('p1')")
        .execute(&pool)
        .await
        .unwrap();
    auto_migrate(&pool, vec![ChildV1::model_def()])
        .await
        .unwrap();
    sqlx::query("INSERT INTO child_items (id, parent_id) VALUES ('c1', 'p1')")
        .execute(&pool)
        .await
        .unwrap();

    let report = auto_migrate(&pool, vec![ChildV2::model_def()])
        .await
        .expect("rebuild child to add FK");
    assert_eq!(report.tables_rebuilt.len(), 1, "{report:?}");
    assert_eq!(report.tables_rebuilt[0].table, "child_items");
    assert!(
        report.tables_rebuilt[0]
            .reasons
            .iter()
            .any(|reason| reason.contains("foreign key drift")),
        "reasons: {:?}",
        report.tables_rebuilt[0].reasons
    );
    let fk_rows = sqlx::query(
        "SELECT \"table\" AS ref_table, \"from\" AS from_col, on_delete FROM pragma_foreign_key_list('child_items')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(fk_rows.len(), 1);
    assert_eq!(fk_rows[0].get::<String, _>("ref_table"), "parents");
    assert_eq!(fk_rows[0].get::<String, _>("from_col"), "parent_id");
    assert_eq!(fk_rows[0].get::<String, _>("on_delete"), "CASCADE");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM child_items").await, 1);

    // The newly declared FK is enforced: a dangling parent is rejected.
    let dangling = sqlx::query("INSERT INTO child_items (id, parent_id) VALUES ('c2', 'missing')")
        .execute(&pool)
        .await;
    assert!(
        dangling
            .expect_err("FK must reject a missing parent")
            .to_string()
            .to_uppercase()
            .contains("FOREIGN KEY"),
        "expected a FOREIGN KEY constraint failure"
    );
    assert_report_empty(
        &auto_migrate(&pool, vec![ChildV2::model_def()])
            .await
            .unwrap(),
        "child_items second run",
    );
}

// ---------------------------------------------------------------------------------------
// 9. Adding a NOT NULL column without a DEFAULT to a non-empty table fails loudly
// ---------------------------------------------------------------------------------------

#[derive(ModelDerive)]
#[model(table = "strict_items")]
struct StrictItem {
    #[model(primary_key)]
    id: String,
    label: String,
}

#[tokio::test]
async fn missing_not_null_column_without_default_is_a_clear_error() {
    let (_dir, pool) = test_pool().await;
    sqlx::query("CREATE TABLE strict_items (id TEXT PRIMARY KEY)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO strict_items (id) VALUES ('i1')")
        .execute(&pool)
        .await
        .unwrap();

    let error = auto_migrate(&pool, vec![StrictItem::model_def()])
        .await
        .expect_err("NOT NULL without DEFAULT cannot be backfilled");
    match &error {
        SchemaError::MissingDefault { table, column } => {
            assert_eq!(table, "strict_items");
            assert_eq!(column, "label");
        }
        other => panic!("expected MissingDefault, got {other:?}"),
    }
    assert!(
        error.to_string().contains("NOT NULL without a DEFAULT"),
        "{error}"
    );
    // The failed migration did not corrupt the table or lose the row.
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM strict_items").await, 1);
    assert_eq!(table_info(&pool, "strict_items").await.len(), 1);

    // On an empty table the same declaration is applied via an empty-table rebuild.
    sqlx::query("DELETE FROM strict_items")
        .execute(&pool)
        .await
        .unwrap();
    let report = auto_migrate(&pool, vec![StrictItem::model_def()])
        .await
        .expect("empty table can add NOT NULL column via rebuild");
    assert_eq!(report.tables_rebuilt.len(), 1, "{report:?}");
    assert_eq!(report.tables_rebuilt[0].table, "strict_items");
    assert!(column(&pool, "strict_items", "label").await.not_null);
    assert_report_empty(
        &auto_migrate(&pool, vec![StrictItem::model_def()])
            .await
            .unwrap(),
        "strict_items second run",
    );
}
