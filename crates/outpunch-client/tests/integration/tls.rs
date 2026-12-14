#[allow(dead_code)]
#[path = "support/tls_server.rs"]
mod tls_server;

use outpunch_client::{ClientConfig, run_connection};
use tokio_rustls::rustls::version::TLS12;

async fn connection_error(url: String) -> String {
    let config = ClientConfig {
        server_url: url,
        ..ClientConfig::default()
    };
    run_connection(&config).await.unwrap_err().to_string()
}

#[tokio::test]
async fn rustls_rejects_a_certificate_outside_the_trust_store() {
    let server = tls_server::spawn().await;

    let error = connection_error(server.url).await;

    assert!(
        error.contains("invalid peer certificate"),
        "expected a rustls certificate error, got: {error}"
    );
}

/// In TLS 1.2 the server sends its certificate only after both sides agree on the version, so a
/// certificate error shows the client accepted TLS 1.2; a client without it gets a version alert.
/// The certificate chains to a CA outside the trust store, so this runs on every OS.
#[tokio::test]
async fn client_agrees_on_tls_1_2_with_a_server_that_speaks_nothing_newer() {
    let server = tls_server::spawn_with_versions(&[&TLS12]).await;

    let error = connection_error(server.url).await;

    assert!(
        error.contains("invalid peer certificate"),
        "expected TLS 1.2 to be agreed and the certificate check to run, got: {error}"
    );
}
