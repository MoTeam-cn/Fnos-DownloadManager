//! Declarative, GORM `AutoMigrate`-style schema management for MoDL's SQLite database.
//!
//! Models are plain Rust structs that derive [`Model`] (see the `modl-macro` crate).
//! At startup [`auto_migrate`] compares the declared models with the live SQLite schema
//! and applies additive/drift corrections in place:
//!
//! * create missing tables (plus their declared indexes);
//! * add missing columns with `ALTER TABLE ... ADD COLUMN`;
//! * create missing indexes (and re-create an index whose definition drifted);
//! * rebuild a table with the SQLite `create temp -> copy -> drop -> rename` sequence
//!   when a declared column's type, nullability, default, uniqueness, primary key,
//!   AUTOINCREMENT flag or foreign key no longer matches the declaration.
//!
//! Columns and tables that exist in the database but are not declared in the model are
//! **never dropped** (GORM's `AutoMigrate` does not delete unknown columns either).
//! Rebuilds copy every existing column, including unknown ones. A second run against an
//! up-to-date database is a no-op and returns an empty [`MigrationReport`].
//!
//! See `docs/auto-migration.md` for the design notes and the GORM references.

mod engine;

pub use engine::auto_migrate;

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

/// What [`auto_migrate`] changed. An empty report means the schema was already current.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    /// Tables created from scratch.
    pub tables_created: Vec<String>,
    /// Columns added with `ALTER TABLE ... ADD COLUMN` (table, column).
    pub columns_added: Vec<ColumnAdded>,
    /// Tables rebuilt via the SQLite temp-table copy sequence, with the drift reasons.
    pub tables_rebuilt: Vec<TableRebuild>,
    /// Indexes created (missing, or re-created after a definition drift).
    pub indexes_created: Vec<String>,
}

/// One column added by `ALTER TABLE ... ADD COLUMN`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnAdded {
    pub table: String,
    pub column: String,
}

/// One table rebuilt because its live schema drifted from the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRebuild {
    pub table: String,
    pub reasons: Vec<String>,
}

impl MigrationReport {
    /// Total number of schema changes applied.
    pub fn change_count(&self) -> usize {
        self.tables_created.len()
            + self.columns_added.len()
            + self.tables_rebuilt.len()
            + self.indexes_created.len()
    }

    /// True when the database already matched the models (second run, no-op).
    pub fn is_empty(&self) -> bool {
        self.change_count() == 0
    }
}

/// Errors returned by [`auto_migrate`].
#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("invalid model definition for table `{table}`: {message}")]
    InvalidModel { table: String, message: String },
    #[error(
        "cannot add column `{column}` to table `{table}`: it is NOT NULL without a DEFAULT and the table already has rows; declare a DEFAULT or make the field Option<T>"
    )]
    MissingDefault { table: String, column: String },
    #[error("table `{table}` rebuild failed: {message}")]
    Rebuild { table: String, message: String },
    #[error("foreign key check failed after schema rebuild: {0}")]
    ForeignKeyViolation(String),
}

impl SchemaError {
    pub(crate) fn invalid(table: &str, message: impl Into<String>) -> Self {
        Self::InvalidModel {
            table: table.to_string(),
            message: message.into(),
        }
    }
}
