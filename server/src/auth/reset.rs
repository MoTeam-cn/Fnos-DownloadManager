//! Local-only admin password recovery: never exposed over HTTP.

use sqlx::SqlitePool;

use crate::auth::password::{validate_new_password, PasswordError, PasswordService};
use crate::clock::format_rfc3339;

#[derive(Debug, thiserror::Error)]
pub enum ResetError {
    #[error("invalid password: {0}")]
    InvalidPassword(&'static str),
    #[error("password hash error: {0}")]
    Password(#[from] PasswordError),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("admin account has not been initialized")]
    NotInitialized,
}

/// Reset the single admin password, bump auth_version and revoke every auth session.
/// API tokens and all task/settings rows are intentionally untouched.
pub async fn reset_admin_password(
    db: &SqlitePool,
    passwords: &PasswordService,
    new_password: &str,
    now: i64,
) -> Result<(), ResetError> {
    validate_new_password(new_password).map_err(ResetError::InvalidPassword)?;
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM admins WHERE id = 1")
        .fetch_optional(db)
        .await?;
    if exists.is_none() {
        return Err(ResetError::NotInitialized);
    }
    let new_hash = passwords.hash(new_password.to_string()).await?;
    let now_text = format_rfc3339(now);
    let mut tx = db.begin().await?;
    let updated = sqlx::query(
        "UPDATE admins SET password_hash = ?, auth_version = auth_version + 1 WHERE id = 1",
    )
    .bind(new_hash.as_str())
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated != 1 {
        tx.rollback().await?;
        return Err(ResetError::NotInitialized);
    }
    sqlx::query("UPDATE auth_sessions SET revoked_at = ? WHERE revoked_at IS NULL")
        .bind(now_text.as_str())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::password::Argon2Config;

    #[tokio::test]
    async fn reset_updates_hash_bumps_auth_version_and_revokes_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("reset-test.db");
        let pool = crate::db::connect_and_migrate(&db_path).await.unwrap();
        let passwords = PasswordService::new(Argon2Config::for_tests());
        let old_hash = passwords.hash("old-password".to_string()).await.unwrap();
        sqlx::query("INSERT INTO admins (id, password_hash, auth_version, created_at) VALUES (1, ?, 1, '2026-01-01T00:00:00Z')")
            .bind(old_hash.as_str())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO auth_sessions (sid, created_at, expires_at, revoked_at, last_used_at, ip) VALUES ('sid1', '2026-01-01T00:00:00Z', '2099-01-01T00:00:00Z', NULL, NULL, NULL)")
            .execute(&pool)
            .await
            .unwrap();

        reset_admin_password(&pool, &passwords, "new-password", 1_800_000_000)
            .await
            .unwrap();

        let (hash, version): (String, i64) =
            sqlx::query_as("SELECT password_hash, auth_version FROM admins WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(version, 2);
        assert!(passwords
            .verify("new-password".to_string(), hash)
            .await
            .unwrap());
        let revoked: Option<String> =
            sqlx::query_scalar("SELECT revoked_at FROM auth_sessions WHERE sid = 'sid1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(revoked.is_some());
        pool.close().await;
    }
}
