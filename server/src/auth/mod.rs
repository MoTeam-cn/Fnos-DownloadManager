//! Admin authentication endpoints and token lifecycle.
//!
//! Zero cookies: login/refresh return tokens only in the JSON body; access tokens go in
//! `Authorization: Bearer`, refresh tokens go only to `POST /api/auth/refresh`.

pub mod jwt;
pub mod limiter;
pub mod middleware;
pub mod password;
pub mod reset;
pub mod signature;
pub mod signer_script;

mod handlers;

pub use self::handlers::{
    change_password, login, logout, logout_all, me, refresh, ChangePasswordRequest, LoginRequest,
    MeResponse, RefreshRequest, TokenResponse,
};
