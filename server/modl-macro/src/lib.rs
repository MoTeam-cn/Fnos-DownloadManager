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
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{
    parse_macro_input, Data, DeriveInput, Fields, GenericArgument, LitStr, PathArguments, Type,
};

#[proc_macro_derive(Model, attributes(model))]
pub fn derive_model(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[derive(Default)]
struct TableAttr {
    table: Option<String>,
    indexes: Vec<IndexAttr>,
}

#[derive(Default, Clone)]
struct IndexAttr {
    name: Option<String>,
    columns: Vec<String>,
    unique: bool,
}

#[derive(Default)]
struct FieldAttr {
    column: Option<String>,
    primary_key: bool,
    autoincrement: bool,
    not_null: bool,
    nullable: bool,
    unique: bool,
    default: Option<String>,
    references: Option<(String, String)>,
    on_delete: Option<String>,
    index: bool,
    unique_index: bool,
    sql_type: Option<String>,
    ignore: bool,
}

fn parse_table_attrs(input: &DeriveInput) -> syn::Result<TableAttr> {
    let mut out = TableAttr::default();
    for attr in &input.attrs {
        if !attr.path().is_ident("model") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("table") {
                let lit: LitStr = meta.value()?.parse()?;
                out.table = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("index") {
                let mut idx = IndexAttr::default();
                meta.parse_nested_meta(|inner| {
                    if inner.path.is_ident("name") {
                        idx.name = Some(inner.value()?.parse::<LitStr>()?.value());
                        Ok(())
                    } else if inner.path.is_ident("columns") {
                        let lit: LitStr = inner.value()?.parse()?;
                        idx.columns = lit
                            .value()
                            .split(',')
                            .map(|part| part.trim().to_string())
                            .filter(|part| !part.is_empty())
                            .collect();
                        Ok(())
                    } else if inner.path.is_ident("unique") {
                        idx.unique = true;
                        Ok(())
                    } else {
                        Err(inner.error("unknown index option; expected name, columns or unique"))
                    }
                })?;
                out.indexes.push(idx);
                Ok(())
            } else {
                Err(meta.error("unknown model attribute; expected table = \"...\" or index(...)"))
            }
        })?;
    }
    Ok(out)
}

fn parse_field_attrs(attrs: &[syn::Attribute]) -> syn::Result<FieldAttr> {
    let mut out = FieldAttr::default();
    for attr in attrs {
        if !attr.path().is_ident("model") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("primary_key") {
                out.primary_key = true;
                Ok(())
            } else if meta.path.is_ident("autoincrement") {
                out.autoincrement = true;
                Ok(())
            } else if meta.path.is_ident("not_null") {
                out.not_null = true;
                Ok(())
            } else if meta.path.is_ident("nullable") {
                out.nullable = true;
                Ok(())
            } else if meta.path.is_ident("unique") {
                out.unique = true;
                Ok(())
            } else if meta.path.is_ident("index") {
                out.index = true;
                Ok(())
            } else if meta.path.is_ident("unique_index") {
                out.unique_index = true;
                Ok(())
            } else if meta.path.is_ident("ignore") {
                out.ignore = true;
                Ok(())
            } else if meta.path.is_ident("column") {
                out.column = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            } else if meta.path.is_ident("default") {
                out.default = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            } else if meta.path.is_ident("sql_type") {
                out.sql_type = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            } else if meta.path.is_ident("references") {
                let literal: LitStr = meta.value()?.parse()?;
                let value = literal.value();
                let (table, column) = value
                    .split_once('(')
                    .and_then(|(t, rest)| rest.strip_suffix(')').map(|c| (t.trim(), c.trim())))
                    .or_else(|| value.split_once('.').map(|(t, c)| (t.trim(), c.trim())))
                    .ok_or_else(|| {
                        meta.error(
                            "references must look like \"table(column)\" or \"table.column\"",
                        )
                    })?;
                if table.is_empty() || column.is_empty() {
                    return Err(meta.error("references must name both a table and a column"));
                }
                out.references = Some((table.to_string(), column.to_string()));
                Ok(())
            } else if meta.path.is_ident("on_delete") {
                out.on_delete = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            } else {
                Err(meta.error("unknown field attribute; see modl-macro docs"))
            }
        })?;
    }
    Ok(out)
}

