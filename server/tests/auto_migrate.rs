#![allow(dead_code)] // model structs are pure schema declarations; fields are read by SQL, not Rust

//! Tests for the declarative, GORM `AutoMigrate`-style schema system.
//!
//! `server/src/models.rs` is the source of truth for the schema (there are no SQL migration
//! files anymore). These tests exercise `schema::auto_migrate` directly against real SQLite
//! databases: empty-DB creation, idempotency, legacy-schema adoption, additive columns and
//! indexes, SQLite table rebuilds for type/nullability/unique/FK drift, FK safety, and the
//! rule that unknown tables/columns are never dropped.

#[path = "auto_migrate/additive_columns.rs"]
mod additive_columns;
#[path = "auto_migrate/common.rs"]
mod common;
#[path = "auto_migrate/constraints.rs"]
mod constraints;
#[path = "auto_migrate/empty_and_legacy.rs"]
mod empty_and_legacy;
#[path = "auto_migrate/rebuilds.rs"]
mod rebuilds;
