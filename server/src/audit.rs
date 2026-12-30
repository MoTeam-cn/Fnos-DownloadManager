//! Audit log (recent activity shown on the RPC credentials page).
//! Writes are best-effort and never fail the request; details never include token secrets.

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::clock::format_rfc3339;

/// Matches web/src/types/api.ts AuditEntry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditEntry {
    pub id: String,
    pub at: String,
    pub kind: String,
    pub outcome: String,
    pub method: String,
    pub token_name: Option<String>,
    pub ip: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub async fn record(
    pool: &SqlitePool,
    now: i64,
    kind: &str,
    outcome: &str,
    method: &str,
    token_id: Option<&str>,
    token_name: Option<&str>,
    ip: &str,
    note: Option<&str>,
) {
    let at = format_rfc3339(now);
    let result = sqlx::query(
        "INSERT INTO audit_log (at, kind, token_id, token_name, ip, method, outcome, note) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(at)
    .bind(kind)
    .bind(token_id)
    .bind(token_name)
    .bind(ip)
    .bind(method)
    .bind(outcome)
    .bind(note)
    .execute(pool)
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "failed to write audit log entry");
    }
}

/// Newest-first activity feed (latest 100 entries), matching TokensPayload.activity.
pub async fn recent(pool: &SqlitePool) -> Vec<AuditEntry> {
    type Row = (
        i64,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Result<Vec<Row>, sqlx::Error> = sqlx::query_as(
        "SELECT id, at, kind, outcome, method, token_name, ip, note \
         FROM audit_log ORDER BY id DESC LIMIT 100",
    )
    .fetch_all(pool)
    .await;
    match rows {
        Ok(rows) => rows
            .into_iter()
            .map(
                |(id, at, kind, outcome, method, token_name, ip, note)| AuditEntry {
                    id: format!("aud_{id}"),
                    at,
                    kind,
                    outcome,
                    method,
                    token_name,
                    ip: ip.unwrap_or_default(),
                    note,
                },
            )
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "failed to read audit log");
            Vec::new()
        }
    }
}
