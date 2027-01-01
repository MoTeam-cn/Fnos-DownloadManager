//! Declarative model types consumed by [`super::auto_migrate`] and produced by the
//! `modl_macro::Model` derive.

/// A declarative database model: a Rust struct whose fields are the table's columns.
/// Implement it with `#[derive(modl_macro::Model)]` and `#[model(table = "...")]`.
pub trait Model {
    /// The table this model declares (columns + indexes).
    fn model_def() -> ModelDef;
}

/// Complete declaration of one SQLite table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDef {
    pub table: &'static str,
    pub columns: Vec<ColumnDef>,
    pub indexes: Vec<IndexDef>,
}

/// Declarative column definition (one struct field).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnDef {
    pub name: &'static str,
    /// SQLite declared type: `TEXT`, `INTEGER`, `REAL`, `BLOB`, ...
    pub sql_type: &'static str,
    pub nullable: bool,
    pub primary_key: bool,
    /// `INTEGER PRIMARY KEY AUTOINCREMENT`; implies `primary_key`.
    pub autoincrement: bool,
    /// Inline `UNIQUE` column constraint.
    pub unique: bool,
    /// Raw SQL default expression (`1`, `'x'`, `CURRENT_TIMESTAMP`, ...).
    pub default: Option<&'static str>,
    /// Optional `REFERENCES table(column) [ON DELETE ...]` column constraint.
    pub references: Option<ReferenceDef>,
}

/// Foreign key target for a column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceDef {
    pub table: &'static str,
    pub column: &'static str,
    /// `CASCADE`, `SET NULL`, `RESTRICT`, `NO ACTION` or `SET DEFAULT`.
    pub on_delete: Option<&'static str>,
}

/// Table index declaration. A unique index is a `CREATE UNIQUE INDEX`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexDef {
    pub name: &'static str,
    pub columns: Vec<&'static str>,
    pub unique: bool,
}

impl ModelDef {
    /// Look up one declared column by its SQLite name.
    pub fn column(&self, name: &str) -> Option<&ColumnDef> {
        self.columns.iter().find(|column| column.name == name)
    }

    /// Declared primary-key column names, in declaration order.
    pub fn primary_key_columns(&self) -> Vec<&'static str> {
        self.columns
            .iter()
            .filter(|column| column.primary_key)
            .map(|column| column.name)
            .collect()
    }
}
