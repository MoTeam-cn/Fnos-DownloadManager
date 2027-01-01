//! Migration orchestration: `auto_migrate` validates, diffs and applies every declared
//! model change on a single pooled connection.

use std::collections::HashSet;

use sqlx::sqlite::SqlitePool;
use sqlx::{Row, SqliteConnection};

use super::super::{ColumnAdded, ColumnDef, MigrationReport, ModelDef, SchemaError, TableRebuild};
use super::ddl::{column_sql, create_index_sql, create_table_sql, quote_ident};
use super::drift::{column_drift_reasons, index_matches};
use super::introspect::{fetch_indexes, fetch_table_sql, introspect};
use super::rebuild::rebuild_table;
use super::validate::validate_models;

/// Compare `models` with the live SQLite schema and apply every missing/drifted change.
///
/// Runs on a single pooled connection so `PRAGMA foreign_keys` can be switched off around
/// table rebuilds (SQLite ignores that pragma inside a transaction) and restored afterwards.
/// A second call against an up-to-date database is a no-op returning an empty report.
pub async fn auto_migrate(
    pool: &SqlitePool,
    models: Vec<ModelDef>,
) -> Result<MigrationReport, SchemaError> {
    validate_models(&models)?;
    let mut conn = pool.acquire().await?;
    let fk_enabled: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(&mut *conn)
        .await?;
    if fk_enabled != 0 {
        sqlx::query("PRAGMA foreign_keys = OFF")
            .execute(&mut *conn)
            .await?;
    }
    let mut report = MigrationReport::default();
    let result = run_migrations(&mut conn, &models, &mut report).await;
    let restore = if fk_enabled != 0 {
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&mut *conn)
            .await
            .map(|_| ())
    } else {
        Ok(())
    };
    result?;
    restore?;
    Ok(report)
}

async fn run_migrations(
    conn: &mut SqliteConnection,
    models: &[ModelDef],
    report: &mut MigrationReport,
) -> Result<(), SchemaError> {
    for model in models {
        migrate_model(conn, model, report).await?;
    }
    if !report.tables_rebuilt.is_empty() {
        let rows = sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&mut *conn)
            .await?;
        if !rows.is_empty() {
            let mut details = Vec::new();
            for row in rows.iter().take(10) {
                let table: String = row.try_get("table").unwrap_or_default();
                let rowid: Option<i64> = row.try_get("rowid").ok();
                let parent: String = row.try_get("parent").unwrap_or_default();
                details.push(format!("{table} rowid={rowid:?} -> {parent}"));
            }
            return Err(SchemaError::ForeignKeyViolation(details.join("; ")));
        }
    }
    Ok(())
}

async fn migrate_model(
    conn: &mut SqliteConnection,
    model: &ModelDef,
    report: &mut MigrationReport,
) -> Result<(), SchemaError> {
    let existing_sql = fetch_table_sql(conn, model.table).await?;
    let Some(existing_sql) = existing_sql else {
        let sql = create_table_sql(model, model.table, &[], &[]);
        sqlx::query(&sql)
            .execute(&mut *conn)
            .await
            .map_err(|error| SchemaError::Rebuild {
                table: model.table.to_string(),
                message: format!("CREATE TABLE failed: {error}"),
            })?;
        report.tables_created.push(model.table.to_string());
        tracing::info!(target: "modl_server::schema", table = model.table, "schema: created table");
        ensure_indexes(conn, model, report).await?;
        return Ok(());
    };

    let actual = introspect(conn, model.table, existing_sql).await?;
    let actual_names: HashSet<&str> = actual
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    let missing: Vec<&ColumnDef> = model
        .columns
        .iter()
        .filter(|column| !actual_names.contains(column.name))
        .collect();
    let mut reasons = column_drift_reasons(model, &actual);

    if !missing.is_empty() {
        let needs_row_count = missing.iter().any(|column| {
            !column.primary_key
                && !column.unique
                && column.references.is_none()
                && !column.nullable
                && column.default.is_none()
        });
        let row_count: i64 = if needs_row_count {
            sqlx::query_scalar(&format!(
                "SELECT COUNT(*) FROM {}",
                quote_ident(model.table)
            ))
            .fetch_one(&mut *conn)
            .await?
        } else {
            0
        };
        for column in &missing {
            let mut blockers = Vec::new();
            if column.primary_key {
                blockers.push("PRIMARY KEY");
            }
            if column.unique {
                blockers.push("UNIQUE");
            }
            if column.references.is_some() {
                blockers.push("REFERENCES");
            }
            if !blockers.is_empty() {
                reasons.push(format!(
                    "missing column `{}` cannot be added with ALTER TABLE ({}); a table rebuild is required",
                    column.name,
                    blockers.join("+")
                ));
                continue;
            }
            if !column.nullable && column.default.is_none() {
                if row_count == 0 {
                    reasons.push(format!(
                        "missing NOT NULL column `{}` without a DEFAULT must be added by an empty-table rebuild",
                        column.name
                    ));
                } else {
                    return Err(SchemaError::MissingDefault {
                        table: model.table.to_string(),
                        column: column.name.to_string(),
                    });
                }
            }
        }
    }

    if !reasons.is_empty() {
        reasons.sort();
        reasons.dedup();
        rebuild_table(conn, model, &actual).await?;
        report.tables_rebuilt.push(TableRebuild {
            table: model.table.to_string(),
            reasons: reasons.clone(),
        });
        tracing::info!(
            target: "modl_server::schema",
            table = model.table,
            reasons = ?reasons,
            "schema: rebuilt table"
        );
        ensure_indexes(conn, model, report).await?;
        return Ok(());
    }

    for column in missing {
        let sql = format!(
            "ALTER TABLE {} ADD COLUMN {}",
            quote_ident(model.table),
            column_sql(column)
        );
        sqlx::query(&sql)
            .execute(&mut *conn)
            .await
            .map_err(|error| SchemaError::Rebuild {
                table: model.table.to_string(),
                message: format!("ALTER TABLE ADD COLUMN `{}` failed: {error}", column.name),
            })?;
        report.columns_added.push(ColumnAdded {
            table: model.table.to_string(),
            column: column.name.to_string(),
        });
        tracing::info!(
            target: "modl_server::schema",
            table = model.table,
            column = column.name,
            "schema: added column"
        );
    }

    ensure_indexes(conn, model, report).await?;
    Ok(())
}

async fn ensure_indexes(
    conn: &mut SqliteConnection,
    model: &ModelDef,
    report: &mut MigrationReport,
) -> Result<(), SchemaError> {
    if model.indexes.is_empty() {
        return Ok(());
    }
    let existing = fetch_indexes(conn, model.table).await?;
    for index in &model.indexes {
        if let Some(found) = existing
            .iter()
            .find(|candidate| candidate.name == index.name)
        {
            if index_matches(found, index) {
                continue;
            }
            let drop_sql = format!("DROP INDEX IF EXISTS {}", quote_ident(index.name));
            sqlx::query(&drop_sql).execute(&mut *conn).await?;
            tracing::info!(
                target: "modl_server::schema",
                table = model.table,
                index = index.name,
                "schema: dropped index whose definition drifted from the model"
            );
        }
        let sql = create_index_sql(model.table, index);
        sqlx::query(&sql).execute(&mut *conn).await?;
        report.indexes_created.push(index.name.to_string());
        tracing::info!(
            target: "modl_server::schema",
            table = model.table,
            index = index.name,
            unique = index.unique,
            "schema: created index"
        );
    }
    Ok(())
}
