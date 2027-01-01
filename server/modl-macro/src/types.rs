use syn::{GenericArgument, PathArguments, Type};

/// Returns `(sql_type, is_option)`.
pub(crate) fn sql_type_of(ty: &Type, override_type: Option<&str>) -> syn::Result<(String, bool)> {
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
