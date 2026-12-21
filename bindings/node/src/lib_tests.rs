// Rust-side tests are minimal — the real tests are in JS (tests/integration/spike.test.ts).

use std::time::Duration;

#[test]
fn server_config_defaults() {
    let server = super::OutpunchServer::new(super::ServerConfig {
        secret: "test".to_string(),
        timeout_ms: None,
        max_body_size: None,
        client_idle_timeout_ms: None,
    });
    assert_eq!(server.inner.request_timeout(), Duration::from_millis(25000));
    assert_eq!(server.inner.max_body_size(), 10 * 1024 * 1024);
}
