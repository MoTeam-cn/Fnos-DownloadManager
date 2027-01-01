//! `#[derive(Model)]` for MoDL's declarative, GORM `AutoMigrate`-style schema.
//!
//! A struct annotated with `#[model(table = "...")]` describes one SQLite table;
//! its fields are the columns and the Rust type decides the SQLite type:
//!
//! | Rust type                        | SQLite type | Nullable |
//! |----------------------------------|-------------|----------|
//! | `String`                         | `TEXT`      | no       |
//! | `i64` / `i32` / `u32` / `bool`   | `INTEGER`   | no       |
//! | `f64` / `f32`                    | `REAL`      | no       |
//! | `Vec<u8>`                        | `BLOB`      | no       |
//! | `Option<T>`                      | type of `T` | yes      |
//!
//! Field attributes (`#[model(...)]`):
//! `primary_key`, `autoincrement`, `not_null`, `nullable`, `unique`,
//! `default = "<raw SQL expression>", `column = "db_name"`,
//! `references = "other_table(column)"`, `on_delete = "CASCADE"`,
//! `index`, `unique_index`, `sql_type = "..."`, `ignore`.
//!
//! Struct attributes: `#[model(table = "...")]` plus any number of
//! `#[model(index(name = "idx_x", columns = "a,b", unique))]`.
//!
//! The generated impl only depends on `::modl_server::schema`.

use proc_macro::TokenStream;
use syn::parse_macro_input;

mod attrs;
mod expand;
mod types;

#[proc_macro_derive(Model, attributes(model))]
pub fn derive_model(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as syn::DeriveInput);
    match expand::expand(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}
