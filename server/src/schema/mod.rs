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
mod error;
mod model;
mod report;

pub use engine::auto_migrate;
pub use error::SchemaError;
pub use model::{ColumnDef, IndexDef, Model, ModelDef, ReferenceDef};
pub use report::{ColumnAdded, MigrationReport, TableRebuild};