/// Returns `(sql_type, is_option)`.
fn sql_type_of(ty: &Type, override_type: Option<&str>) -> syn::Result<(String, bool)> {
    let (inner, is_option) = match ty {
        Type::Path(path) => {
            let segment = path
                .path
                .segments
                .last()
                .ok_or_else(|| syn::Error::new_spanned(ty, "unsupported field type"))?;
            if segment.ident == "Option" {
                let inner = match &segment.arguments {
                    PathArguments::AngleBracketed(args) => {
                        args.args.iter().find_map(|arg| match arg {
                            GenericArgument::Type(inner) => Some(inner.clone()),
                            _ => None,
                        })
                    }
                    _ => None,
                };
                match inner {
                    Some(inner) => (inner, true),
                    None => {
                        return Err(syn::Error::new_spanned(
                            ty,
                            "Option<T> needs exactly one type argument",
                        ))
                    }
                }
            } else {
                (ty.clone(), false)
            }
        }
        _ => {
            return Err(syn::Error::new_spanned(
                ty,
                "unsupported field type; use String, i64, bool, Vec<u8>, f64 or Option<T>",
            ))
        }
    };
    if let Some(explicit) = override_type {
        return Ok((explicit.to_ascii_uppercase(), is_option));
    }
    let path = match &inner {
        Type::Path(path) => path,
        _ => {
            return Err(syn::Error::new_spanned(
                ty,
                "unsupported field type; use String, i64, bool, Vec<u8>, f64 or Option<T>",
            ))
        }
    };
    let segment = path
        .path
        .segments
        .last()
        .ok_or_else(|| syn::Error::new_spanned(ty, "unsupported field type"))?;
    let name = segment.ident.to_string();
    let sql = match name.as_str() {
        "String" | "str" => "TEXT",
        "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize"
        | "bool" => "INTEGER",
        "f32" | "f64" => "REAL",
        "Vec" => {
            let is_byte_vec = match &segment.arguments {
                PathArguments::AngleBracketed(args) => args.args.iter().any(|arg| match arg {
                    GenericArgument::Type(Type::Path(inner_path)) => inner_path
                        .path
                        .segments
                        .last()
                        .map(|s| s.ident == "u8")
                        .unwrap_or(false),
                    _ => false,
                }),
                _ => false,
            };
            if is_byte_vec {
                "BLOB"
            } else {
                return Err(syn::Error::new_spanned(
                    ty,
                    "only Vec<u8> is supported; add #[model(sql_type = \"...\")] for other vectors",
                ));
            }
        }
        other => {
            return Err(syn::Error::new_spanned(
                ty,
                format!("unsupported field type `{other}`; add #[model(sql_type = \"...\")] to declare its SQLite type explicitly"),
            ));
        }
    };
    Ok((sql.to_string(), is_option))
}

fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "Model derive does not support generic structs",
        ));
    }
    let table_attr = parse_table_attrs(&input)?;
    let table = table_attr.table.clone().ok_or_else(|| {
        syn::Error::new_spanned(&input.ident, "missing #[model(table = \"...\")] attribute")
    })?;
    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => named.named.iter().collect::<Vec<_>>(),
            _ => {
                return Err(syn::Error::new_spanned(
                    &input.ident,
                    "Model derive requires a struct with named fields",
                ))
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "Model derive can only be used on structs",
            ))
        }
    };

    let mut column_tokens: Vec<TokenStream2> = Vec::new();
    let mut index_tokens: Vec<TokenStream2> = Vec::new();
    let mut declared_columns: Vec<String> = Vec::new();

    for field in fields {
        let attrs = parse_field_attrs(&field.attrs)?;
        if attrs.ignore {
            continue;
        }
        let ident = field
            .ident
            .as_ref()
            .ok_or_else(|| syn::Error::new_spanned(field, "Model derive requires named fields"))?;
        let column_name = attrs.column.clone().unwrap_or_else(|| ident.to_string());
        let (sql_type, is_option) = sql_type_of(&field.ty, attrs.sql_type.as_deref())?;
        let nullable = if attrs.not_null {
            false
        } else if attrs.nullable {
            true
        } else {
            is_option
        };
        if attrs.not_null && attrs.nullable {
            return Err(syn::Error::new_spanned(
                field,
                "`not_null` and `nullable` are mutually exclusive",
            ));
        }
        if attrs.autoincrement && !attrs.primary_key {
            return Err(syn::Error::new_spanned(
                field,
                "`autoincrement` requires `primary_key`",
            ));
        }
        if attrs.autoincrement && sql_type != "INTEGER" {
            return Err(syn::Error::new_spanned(
                field,
                "`autoincrement` requires an INTEGER field (i64)",
            ));
        }
        if attrs.primary_key && nullable {
            return Err(syn::Error::new_spanned(
                field,
                "a primary key column cannot be nullable",
            ));
        }
        if attrs.on_delete.is_some() && attrs.references.is_none() {
            return Err(syn::Error::new_spanned(
                field,
                "`on_delete` requires `references`",
            ));
        }
        let default_tokens = match &attrs.default {
            Some(value) => quote!(::std::option::Option::Some(#value)),
            None => quote!(::std::option::Option::None),
        };
        let reference_tokens = match &attrs.references {
            Some((ref_table, ref_column)) => {
                let on_delete = match &attrs.on_delete {
                    Some(action) => quote!(::std::option::Option::Some(#action)),
                    None => quote!(::std::option::Option::None),
                };
                quote!(::std::option::Option::Some(::modl_server::schema::ReferenceDef {
                    table: #ref_table,
                    column: #ref_column,
                    on_delete: #on_delete,
                }))
            }
            None => quote!(::std::option::Option::None),
        };
        let primary_key = attrs.primary_key;
        let autoincrement = attrs.autoincrement;
        let unique = attrs.unique;
        column_tokens.push(quote! {
            ::modl_server::schema::ColumnDef {
                name: #column_name,
                sql_type: #sql_type,
                nullable: #nullable,
                primary_key: #primary_key,
                autoincrement: #autoincrement,
                unique: #unique,
                default: #default_tokens,
                references: #reference_tokens,
            }
        });
        if attrs.index || attrs.unique_index {
            let index_name = format!("idx_{}_{}", table, column_name);
            let unique = attrs.unique_index;
            index_tokens.push(quote! {
                ::modl_server::schema::IndexDef {
                    name: #index_name,
                    columns: ::std::vec![#column_name],
                    unique: #unique,
                }
            });
        }
        declared_columns.push(column_name);
    }

    if column_tokens.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "Model derive requires at least one column field",
        ));
    }

    for idx in &table_attr.indexes {
        let name = idx.name.clone().ok_or_else(|| {
            syn::Error::new_spanned(&input.ident, "`index(...)` requires name = \"...\"")
        })?;
        if idx.columns.is_empty() {
            return Err(syn::Error::new_spanned(
                &input.ident,
                format!("index `{name}` needs columns = \"a,b\""),
            ));
        }
        for column in &idx.columns {
            if !declared_columns.iter().any(|declared| declared == column) {
                return Err(syn::Error::new_spanned(
                    &input.ident,
                    format!("index `{name}` references unknown column `{column}`"),
                ));
            }
        }
        let columns = &idx.columns;
        let unique = idx.unique;
        index_tokens.push(quote! {
            ::modl_server::schema::IndexDef {
                name: #name,
                columns: ::std::vec![#(#columns),*],
                unique: #unique,
            }
        });
    }

    let ident = &input.ident;
    let expanded = quote! {
        impl ::modl_server::schema::Model for #ident {
            fn model_def() -> ::modl_server::schema::ModelDef {
                ::modl_server::schema::ModelDef {
                    table: #table,
                    columns: ::std::vec![#(#column_tokens),*],
                    indexes: ::std::vec![#(#index_tokens),*],
                }
            }
        }
    };
    Ok(expanded)
}
