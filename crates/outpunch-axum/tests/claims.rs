//! The claims about outside systems the axum adapter relies on (docs/testing.md). Cargo discovers
//! only `tests/*.rs`, so each file under `tests/claims/` is pulled in here. nmax is a Unix-only
//! dev dependency: on Windows this target compiles to nothing.
#![cfg(unix)]

#[path = "claims/claim_axum.rs"]
mod claim_axum;
