//! The core's integration tests. Cargo discovers only `tests/*.rs`, so each file under
//! `tests/integration/` is pulled in here.

#[path = "integration/tokio_sync.rs"]
mod tokio_sync;
