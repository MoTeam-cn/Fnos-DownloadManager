//! Drift detection between a declared model and the live introspected table.

use std::collections::HashMap;

use super::super::{IndexDef, ModelDef};
use super::introspect::{ActualColumn, ActualIndex, ActualTable};

pub(super) fn standardize_sql_type(value: &str) -> String {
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
pub(super) fn column_drift_reasons(model: &ModelDef, actual: &ActualTable) -> Vec<String> {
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

pub(super) fn index_matches(existing: &ActualIndex, declared: &IndexDef) -> bool {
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
