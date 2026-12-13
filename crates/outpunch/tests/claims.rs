//! The claims about outside systems the core relies on (docs/testing.md). Cargo discovers only
//! `tests/*.rs`, so each file under `tests/claims/` is pulled in here. nmax is a Unix-only dev
//! dependency: on Windows this target compiles to nothing.
#![cfg(unix)]

#[path = "claims/claim_tokio.rs"]
mod claim_tokio;
