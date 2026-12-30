//! Argon2id password hashing (only the admin password uses a slow KDF).
//! Refresh tokens are high-entropy random strings and are stored as SHA-256 only.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::rngs::OsRng;
use rand::RngCore;

pub const PASSWORD_MIN_CHARS: usize = 8;
pub const PASSWORD_MAX_CHARS: usize = 256;

/// Argon2id cost parameters. Defaults follow the OWASP Password Storage Cheat Sheet
/// recommendation (19 MiB memory, 2 iterations, 1 degree of parallelism).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2Config {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
    pub output_len: u32,
}

impl Default for Argon2Config {
    fn default() -> Self {
        Self {
            memory_kib: 19_456,
            iterations: 2,
            parallelism: 1,
            output_len: 32,
        }
    }
}

impl Argon2Config {
    /// Deliberately cheaper parameters for the test suite only.
    pub fn for_tests() -> Self {
        Self {
            memory_kib: 4_096,
            iterations: 1,
            parallelism: 1,
            output_len: 32,
        }
    }

    fn build(&self) -> Result<Argon2<'static>, String> {
        let params = Params::new(
            self.memory_kib,
            self.iterations,
            self.parallelism,
            Some(self.output_len as usize),
        )
        .map_err(|e| format!("invalid Argon2 parameters: {e}"))?;
        Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PasswordError {
    #[error("password hashing failed: {0}")]
    Hashing(String),
    #[error("password verification failed: {0}")]
    Verification(String),
    #[error("password task failed: {0}")]
    Task(String),
}

#[derive(Debug, Clone)]
pub struct PasswordService {
    config: Argon2Config,
}

impl PasswordService {
    pub fn new(config: Argon2Config) -> Self {
        Self { config }
    }

    /// Hash a password with a fresh 16-byte random salt; returns a PHC string (`$argon2id$...`).
    pub async fn hash(&self, password: String) -> Result<String, PasswordError> {
        let config = self.config;
        let joined = tokio::task::spawn_blocking(move || -> Result<String, PasswordError> {
            let argon2 = config.build().map_err(PasswordError::Hashing)?;
            let mut salt_bytes = [0u8; 16];
            OsRng.fill_bytes(&mut salt_bytes);
            let salt = SaltString::encode_b64(&salt_bytes)
                .map_err(|e| PasswordError::Hashing(e.to_string()))?;
            argon2
                .hash_password(password.as_bytes(), &salt)
                .map(|hash| hash.to_string())
                .map_err(|e| PasswordError::Hashing(e.to_string()))
        })
        .await;
        match joined {
            Ok(result) => result,
            Err(join_error) => Err(PasswordError::Task(join_error.to_string())),
        }
    }

    /// Constant-time-ish PHC verification (Argon2 output comparison is constant time).
    /// Returns `Ok(false)` for a wrong password, `Err` for a corrupt stored hash / task failure.
    pub async fn verify(
        &self,
        password: String,
        stored_hash: String,
    ) -> Result<bool, PasswordError> {
        let config = self.config;
        let joined = tokio::task::spawn_blocking(move || -> Result<bool, PasswordError> {
            let parsed = PasswordHash::new(&stored_hash).map_err(|e| {
                PasswordError::Verification(format!("stored hash is malformed: {e}"))
            })?;
            let argon2 = config.build().map_err(PasswordError::Verification)?;
            match argon2.verify_password(password.as_bytes(), &parsed) {
                Ok(()) => Ok(true),
                Err(argon2::password_hash::Error::Password) => Ok(false),
                Err(other) => Err(PasswordError::Verification(other.to_string())),
            }
        })
        .await;
        match joined {
            Ok(result) => result,
            Err(join_error) => Err(PasswordError::Task(join_error.to_string())),
        }
    }
}

/// Password policy for setup and password changes: 8..=256 characters, not all whitespace.
pub fn validate_new_password(password: &str) -> Result<(), &'static str> {
    let count = password.chars().count();
    if count == 0 {
        return Err("Password is required");
    }
    if count < PASSWORD_MIN_CHARS {
        return Err("Password must be at least 8 characters long");
    }
    if count > PASSWORD_MAX_CHARS {
        return Err("Password must be at most 256 characters long");
    }
    if password.chars().all(char::is_whitespace) {
        return Err("Password cannot consist only of whitespace");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast() -> PasswordService {
        PasswordService::new(Argon2Config::for_tests())
    }

    #[tokio::test]
    async fn hashes_with_argon2id_and_verifies() {
        let service = fast();
        let hash = service
            .hash("correct horse battery".to_string())
            .await
            .unwrap();
        assert!(
            hash.starts_with("$argon2id$"),
            "unexpected PHC string: {hash}"
        );
        assert_ne!(hash, "correct horse battery");
        assert!(service
            .verify("correct horse battery".to_string(), hash.clone())
            .await
            .unwrap());
        assert!(!service
            .verify("wrong password".to_string(), hash.clone())
            .await
            .unwrap());
        // A fresh salt produces a different hash for the same password.
        let second = service
            .hash("correct horse battery".to_string())
            .await
            .unwrap();
        assert_ne!(hash, second);
        assert!(service
            .verify("correct horse battery".to_string(), second)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn malformed_hash_is_an_error_not_a_match() {
        let service = fast();
        assert!(service
            .verify("x".to_string(), "not-a-phc-string".to_string())
            .await
            .is_err());
    }

    #[test]
    fn password_policy_boundaries() {
        assert!(validate_new_password("").is_err());
        assert!(validate_new_password("short").is_err());
        assert!(validate_new_password("1234567").is_err());
        assert!(validate_new_password("12345678").is_ok());
        assert!(validate_new_password("        ").is_err());
        assert!(validate_new_password("密码密码密码密码").is_ok());
        assert!(validate_new_password(&"a".repeat(256)).is_ok());
        assert!(validate_new_password(&"a".repeat(257)).is_err());
    }
}
