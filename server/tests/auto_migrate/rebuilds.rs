//! Table rebuilds for nullability and type drift, preserving rows and unknown schema.

use super::common::{assert_report_empty, column, count, table_exists, test_pool};
use modl_macro::Model as ModelDerive;
use modl_server::schema::{auto_migrate, Model as _};
use sqlx::Row;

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
