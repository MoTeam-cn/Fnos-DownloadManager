//! Model-definition validation, run before any SQL is executed.

use std::collections::HashSet;

use super::super::{ModelDef, SchemaError};
use super::drift::standardize_sql_type;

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

pub(super) fn validate_models(models: &[ModelDef]) -> Result<(), SchemaError> {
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
