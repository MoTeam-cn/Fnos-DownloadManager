use syn::{DeriveInput, LitStr};

#[derive(Default)]
pub(crate) struct TableAttr {
    pub(crate) table: Option<String>,
    pub(crate) indexes: Vec<IndexAttr>,
}

#[derive(Default, Clone)]
pub(crate) struct IndexAttr {
    pub(crate) name: Option<String>,
    pub(crate) columns: Vec<String>,
    pub(crate) unique: bool,
}

#[derive(Default)]
pub(crate) struct FieldAttr {
    pub(crate) column: Option<String>,
    pub(crate) primary_key: bool,
    pub(crate) autoincrement: bool,
    pub(crate) not_null: bool,
    pub(crate) nullable: bool,
    pub(crate) unique: bool,
    pub(crate) default: Option<String>,
    pub(crate) references: Option<(String, String)>,
    pub(crate) on_delete: Option<String>,
    pub(crate) index: bool,
    pub(crate) unique_index: bool,
    pub(crate) sql_type: Option<String>,
    pub(crate) ignore: bool,
}

pub(crate) fn parse_table_attrs(input: &DeriveInput) -> syn::Result<TableAttr> {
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

pub(crate) fn parse_field_attrs(attrs: &[syn::Attribute]) -> syn::Result<FieldAttr> {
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
