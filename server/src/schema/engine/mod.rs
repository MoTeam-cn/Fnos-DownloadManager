//! SQLite engine behind [`super::auto_migrate`]: introspect the live schema with PRAGMAs,
//! diff it against the declared [`super::ModelDef`]s and apply the result the way GORM's
//! SQLite migrator does (create table / ADD COLUMN / create index / recreate table).

mod ddl;
mod drift;
mod introspect;
mod migrate;
mod rebuild;
mod validate;

pub use migrate::auto_migrate;
