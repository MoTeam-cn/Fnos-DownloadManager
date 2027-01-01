//! Table rebuild step: create a temp table, copy all existing columns, drop the old table,
//! rename the temp table into place and replay indexes/triggers.

use std::collections::HashSet;

use sqlx::{Connection, SqliteConnection};

use super::super::{ModelDef, SchemaError};
use super::ddl::{create_table_sql, quote_ident};
use super::introspect::{ActualColumn, ActualFk, ActualTable};

/// SQLite has no ALTER COLUMN, so a drifted table is rebuilt GORM-style:
/// create `__modl_tmp_<table>` with the model definition, copy every existing column
/// (unknown columns included), drop the old table, rename the temp table into place and
/// replay its indexes/triggers. The caller has already switched `PRAGMA foreign_keys` off
/// on this connection; the whole sequence runs inside one transaction.
pub(super) async fn rebuild_table(
    conn: &mut SqliteConnection,
    model: &ModelDef,
    actual: &ActualTable,
) -> Result<(), SchemaError> {
    let temp_table = format!("__modl_tmp_{}", model.table);
    let table = model.table;
    let rebuild_error = |stage: &str, error: sqlx::Error| SchemaError::Rebuild {
        table: table.to_string(),
        message: format!("{stage}: {error}"),
    };

    let aux_sql: Vec<String> = sqlx::query_scalar(
        "SELECT sql FROM sqlite_master WHERE tbl_name = ? AND type IN ('index', 'trigger') AND sql IS NOT NULL ORDER BY CASE type WHEN 'index' THEN 0 ELSE 1 END, name",
    )
    .bind(table)
    .fetch_all(&mut *conn)
    .await?;

    let unknown_columns: Vec<ActualColumn> = actual
        .columns
        .iter()
        .filter(|column| model.column(&column.name).is_none())
        .cloned()
        .collect();
    let declared_reference_columns: HashSet<&str> = model
        .columns
        .iter()
        .filter(|column| column.references.is_some())
        .map(|column| column.name)
        .collect();
    let preserved_foreign_keys: Vec<&ActualFk> = actual
        .foreign_keys
        .iter()
        .filter(|fk| !declared_reference_columns.contains(fk.from.as_str()))
        .collect();

    let create_sql = create_table_sql(
        model,
        &temp_table,
        &unknown_columns,
        &preserved_foreign_keys,
    );
    let copy_columns = actual
        .columns
        .iter()
        .map(|column| quote_ident(&column.name))
        .collect::<Vec<_>>();
    let copy_list = copy_columns.join(", ");
    let insert_sql = if copy_columns.is_empty() {
        None
    } else {
        Some(format!(
            "INSERT INTO {} ({}) SELECT {} FROM {}",
            quote_ident(&temp_table),
            copy_list,
            copy_list,
            quote_ident(table)
        ))
    };

    let mut tx = conn
        .begin()
        .await
        .map_err(|error| rebuild_error("BEGIN", error))?;
    let outcome: Result<(), SchemaError> = async {
        sqlx::query(&format!(
            "DROP TABLE IF EXISTS {}",
            quote_ident(&temp_table)
        ))
        .execute(&mut *tx)
        .await
        .map_err(|error| rebuild_error("drop stale temp table", error))?;
        sqlx::query(&create_sql)
            .execute(&mut *tx)
            .await
            .map_err(|error| rebuild_error("CREATE TABLE (rebuild)", error))?;
        if let Some(insert_sql) = &insert_sql {
            sqlx::query(insert_sql)
                .execute(&mut *tx)
                .await
                .map_err(|error| rebuild_error("copy rows into rebuilt table", error))?;
        }
        sqlx::query(&format!("DROP TABLE {}", quote_ident(table)))
            .execute(&mut *tx)
            .await
            .map_err(|error| rebuild_error("drop old table", error))?;
        sqlx::query("PRAGMA legacy_alter_table = ON")
            .execute(&mut *tx)
            .await
            .map_err(|error| rebuild_error("enable legacy_alter_table", error))?;
        let rename = sqlx::query(&format!(
            "ALTER TABLE {} RENAME TO {}",
            quote_ident(&temp_table),
            quote_ident(table)
        ))
        .execute(&mut *tx)
        .await;
        let _ = sqlx::query("PRAGMA legacy_alter_table = OFF")
            .execute(&mut *tx)
            .await;
        rename.map_err(|error| rebuild_error("rename rebuilt table", error))?;
        for sql in &aux_sql {
            if let Err(error) = sqlx::query(sql).execute(&mut *tx).await {
                let text = error.to_string();
                if text.contains("no such column") || text.contains("no such table") {
                    tracing::warn!(
                        target: "modl_server::schema",
                        table, sql = %sql, error = %text,
                        "schema: skipped index/trigger that no longer applies after rebuild"
                    );
                    continue;
                }
                return Err(SchemaError::Rebuild {
                    table: table.to_string(),
                    message: format!("re-create index/trigger failed: {text} ({sql})"),
                });
            }
        }
        Ok(())
    }
    .await;

    match outcome {
        Ok(()) => {
            tx.commit()
                .await
                .map_err(|error| rebuild_error("COMMIT", error))?;
            Ok(())
        }
        Err(error) => {
            let _ = tx.rollback().await;
            Err(error)
        }
    }
}
