//! SQLite engine behind [`super::auto_migrate`]: introspect the live schema with PRAGMAs,
//! diff it against the declared [`ModelDef`]s and apply the result the way GORM's SQLite
//! migrator does (create table / ADD COLUMN / create index / recreate table).

use std::collections::{HashMap, HashSet};

use sqlx::sqlite::SqlitePool;
use sqlx::{Connection, Row, SqliteConnection};

use super::{
    ColumnAdded, ColumnDef, IndexDef, MigrationReport, ModelDef, SchemaError, TableRebuild,
};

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

// ---------------------------------------------------------------------------------------
// Model validation
// ---------------------------------------------------------------------------------------

fn valid_fk_action(action: &str) -> bool {
    [
        "CASCADE",
        "SET NULL",
        "RESTRICT",
        "NO ACTION",
        "SET DEFAULT",
    ]
    .iter()
    .any(|valid| valid.eq_ignore_ascii_case(action.trim()))
}

fn validate_models(models: &[ModelDef]) -> Result<(), SchemaError> {
    let mut tables: HashSet<&str> = HashSet::new();
    let mut index_names: HashSet<&str> = HashSet::new();
    for model in models {
        let table = model.table;
        if table.trim().is_empty() {
            return Err(SchemaError::invalid(table, "table name must not be empty"));
        }
        if !tables.insert(table) {
            return Err(SchemaError::invalid(table, "duplicate table definition"));
        }
        if model.columns.is_empty() {
            return Err(SchemaError::invalid(
                table,
                "a model must declare at least one column",
            ));
        }
        let mut columns: HashSet<&str> = HashSet::new();
        let mut autoincrement_columns = 0usize;
        for column in &model.columns {
            if column.name.is_empty() {
                return Err(SchemaError::invalid(table, "column name must not be empty"));
            }
            if !columns.insert(column.name) {
                return Err(SchemaError::invalid(
                    table,
                    format!("duplicate column `{}`", column.name),
                ));
            }
            let sql_type = standardize_sql_type(column.sql_type);
            if sql_type.is_empty() {
                return Err(SchemaError::invalid(
                    table,
                    format!("column `{}` has an empty sql_type", column.name),
                ));
            }
            if column.autoincrement {
                autoincrement_columns += 1;
                if !column.primary_key {
                    return Err(SchemaError::invalid(
                        table,
                        format!(
                            "column `{}` is AUTOINCREMENT but not PRIMARY KEY",
                            column.name
                        ),
                    ));
                }
                if sql_type != "INTEGER" {
                    return Err(SchemaError::invalid(
                        table,
                        format!("column `{}` is AUTOINCREMENT but not INTEGER", column.name),
                    ));
                }
            }
            if column.primary_key && column.nullable {
                return Err(SchemaError::invalid(
                    table,
                    format!("primary key column `{}` cannot be nullable", column.name),
                ));
            }
            if let Some(reference) = &column.references {
                if reference.table.is_empty() || reference.column.is_empty() {
                    return Err(SchemaError::invalid(
                        table,
                        format!(
                            "column `{}` has an incomplete REFERENCES target",
                            column.name
                        ),
                    ));
                }
                if let Some(action) = reference.on_delete {
                    if !valid_fk_action(action) {
                        return Err(SchemaError::invalid(
                            table,
                            format!(
                                "column `{}` has unsupported ON DELETE action `{action}`",
                                column.name
                            ),
                        ));
                    }
                }
            }
        }
        if autoincrement_columns > 1 {
            return Err(SchemaError::invalid(
                table,
                "more than one AUTOINCREMENT column",
            ));
        }
        for index in &model.indexes {
            if index.name.is_empty() {
                return Err(SchemaError::invalid(table, "index name must not be empty"));
            }
            if !index_names.insert(index.name) {
                return Err(SchemaError::invalid(
                    table,
                    format!("index name `{}` is used more than once", index.name),
                ));
            }
            if index.columns.is_empty() {
                return Err(SchemaError::invalid(
                    table,
                    format!("index `{}` declares no columns", index.name),
                ));
            }
            for column in &index.columns {
                if !columns.contains(column) {
                    return Err(SchemaError::invalid(
                        table,
                        format!(
                            "index `{}` references unknown column `{column}`",
                            index.name
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Introspection
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ActualTable {
    sql: String,
    columns: Vec<ActualColumn>,
    indexes: Vec<ActualIndex>,
    foreign_keys: Vec<ActualFk>,
}

#[derive(Debug, Clone)]
struct ActualColumn {
    name: String,
    decl_type: String,
    not_null: bool,
    default: Option<String>,
    pk: i64,
}

#[derive(Debug, Clone)]
struct ActualIndex {
    name: String,
    unique: bool,
    partial: bool,
    columns: Vec<String>,
    has_expression: bool,
}

#[derive(Debug, Clone)]
struct ActualFk {
    table: String,
    from: String,
    to: Option<String>,
    on_update: String,
    on_delete: String,
}

async fn fetch_table_sql(
    conn: &mut SqliteConnection,
    table: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row = sqlx::query("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?")
        .bind(table)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(row.and_then(|row| row.try_get::<Option<String>, _>("sql").ok().flatten()))
}

async fn fetch_columns(
    conn: &mut SqliteConnection,
    table: &str,
) -> Result<Vec<ActualColumn>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT name, \"type\" AS decl_type, \"notnull\" AS not_null, dflt_value AS default_value, pk FROM pragma_table_info(?) ORDER BY cid",
    )
    .bind(table)
    .fetch_all(&mut *conn)
    .await?;
    let mut columns = Vec::with_capacity(rows.len());
    for row in rows {
        columns.push(ActualColumn {
            name: row.get::<String, _>("name"),
            decl_type: row.try_get::<String, _>("decl_type").unwrap_or_default(),
            not_null: row.get::<i64, _>("not_null") != 0,
            default: row
                .try_get::<Option<String>, _>("default_value")
                .unwrap_or(None),
            pk: row.get::<i64, _>("pk"),
        });
    }
    Ok(columns)
}

async fn fetch_indexes(
    conn: &mut SqliteConnection,
    table: &str,
) -> Result<Vec<ActualIndex>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT name, \"unique\" AS is_unique, origin, partial FROM pragma_index_list(?) ORDER BY seq",
    )
    .bind(table)
    .fetch_all(&mut *conn)
    .await?;
    let mut indexes = Vec::with_capacity(rows.len());
    for row in rows {
        let name: String = row.get("name");
        let info = sqlx::query("SELECT name FROM pragma_index_info(?) ORDER BY seqno")
            .bind(&name)
            .fetch_all(&mut *conn)
            .await?;
        let mut columns = Vec::new();
        let mut has_expression = false;
        for column_row in info {
            match column_row
                .try_get::<Option<String>, _>("name")
                .unwrap_or(None)
            {
                Some(column) => columns.push(column),
                None => has_expression = true,
            }
        }
        indexes.push(ActualIndex {
            name,
            unique: row.get::<i64, _>("is_unique") != 0,
            partial: row.get::<i64, _>("partial") != 0,
            columns,
            has_expression,
        });
    }
    Ok(indexes)
}

async fn fetch_foreign_keys(
    conn: &mut SqliteConnection,
    table: &str,
) -> Result<Vec<ActualFk>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT \"table\" AS ref_table, \"from\" AS from_col, \"to\" AS to_col, on_update, on_delete FROM pragma_foreign_key_list(?) ORDER BY id, seq",
    )
    .bind(table)
    .fetch_all(&mut *conn)
    .await?;
    let mut foreign_keys = Vec::with_capacity(rows.len());
    for row in rows {
        foreign_keys.push(ActualFk {
            table: row.get::<String, _>("ref_table"),
            from: row.get::<String, _>("from_col"),
            to: row.try_get::<Option<String>, _>("to_col").unwrap_or(None),
            on_update: row
                .try_get::<String, _>("on_update")
                .unwrap_or_else(|_| "NO ACTION".to_string()),
            on_delete: row
                .try_get::<String, _>("on_delete")
                .unwrap_or_else(|_| "NO ACTION".to_string()),
        });
    }
    Ok(foreign_keys)
}

async fn introspect(
    conn: &mut SqliteConnection,
    table: &str,
    sql: String,
) -> Result<ActualTable, sqlx::Error> {
    Ok(ActualTable {
        sql,
        columns: fetch_columns(conn, table).await?,
        indexes: fetch_indexes(conn, table).await?,
        foreign_keys: fetch_foreign_keys(conn, table).await?,
    })
}

// ---------------------------------------------------------------------------------------
// DDL rendering
// ---------------------------------------------------------------------------------------

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn column_sql(column: &ColumnDef) -> String {
    if column.primary_key {
        if column.autoincrement {
            // SQLite only accepts AUTOINCREMENT on the exact `INTEGER PRIMARY KEY` spelling.
            return format!(
                "{} INTEGER PRIMARY KEY AUTOINCREMENT",
                quote_ident(column.name)
            );
        }
        let mut sql = format!("{} {}", quote_ident(column.name), column.sql_type);
        if !column.nullable {
            sql.push_str(" NOT NULL");
        }
        sql.push_str(" PRIMARY KEY");
        return sql;
    }
    let mut sql = format!("{} {}", quote_ident(column.name), column.sql_type);
    if !column.nullable {
        sql.push_str(" NOT NULL");
    }
    if column.unique {
        sql.push_str(" UNIQUE");
    }
    if let Some(default) = column.default {
        sql.push_str(" DEFAULT ");
        sql.push_str(default);
    }
    if let Some(reference) = &column.references {
        sql.push_str(" REFERENCES ");
        sql.push_str(&quote_ident(reference.table));
        sql.push('(');
        sql.push_str(&quote_ident(reference.column));
        sql.push(')');
        if let Some(on_delete) = reference.on_delete {
            sql.push_str(" ON DELETE ");
            sql.push_str(on_delete);
        }
    }
    sql
}

/// Re-render an existing (unknown) column so a table rebuild keeps its data and type.
/// Table-level constraints of unknown columns (UNIQUE/CHECK) are not reconstructed; the
/// column itself, its type, NOT NULL and DEFAULT are.
fn preserved_column_sql(column: &ActualColumn) -> String {
    let decl_type = column.decl_type.trim();
    let decl_type = if decl_type.is_empty() {
        "TEXT"
    } else {
        decl_type
    };
    let mut sql = format!("{} {}", quote_ident(&column.name), decl_type);
    if column.not_null {
        sql.push_str(" NOT NULL");
    }
    if let Some(default) = column
        .default
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("NULL"))
    {
        sql.push_str(" DEFAULT ");
        sql.push_str(default);
    }
    sql
}

fn create_index_sql(table: &str, index: &IndexDef) -> String {
    let unique = if index.unique { "UNIQUE " } else { "" };
    let columns = index
        .columns
        .iter()
        .map(|column| quote_ident(column))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "CREATE {unique}INDEX IF NOT EXISTS {} ON {} ({columns})",
        quote_ident(index.name),
        quote_ident(table)
    )
}

