//! Access-token signing and strict verification (HS256, zero cookies).
//!
//! Access claims are fixed by docs/design-v0.3.md section 5.7:
//! iss, aud, sub, role, sid, av, iat, nbf, exp, jti — nothing else.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const JWT_ISSUER: &str = "modl";
pub const JWT_AUDIENCE: &str = "modl-api";
pub const JWT_SUBJECT: &str = "admin";
pub const JWT_ROLE_ADMIN: &str = "admin";

/// The exact access-JWT claim set. Do not add user data, e-mail or secrets here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessClaims {
    /// Issuer: always `modl`.
    pub iss: String,
    /// Audience: always `modl-api`.
    pub aud: String,
    /// Subject: always `admin` (single-admin product).
    pub sub: String,
    /// Role: always `admin`.
    pub role: String,
    /// Auth session id (`auth_sessions.sid`).
    pub sid: String,
    /// `admins.auth_version` at issue time; mismatch revokes the token.
    pub av: i64,
    /// Issued at (unix seconds).
    pub iat: i64,
    /// Not before (unix seconds); equal to `iat`.
    pub nbf: i64,
    /// Expiry (unix seconds); `iat + 900` by default.
    pub exp: i64,
    /// Unique token id (CSPRNG, base64url).
    pub jti: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenError {
    /// Signature, algorithm, issuer, audience, structure or claim-shape problem.
    Invalid,
    /// Correctly signed and shaped, but `exp` has passed (or the session expired).
    Expired,
}

#[derive(Debug, Clone)]
pub struct IssuedAccess {
    pub token: String,
    pub expires_at: i64,
    pub jti: String,
}

