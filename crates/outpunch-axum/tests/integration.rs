//! The adapter's integration tests. Cargo discovers only `tests/*.rs`, so each file under
//! `tests/integration/` is pulled in here.

#[path = "integration/pings.rs"]
mod pings;
#[path = "integration/router.rs"]
mod router;
