//! Shared integration-test support for the MoDL server tests.
//!
//! This module is declaration-only: implementations live in the submodules below and the
//! original public surface is re-exported here so existing `common::...` paths keep working.

#![allow(dead_code, unused_imports)]

mod app;
mod request;
mod response;
mod token_claims;

pub mod fake_aria2;
pub mod s1;

pub use app::{now_unix, TestApp, NEW_PASSWORD, PASSWORD};
pub use request::ReqBuilder;
pub use response::TestResponse;
pub use token_claims::{claim_set, decode_jwt_part, sign_claims};

pub(crate) use response::split_envelope;
