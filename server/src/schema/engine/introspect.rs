//! Live-schema introspection: read the actual table SQL, columns, indexes and foreign keys
//! through SQLite PRAGMAs.

use sqlx::{Row, SqliteConnection};

#[derive(Debug, Clone)]
pub(super) struct ActualTable {
    pub(super) sql: String,
    pub(super) columns: Vec<ActualColumn>,
    pub(super) indexes: Vec<ActualIndex>,
    pub(super) foreign_keys: Vec<ActualFk>,
}

#[derive(Debug, Clone)]
pub(super) struct ActualColumn {
    pub(super) name: String,
    pub(super) decl_type: String,
    pub(super) not_null: bool,
    pub(super) default: Option<String>,
    pub(super) pk: i64,
}

#[derive(Debug, Clone)]
pub(super) struct ActualIndex {
    pub(super) name: String,
    pub(super) unique: bool,
    pub(super) partial: bool,
    pub(super) columns: Vec<String>,
    pub(super) has_expression: bool,
}

#[derive(Debug, Clone)]
pub(super) struct ActualFk {
    pub(super) table: String,
    pub(super) from: String,
    pub(super) to: Option<String>,
    pub(super) on_update: String,
    pub(super) on_delete: String,
}

pub(super) async fn fetch_table_sql(
    conn: &mut SqliteConnection,
    table: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row = sqlx::query("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?")
        .bind(table)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(row.and_then(|row| row.try_get::<Option<String>, _>("sql").ok().flatten()))
}

pub(super) async fn fetch_columns(
    conn: &mut SqliteConnection,
    table: &str,
) -> Result<Vec<ActualColumn>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT name, \"type\" AS decl_type, \"notnull\" AS not_null, dflt_value AS default_value, pk FROM pragma_table_info(?) ORDER BY cid",
    )
    .bind(table)
    .fetch_all(&mut *conn)
    .await?;
    let mut columns = Vec::with_capacity(rows.len());
    for row in rows {
        columns.push(ActualColumn {
            name: row.get::<String, _>("name"),
            decl_type: row.try_get::<String, _>("decl_type").unwrap_or_default(),
            not_null: row.get::<i64, _>("not_null") != 0,
            default: row
                .try_get::<Option<String>, _>("default_value")
                .unwrap_or(None),
            pk: row.get::<i64, _>("pk"),
        });
    }
    Ok(columns)
}

pub(super) async fn fetch_indexes(
    conn: &mut SqliteConnection,
    table: &str,
) -> Result<Vec<ActualIndex>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT name, \"unique\" AS is_unique, origin, partial FROM pragma_index_list(?) ORDER BY seq",
    )
    .bind(table)
    .fetch_all(&mut *conn)
    .await?;
    let mut indexes = Vec::with_capacity(rows.len());
    for row in rows {
        let name: String = row.get("name");
        let info = sqlx::query("SELECT name FROM pragma_index_info(?) ORDER BY seqno")
            .bind(&name)
            .fetch_all(&mut *conn)
            .await?;
        let mut columns = Vec::new();
        let mut has_expression = false;
        for column_row in info {
            match column_row
                .try_get::<Option<String>, _>("name")
                .unwrap_or(None)
            {
                Some(column) => columns.push(column),
                None => has_expression = true,
            }
        }
        indexes.push(ActualIndex {
            name,
            unique: row.get::<i64, _>("is_unique") != 0,
            partial: row.get::<i64, _>("partial") != 0,
            columns,
            has_expression,
        });
    }
    Ok(indexes)
}

pub(super) async fn fetch_foreign_keys(
    conn: &mut SqliteConnection,
    table: &str,
) -> Result<Vec<ActualFk>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT \"table\" AS ref_table, \"from\" AS from_col, \"to\" AS to_col, on_update, on_delete FROM pragma_foreign_key_list(?) ORDER BY id, seq",
    )
    .bind(table)
    .fetch_all(&mut *conn)
    .await?;
    let mut foreign_keys = Vec::with_capacity(rows.len());
    for row in rows {
        foreign_keys.push(ActualFk {
            table: row.get::<String, _>("ref_table"),
            from: row.get::<String, _>("from_col"),
            to: row.try_get::<Option<String>, _>("to_col").unwrap_or(None),
            on_update: row
                .try_get::<String, _>("on_update")
                .unwrap_or_else(|_| "NO ACTION".to_string()),
            on_delete: row
                .try_get::<String, _>("on_delete")
                .unwrap_or_else(|_| "NO ACTION".to_string()),
        });
    }
    Ok(foreign_keys)
}

pub(super) async fn introspect(
    conn: &mut SqliteConnection,
    table: &str,
    sql: String,
) -> Result<ActualTable, sqlx::Error> {
    Ok(ActualTable {
        sql,
        columns: fetch_columns(conn, table).await?,
        indexes: fetch_indexes(conn, table).await?,
        foreign_keys: fetch_foreign_keys(conn, table).await?,
    })
}
