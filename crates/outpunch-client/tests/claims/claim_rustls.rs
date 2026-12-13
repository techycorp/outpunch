//! Facts about real TLS endpoints, reached through the client's own connection path.
//! badssl.com serves one deliberate TLS condition per host and speaks no WebSocket, so a
//! successful TLS handshake surfaces as an HTTP-level upgrade failure.
//!
//! Run with: cargo test -p outpunch-client --test claims claim_rustls -- --ignored

use outpunch_client::{ClientConfig, ConnectionError, run_connection};

/// The underlying error of a failed connect, without the client's own "could not connect" prefix.
async fn connection_error(url: &str) -> String {
    let config = ClientConfig {
        server_url: url.to_string(),
        ..ClientConfig::default()
    };
    let error = run_connection(&config).await.unwrap_err();
    match error.downcast_ref::<ConnectionError>() {
        Some(ConnectionError::Connect(cause)) => cause.clone(),
        _ => panic!("expected a connect failure, got: {error}"),
    }
}

fn assert_tls_handshake_passed(error: &str) {
    assert!(
        error.starts_with("HTTP error"),
        "expected TLS to pass and the WebSocket upgrade to fail, got: {error}"
    );
}

fn assert_certificate_rejected(error: &str) {
    assert!(
        error.contains("invalid peer certificate"),
        "expected a certificate rejection, got: {error}"
    );
}

fn assert_tls_refused(error: &str) {
    assert!(
        error.contains("received fatal alert"),
        "expected the handshake to end in a TLS alert, got: {error}"
    );
}

// Claim:    a public CA chain validates through system roots
// Fails if: the platform verifier did not load the system roots or rejected the chain: the connect
//           fails with "invalid peer certificate" or a TLS alert, not at the HTTP upgrade
/// Production wss:// connections depend on public CA chains validating through system roots.
#[tokio::test]
#[ignore = "vendor test: needs network access to badssl.com"]
async fn rustls_must_accept_a_public_ca_chain_through_system_roots() {
    assert_tls_handshake_passed(&connection_error("wss://sha256.badssl.com/").await);
}

// Claim:    an expired certificate fails the handshake as an invalid peer certificate
// Fails if: rustls accepted it (the error would be an HTTP-level
//           upgrade failure), or the connect failed before or after the certificate check (DNS,
//           a TLS alert); neither error contains "invalid peer certificate"
// Control:  rustls_must_accept_a_public_ca_chain_through_system_roots: the same path to a
//           badssl.com host with a valid chain gets through TLS
/// The client must not tunnel traffic to a server with a lapsed certificate.
#[tokio::test]
#[ignore = "vendor test: needs network access to badssl.com"]
async fn rustls_must_reject_an_expired_certificate() {
    assert_certificate_rejected(&connection_error("wss://expired.badssl.com/").await);
}

// Claim:    a certificate for another host fails the handshake as an invalid peer certificate
// Fails if: rustls accepted it (the error would be an HTTP-level
//           upgrade failure), or the connect failed before or after the certificate check (DNS,
//           a TLS alert); neither error contains "invalid peer certificate"
// Control:  rustls_must_accept_a_public_ca_chain_through_system_roots: the same path to a
//           badssl.com host with a valid chain gets through TLS
/// The client must not tunnel traffic to a host the certificate does not name.
#[tokio::test]
#[ignore = "vendor test: needs network access to badssl.com"]
async fn rustls_must_reject_a_certificate_for_another_host() {
    assert_certificate_rejected(&connection_error("wss://wrong.host.badssl.com/").await);
}

// Claim:    a certificate from an untrusted root fails the handshake as an invalid peer certificate
// Status:   not evidence: downgraded to an assumption in the 2026-12-07 claim triage (vendor-claims.toml)
// Fails if: rustls accepted it (the error would be an HTTP-level
//           upgrade failure), or the connect failed before or after the certificate check (DNS,
//           a TLS alert); neither error contains "invalid peer certificate"
// Control:  rustls_must_accept_a_public_ca_chain_through_system_roots: the same path to a
//           badssl.com host with a valid chain gets through TLS
/// tests/integration/fakes/tls_server.rs relies on an unknown issuer failing as a certificate error.
#[tokio::test]
#[ignore = "vendor test: needs network access to badssl.com"]
async fn rustls_must_reject_an_untrusted_root() {
    assert_certificate_rejected(&connection_error("wss://untrusted-root.badssl.com/").await);
}

// Claim:    a self-signed certificate fails the handshake as an invalid peer certificate
// Status:   not evidence: downgraded to an assumption in the 2026-12-07 claim triage (vendor-claims.toml)
// Fails if: rustls accepted it (the error would be an HTTP-level
//           upgrade failure), or the connect failed before or after the certificate check (DNS,
//           a TLS alert); neither error contains "invalid peer certificate"
// Control:  rustls_must_accept_a_public_ca_chain_through_system_roots: the same path to a
//           badssl.com host with a valid chain gets through TLS
/// The Ruby gems' smoke test (bindings/ruby/scripts/connect-check.rb) expects a self-signed leaf to
/// fail as a certificate error.
#[tokio::test]
#[ignore = "vendor test: needs network access to badssl.com"]
async fn rustls_must_reject_a_self_signed_certificate() {
    assert_certificate_rejected(&connection_error("wss://self-signed.badssl.com/").await);
}

// Claim:    a TLS 1.2 only server is accepted
// Status:   not evidence: rewrite pending; an assumption meanwhile (vendor-claims.toml, 2026-12-07 claim triage)
// Fails if: rustls refused TLS 1.2: the connect ends in a TLS alert, not at the HTTP upgrade
/// Servers that have not moved to TLS 1.3 must stay reachable.
#[tokio::test]
#[ignore = "vendor test: needs network access to badssl.com"]
async fn rustls_must_accept_a_tls_1_2_only_server() {
    assert_tls_handshake_passed(&connection_error("wss://tls-v1-2.badssl.com:1012/").await);
}

// Claim:    a TLS 1.0 only server ends the handshake with a TLS alert
// Status:   not evidence: downgraded to an assumption in the 2026-12-07 claim triage (vendor-claims.toml)
// Fails if: rustls negotiated TLS 1.0 (the error would be an HTTP-level upgrade failure), or the
//           connect failed some other way (DNS, a certificate error); neither is a TLS alert
// Control:  rustls_must_accept_a_tls_1_2_only_server: the same badssl.com server family on another
//           port gets through TLS
/// AGENTS.md states TLS 1.0 endpoints are unsupported.
#[tokio::test]
#[ignore = "vendor test: needs network access to badssl.com"]
async fn rustls_must_refuse_a_tls_1_0_only_server() {
    assert_tls_refused(&connection_error("wss://tls-v1-0.badssl.com:1010/").await);
}

// Claim:    a TLS 1.1 only server ends the handshake with a TLS alert
// Status:   not evidence: downgraded to an assumption in the 2026-12-07 claim triage (vendor-claims.toml)
// Fails if: rustls negotiated TLS 1.1 (the error would be an HTTP-level upgrade failure), or the
//           connect failed some other way (DNS, a certificate error); neither is a TLS alert
// Control:  rustls_must_accept_a_tls_1_2_only_server: the same badssl.com server family on another
//           port gets through TLS
/// AGENTS.md states TLS 1.1 endpoints are unsupported.
#[tokio::test]
#[ignore = "vendor test: needs network access to badssl.com"]
async fn rustls_must_refuse_a_tls_1_1_only_server() {
    assert_tls_refused(&connection_error("wss://tls-v1-1.badssl.com:1011/").await);
}
