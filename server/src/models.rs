//! Declarative database models: the single source of truth for MoDL's SQLite schema.
//!
//! Every table that used to live in `migrations/*.sql` is declared here as a Rust struct.
//! `#[derive(Model)]` turns the field declarations into a [`ModelDef`] and
//! `schema::auto_migrate(&pool, models::all())` reconciles the live database with them at
//! startup (GORM `AutoMigrate` style). Add a field to a struct to add a column; change its
//! Rust type/`Option`/attributes to change the column. See `docs/auto-migration.md`.

use crate::schema::{Model as SchemaModel, ModelDef};
use modl_macro::Model as ModelDerive;

/// `settings`: key/value application settings (JSON values).
#[derive(ModelDerive)]
#[model(table = "settings")]
pub struct Setting {
    #[model(primary_key)]
    pub key: String,
    pub value: String,
}

/// `admins`: the single admin account (id = 1), password hash and auth version.
#[derive(ModelDerive)]
#[model(table = "admins")]
pub struct Admin {
    #[model(primary_key)]
    pub id: i64,
    pub password_hash: String,
    #[model(default = "1")]
    pub auth_version: i64,
    pub created_at: String,
}

/// `auth_sessions`: a login session whose lifetime bounds its access/refresh tokens.
#[derive(ModelDerive)]
#[model(
    table = "auth_sessions",
    index(name = "idx_auth_sessions_expires_at", columns = "expires_at")
)]
pub struct AuthSession {
    #[model(primary_key)]
    pub sid: String,
    pub created_at: String,
    pub expires_at: String,
    pub revoked_at: Option<String>,
    pub last_used_at: Option<String>,
    pub ip: Option<String>,
}

/// `refresh_tokens`: rotating refresh tokens (hash only, single use, revocable with the session).
#[derive(ModelDerive)]
#[model(
    table = "refresh_tokens",
    index(name = "idx_refresh_tokens_sid", columns = "sid")
)]
pub struct RefreshToken {
    #[model(primary_key)]
    pub id: String,
    #[model(references = "auth_sessions(sid)", on_delete = "CASCADE")]
    pub sid: String,
    #[model(unique)]
    pub token_hash: Vec<u8>,
    pub created_at: String,
    pub expires_at: String,
    pub used_at: Option<String>,
    pub replaced_by: Option<String>,
}

/// `api_tokens`: JSON-RPC bearer tokens (secret hash only; `revoked_at` doubles as disabled).
#[derive(ModelDerive)]
#[model(table = "api_tokens")]
pub struct ApiToken {
    #[model(primary_key)]
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    #[model(unique)]
    pub token_hash: Vec<u8>,
    pub scopes: String,
    pub allowed_dirs: String,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub last_used_ip: Option<String>,
    pub created_at: String,
    pub revoked_at: Option<String>,
}

/// `audit_log`: append-only audit trail of token / RPC / task operations.
#[derive(ModelDerive)]
#[model(
    table = "audit_log",
    index(name = "idx_audit_log_kind", columns = "kind,id")
)]
pub struct AuditLog {
    #[model(primary_key, autoincrement)]
    pub id: i64,
    pub at: String,
    pub kind: String,
    pub token_id: Option<String>,
    pub token_name: Option<String>,
    pub ip: Option<String>,
    pub method: Option<String>,
    pub outcome: String,
    pub note: Option<String>,
}

/// `task_meta`: MoDL-side metadata for aria2 GIDs (add time, source, original options).
#[derive(ModelDerive)]
#[model(table = "task_meta")]
pub struct TaskMeta {
    #[model(primary_key)]
    pub gid: String,
    pub added_at: String,
    pub source: Option<String>,
    pub options_json: Option<String>,
    /// Magnet confirmation state: `pending` (metadata fetching or files awaiting user
    /// confirmation), `confirmed` (user confirmed), `metadata` (hidden metadata-only GID).
    pub confirm_state: Option<String>,
    /// For the resolved download GID: the original magnet metadata GID it replaced.
    pub metadata_gid: Option<String>,
}

/// All models in dependency order: referenced tables come before referencing ones.
pub fn all() -> Vec<ModelDef> {
    vec![
        Setting::model_def(),
        Admin::model_def(),
        AuthSession::model_def(),
        RefreshToken::model_def(),
        ApiToken::model_def(),
        AuditLog::model_def(),
        TaskMeta::model_def(),
    ]
}

/// Every table name declared by [`all`], in migration order.
pub fn table_names() -> Vec<&'static str> {
    all().into_iter().map(|model| model.table).collect()
}
