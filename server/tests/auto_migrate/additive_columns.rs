//! Additive column and index changes: in-place ALTERs, default backfill and missing-default errors.

use super::common::{assert_report_empty, column, count, table_info, test_pool};
use modl_macro::Model as ModelDerive;
use modl_server::schema::{auto_migrate, Model as _, SchemaError};
use sqlx::Row;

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