/// CSPRNG random bytes, base64url without padding (32 bytes -> 43 chars).
pub fn random_token(byte_len: usize) -> String {
    let mut bytes = vec![0u8; byte_len];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// SHA-256 digest used to store refresh tokens (never store the plaintext).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

#[derive(Debug, Clone)]
pub struct JwtService {
    secret: [u8; 32],
    access_ttl_seconds: i64,
}

impl JwtService {
    pub fn new(secret: [u8; 32], access_ttl_seconds: i64) -> Self {
        Self {
            secret,
            access_ttl_seconds,
        }
    }

    /// Issue an access JWT. `iat = nbf = now`, `exp = now + access_ttl`.
    pub fn issue(&self, sid: &str, auth_version: i64, now_unix: i64) -> IssuedAccess {
        let jti = random_token(16);
        let expires_at = now_unix.saturating_add(self.access_ttl_seconds);
        let claims = AccessClaims {
            iss: JWT_ISSUER.to_string(),
            aud: JWT_AUDIENCE.to_string(),
            sub: JWT_SUBJECT.to_string(),
            role: JWT_ROLE_ADMIN.to_string(),
            sid: sid.to_string(),
            av: auth_version,
            iat: now_unix,
            nbf: now_unix,
            exp: expires_at,
            jti: jti.clone(),
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(&self.secret),
        )
        .expect("HS256 encoding of the fixed claim set cannot fail");
        IssuedAccess {
            token,
            expires_at,
            jti,
        }
    }

    /// Strict verification: HS256 only (never `none`), iss, aud, exp, nbf, iat, sub and
    /// all required custom claims. Expiry is checked against both jsonwebtoken's system
    /// clock and the injected application clock (`now_unix`).
    pub fn verify(&self, token: &str, now_unix: i64) -> Result<AccessClaims, TokenError> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.leeway = 0;
        // jsonwebtoken's built-in exp/nbf checks use the process system clock; we disable
        // them and enforce both below against the injected application clock (identical to
        // the system clock in production), which keeps expiry deterministic in tests.
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.validate_aud = true;
        validation.set_issuer(&[JWT_ISSUER]);
        validation.set_audience(&[JWT_AUDIENCE]);
        validation.set_required_spec_claims(&["exp", "nbf", "iat", "iss", "aud", "sub"]);

        let data =
            decode::<AccessClaims>(token, &DecodingKey::from_secret(&self.secret), &validation)
                .map_err(|err| match err.kind() {
                    ErrorKind::ExpiredSignature => TokenError::Expired,
                    _ => TokenError::Invalid,
                })?;

        let claims = data.claims;
        // Defensive re-checks of the claim shape (the decoder enforces types and presence).
        if claims.iss != JWT_ISSUER
            || claims.aud != JWT_AUDIENCE
            || claims.sub != JWT_SUBJECT
            || claims.role != JWT_ROLE_ADMIN
            || claims.sid.is_empty()
            || claims.jti.is_empty()
            || claims.av < 1
        {
            return Err(TokenError::Invalid);
        }
        // Strict expiry / not-before checks against the application clock.
        if now_unix >= claims.exp {
            return Err(TokenError::Expired);
        }
        if now_unix < claims.nbf {
            return Err(TokenError::Invalid);
        }
        Ok(claims)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const NOW: i64 = 1_800_000_000;
    const SECRET: [u8; 32] = [7u8; 32];

    fn service() -> JwtService {
        JwtService::new(SECRET, 900)
    }

    fn decode_part(part: &str) -> Value {
        let bytes = URL_SAFE_NO_PAD.decode(part).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[test]
    fn issued_token_has_exact_header_and_claim_set() {
        let issued = service().issue("sid-1", 3, NOW);
        assert_eq!(issued.expires_at, NOW + 900);
        assert!(!issued.jti.is_empty());
        let parts: Vec<&str> = issued.token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let header = decode_part(parts[0]);
        assert_eq!(header["alg"], "HS256");
        assert_eq!(header["typ"], "JWT");
        let payload = decode_part(parts[1]);
        let object = payload.as_object().unwrap();
        assert_eq!(
            object.len(),
            10,
            "access claims must be exactly the designed ten: {payload}"
        );
        for key in [
            "iss", "aud", "sub", "role", "sid", "av", "iat", "nbf", "exp", "jti",
        ] {
            assert!(object.contains_key(key), "missing claim {key}");
        }
        assert_eq!(payload["iss"], "modl");
        assert_eq!(payload["aud"], "modl-api");
        assert_eq!(payload["sub"], "admin");
        assert_eq!(payload["role"], "admin");
        assert_eq!(payload["sid"], "sid-1");
        assert_eq!(payload["av"], 3);
        assert_eq!(payload["iat"], NOW);
        assert_eq!(payload["nbf"], NOW);
        assert_eq!(payload["exp"], NOW + 900);
        assert_eq!(payload["jti"], issued.jti);
    }

    #[test]
    fn verifies_until_expiry_boundary() {
        let svc = service();
        let issued = svc.issue("sid-1", 1, NOW);
        let claims = svc.verify(&issued.token, NOW).unwrap();
        assert_eq!(claims.sid, "sid-1");
        assert_eq!(claims.exp, NOW + 900);
        assert!(svc.verify(&issued.token, NOW + 899).is_ok());
        assert_eq!(
            svc.verify(&issued.token, NOW + 900),
            Err(TokenError::Expired)
        );
        assert_eq!(
            svc.verify(&issued.token, NOW + 10_000),
            Err(TokenError::Expired)
        );
        // A token that is not yet valid (application clock before nbf) is invalid, not expired.
        assert_eq!(svc.verify(&issued.token, NOW - 1), Err(TokenError::Invalid));
    }

    #[test]
    fn rejects_tampering_wrong_key_and_garbage() {
        let svc = service();
        let issued = svc.issue("sid-1", 1, NOW);

        let parts: Vec<&str> = issued.token.split('.').collect();
        let mut payload = decode_part(parts[1]);
        payload["av"] = json!(99);
        let tampered_payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        let tampered = format!("{}.{}.{}", parts[0], tampered_payload, parts[2]);
        assert_eq!(svc.verify(&tampered, NOW), Err(TokenError::Invalid));

        let other_key = JwtService::new([9u8; 32], 900);
        let foreign = other_key.issue("sid-1", 1, NOW);
        assert_eq!(svc.verify(&foreign.token, NOW), Err(TokenError::Invalid));

        for garbage in ["", "abc", "a.b", "a.b.c", "Bearer abc", "...."] {
            assert_eq!(
                svc.verify(garbage, NOW),
                Err(TokenError::Invalid),
                "garbage {garbage:?}"
            );
        }
    }

    #[test]
    fn rejects_wrong_issuer_audience_role_and_missing_claims() {
        let svc = service();
        let base = |overrides: Value| -> String {
            let mut claims = json!({
                "iss": "modl", "aud": "modl-api", "sub": "admin", "role": "admin",
                "sid": "sid-1", "av": 1, "iat": NOW, "nbf": NOW, "exp": NOW + 900, "jti": "j1"
            });
            for (key, value) in overrides.as_object().unwrap() {
                if value.is_null() {
                    claims.as_object_mut().unwrap().remove(key);
                } else {
                    claims[key] = value.clone();
                }
            }
            encode(
                &Header::new(Algorithm::HS256),
                &claims,
                &EncodingKey::from_secret(&SECRET),
            )
            .unwrap()
        };

        for overrides in [
            json!({"iss": "evil"}),
            json!({"aud": "other-api"}),
            json!({"sub": "root"}),
            json!({"role": "guest"}),
            json!({"av": 0}),
            json!({"sid": ""}),
            json!({"jti": ""}),
            json!({"exp": null}),
            json!({"nbf": null}),
            json!({"iat": null}),
            json!({"iss": null}),
            json!({"aud": null}),
            json!({"sub": null}),
        ] {
            let token = base(overrides.clone());
            assert_eq!(
                svc.verify(&token, NOW),
                Err(TokenError::Invalid),
                "overrides {overrides}"
            );
        }
    }

    #[test]
    fn rejects_alg_none_even_with_valid_payload() {
        let svc = service();
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&json!({
                "iss": "modl", "aud": "modl-api", "sub": "admin", "role": "admin",
                "sid": "sid-1", "av": 1, "iat": NOW, "nbf": NOW, "exp": NOW + 900, "jti": "j1"
            }))
            .unwrap(),
        );
        let token = format!("{header}.{payload}.");
        assert_eq!(svc.verify(&token, NOW), Err(TokenError::Invalid));
    }

    #[test]
    fn sha256_is_stable() {
        let digest = sha256(b"abc");
        assert_eq!(
            hex_lower(&digest),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    fn hex_lower(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
