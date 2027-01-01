//! DDL rendering helpers: identifier quoting, column definitions, indexes and `CREATE TABLE`.

use super::super::{ColumnDef, IndexDef, ModelDef};
use super::introspect::{ActualColumn, ActualFk};

pub(super) fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub(super) fn column_sql(column: &ColumnDef) -> String {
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
pub(super) fn preserved_column_sql(column: &ActualColumn) -> String {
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

pub(super) fn create_index_sql(table: &str, index: &IndexDef) -> String {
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

pub(super) fn create_table_sql(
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
