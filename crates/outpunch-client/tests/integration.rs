//! The client's integration tests. Cargo discovers only `tests/*.rs`, so each file under
//! `tests/integration/` is pulled in here, except `tls_system_roots.rs` (`integration_env.rs`).

#[path = "integration/tls.rs"]
mod tls;