fn create_table_sql(
    model: &ModelDef,
    table_name: &str,
    preserved_columns: &[ActualColumn],
    preserved_foreign_keys: &[&ActualFk],
) -> String {
    let mut defs: Vec<String> = model.columns.iter().map(column_sql).collect();
    for column in preserved_columns {
        defs.push(preserved_column_sql(column));
    }
    for fk in preserved_foreign_keys {
        let mut clause = format!(
            "FOREIGN KEY ({}) REFERENCES {}",
            quote_ident(&fk.from),
            quote_ident(&fk.table)
        );
        if let Some(to) = &fk.to {
            clause.push('(');
            clause.push_str(&quote_ident(to));
            clause.push(')');
        }
        if !fk.on_update.eq_ignore_ascii_case("NO ACTION") {
            clause.push_str(" ON UPDATE ");
            clause.push_str(&fk.on_update);
        }
        if !fk.on_delete.eq_ignore_ascii_case("NO ACTION") {
            clause.push_str(" ON DELETE ");
            clause.push_str(&fk.on_delete);
        }
        defs.push(clause);
    }
    format!(
        "CREATE TABLE {} (\n    {}\n)",
        quote_ident(table_name),
        defs.join(",\n    ")
    )
}

// ---------------------------------------------------------------------------------------
// Drift detection
// ---------------------------------------------------------------------------------------

