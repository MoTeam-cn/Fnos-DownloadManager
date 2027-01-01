use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{Data, DeriveInput, Fields};

use crate::attrs::{parse_field_attrs, parse_table_attrs};
use crate::types::sql_type_of;

pub(crate) fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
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
