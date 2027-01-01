//! Migration report types returned by [`super::auto_migrate`].

/// What [`super::auto_migrate`] changed. An empty report means the schema was already current.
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
