//! `/jsonrpc` — aria2-compatible JSON-RPC gateway with MoDL RPC-token auth.
//!
//! - accepts `text/plain` (PikPakWeb simple request) and `application/json`; CORS only here.
//! - token via `params[0] = "token:<mdl_...>"` or `Authorization: Bearer <mdl_...>`;
//!   anonymous callers may only call `aria2.getVersion`.
//! - scope map per docs/design-v0.3.md §5.2; `system.multicall` authorizes each subcall.
//! - shutdown/forceShutdown/rpc-* internals are never exposed; getOption/getGlobalOption are
//!   scrubbed through a whitelist; add/change dir must stay inside token.allowed_dirs.
//! - JSON-RPC errors are returned in the body with HTTP 200 so PikPakWeb can read
//!   `payload.error` (it treats non-2xx as a generic HTTP failure).

mod add;
mod audit;
mod error;
mod execute;
mod http;
mod multicall;
mod options;
mod policy;
mod single;

pub use http::{rpc_options, rpc_post};
