//! An integration test that changes the process environment, so it is alone in its binary
//! rather than in `integration.rs`.

#[path = "integration/tls_system_roots.rs"]
mod tls_system_roots;
