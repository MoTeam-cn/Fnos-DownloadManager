//! In-process fake aria2 JSON-RPC server for integration tests.
//! It enforces the internal `rpc-secret` on every call (proving the gateway injects its own
//! secret), keeps a tiny task list, and records every call for assertions.
//!
//! `state` owns the shared task state and listener; `rpc` parses and dispatches JSON-RPC
//! requests, delegating task-creating methods to `add` and lifecycle methods to `control`.

mod add;
mod control;
mod rpc;
mod state;

pub use state::{FakeAria2, FakeState, INTERNAL_SECRET};
