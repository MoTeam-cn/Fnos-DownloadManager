//! Unique indexes, inline UNIQUE columns and foreign-key safety during rebuilds.

use super::common::{assert_report_empty, column, count, test_pool};
use modl_macro::Model as ModelDerive;
use modl_server::schema::{auto_migrate, Model as _};
use sqlx::Row;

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
