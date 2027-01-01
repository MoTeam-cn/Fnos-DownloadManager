//! Shared helpers and the legacy-schema fixture for the auto-migrate tests.

use modl_server::schema::MigrationReport;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use tempfile::TempDir;

// ---------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------

pub(crate) async fn test_pool() -> (TempDir, SqlitePool) {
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

pub(crate) async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|error| panic!("query `{sql}` failed: {error}"))
}

#[derive(Debug)]
pub(crate) struct ColumnInfo {
    pub(crate) name: String,
    pub(crate) decl_type: String,
    pub(crate) not_null: bool,
    pub(crate) default: Option<String>,
    pub(crate) pk: i64,
}

pub(crate) async fn table_info(pool: &SqlitePool, table: &str) -> Vec<ColumnInfo> {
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

pub(crate) async fn column(pool: &SqlitePool, table: &str, name: &str) -> ColumnInfo {
    table_info(pool, table)
        .await
        .into_iter()
        .find(|column| column.name == name)
        .unwrap_or_else(|| panic!("column {table}.{name} not found"))
}

pub(crate) async fn table_exists(pool: &SqlitePool, table: &str) -> bool {
    count(
        pool,
        &format!("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = '{table}'"),
    )
    .await
        == 1
}

/// Names of unique indexes that cover exactly one column.
pub(crate) async fn unique_single_columns(pool: &SqlitePool, table: &str) -> Vec<String> {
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

pub(crate) fn assert_report_empty(report: &MigrationReport, context: &str) {
    assert!(
        report.is_empty(),
        "{context}: expected a no-op, got {report:?}"
    );
}

// ---------------------------------------------------------------------------------------
// Fixture: the schema the old hand-written 0001_init.sql + 0002_s1_tokens_audit_tasks.sql
// created (including sqlx's bookkeeping table, as on any real pre-auto-migrate install).
// ---------------------------------------------------------------------------------------

pub(crate) const LEGACY_SCHEMA: &str = r#"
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