fn standardize_sql_type(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase()
}

fn encloses_whole(text: &str) -> bool {
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '(' if !in_single && !in_double => depth += 1,
            ')' if !in_single && !in_double => {
                depth -= 1;
                if depth == 0 && chars.peek().is_some() {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn normalize_default(value: Option<&str>) -> Option<String> {
    let mut text = value?.trim().to_string();
    if text.is_empty() || text.eq_ignore_ascii_case("NULL") {
        return None;
    }
    while text.len() >= 2 && text.starts_with('(') && text.ends_with(')') && encloses_whole(&text) {
        text = text[1..text.len() - 1].trim().to_string();
    }
    if text.eq_ignore_ascii_case("NULL") {
        return None;
    }
    Some(text)
}

fn format_names(names: &[&str]) -> String {
    if names.is_empty() {
        "[]".to_string()
    } else {
        format!("[{}]", names.join(", "))
    }
}

/// Reasons a table has to be recreated. Empty == the existing table can be migrated in
/// place with ADD COLUMN / CREATE INDEX only.
fn column_drift_reasons(model: &ModelDef, actual: &ActualTable) -> Vec<String> {
    let mut reasons = Vec::new();
    let actual_by_name: HashMap<&str, &ActualColumn> = actual
        .columns
        .iter()
        .map(|column| (column.name.as_str(), column))
        .collect();

    // Primary key membership (ordered by SQLite's pk ordinal).
    let declared_pk = model.primary_key_columns();
    let mut actual_pk_columns: Vec<&ActualColumn> = actual
        .columns
        .iter()
        .filter(|column| column.pk > 0)
        .collect();
    actual_pk_columns.sort_by_key(|column| column.pk);
    let actual_pk: Vec<&str> = actual_pk_columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    if declared_pk != actual_pk {
        reasons.push(format!(
            "primary key drift: database {} vs model {}",
            format_names(&actual_pk),
            format_names(&declared_pk)
        ));
    }

    let declared_autoinc = model.columns.iter().any(|column| column.autoincrement);
    let actual_autoinc = actual
        .sql
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .any(|word| word.eq_ignore_ascii_case("autoincrement"));
    if declared_autoinc != actual_autoinc {
        reasons.push(format!(
            "autoincrement drift: database {actual_autoinc} vs model {declared_autoinc}"
        ));
    }

    for column in &model.columns {
        // Missing columns are handled by the caller (ADD COLUMN vs rebuild).
        let Some(actual_column) = actual_by_name.get(column.name) else {
            continue;
        };
        if column.primary_key {
            // Like GORM, type/nullability/default comparison is skipped for primary keys;
            // presence/order is covered by the PK drift check above and AUTOINCREMENT below.
            continue;
        }
        if actual_column.pk != 0 {
            reasons.push(format!(
                "column `{}` is part of the primary key in the database but not in the model",
                column.name
            ));
        }
        let db_type = standardize_sql_type(&actual_column.decl_type);
        let model_type = standardize_sql_type(column.sql_type);
        if db_type != model_type {
            reasons.push(format!(
                "column `{}` type drift: database `{}` vs model `{}`",
                column.name, actual_column.decl_type, column.sql_type
            ));
        }
        let db_nullable = !actual_column.not_null;
        if db_nullable != column.nullable {
            reasons.push(format!(
                "column `{}` nullability drift: database {} vs model {}",
                column.name,
                if db_nullable { "NULL" } else { "NOT NULL" },
                if column.nullable { "NULL" } else { "NOT NULL" }
            ));
        }
        let db_default = normalize_default(actual_column.default.as_deref());
        let model_default = normalize_default(column.default);
        if db_default != model_default {
            reasons.push(format!(
                "column `{}` default drift: database {:?} vs model {:?}",
                column.name, actual_column.default, column.default
            ));
        }
        if column.unique {
            let has_unique = actual.indexes.iter().any(|index| {
                index.unique
                    && !index.has_expression
                    && index.columns.len() == 1
                    && index.columns[0] == column.name
            });
            if !has_unique {
                reasons.push(format!(
                    "column `{}` is declared UNIQUE but the database has no unique index on it",
                    column.name
                ));
            }
        }
        if let Some(reference) = &column.references {
            let expected_delete = reference.on_delete.unwrap_or("NO ACTION");
            let matched = actual.foreign_keys.iter().any(|fk| {
                fk.from == column.name
                    && fk.table == reference.table
                    && fk.to.as_deref() == Some(reference.column)
                    && fk.on_delete.eq_ignore_ascii_case(expected_delete)
            });
            if !matched {
                reasons.push(format!(
                    "foreign key drift on column `{}`: expected REFERENCES {}({}) ON DELETE {}",
                    column.name, reference.table, reference.column, expected_delete
                ));
            }
        }
    }
    reasons
}

fn index_matches(existing: &ActualIndex, declared: &IndexDef) -> bool {
    existing.unique == declared.unique
        && !existing.partial
        && !existing.has_expression
        && existing.columns.len() == declared.columns.len()
        && existing
            .columns
            .iter()
            .zip(declared.columns.iter())
            .all(|(existing, declared)| existing == declared)
}

// ---------------------------------------------------------------------------------------
// Migration steps
// ---------------------------------------------------------------------------------------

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

/// SQLite has no ALTER COLUMN, so a drifted table is rebuilt GORM-style:
/// create `__modl_tmp_<table>` with the model definition, copy every existing column
/// (unknown columns included), drop the old table, rename the temp table into place and
/// replay its indexes/triggers. The caller has already switched `PRAGMA foreign_keys` off
/// on this connection; the whole sequence runs inside one transaction.
async fn rebuild_table(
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
