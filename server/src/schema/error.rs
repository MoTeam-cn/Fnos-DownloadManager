//! Schema errors returned by [`super::auto_migrate`].

/// Errors returned by [`super::auto_migrate`].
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
