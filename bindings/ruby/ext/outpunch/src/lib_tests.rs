use std::time::Duration;

use super::{ClientConfig, seconds};

fn default_config() -> ClientConfig {
    ClientConfig::new(
        "wss://example.com/ws".into(),
        "secret".into(),
        "my-service".into(),
        None,
        None,
        None,
    )
}

/// Seconds no Duration holds: NaN, infinite, negative, too large.
const BAD_SECONDS: [f64; 5] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, f64::MAX];

#[test]
fn seconds_rejects_values_no_duration_holds() {
    for value in BAD_SECONDS {
        let error = seconds("ping_interval", value).expect_err(&format!("accepted {value}"));
        assert!(error.contains("ping_interval"), "{error}");
    }
}

#[test]
fn seconds_converts_finite_non_negative_values() {
    assert_eq!(seconds("x", 0.0), Ok(Duration::ZERO));
    assert_eq!(seconds("x", 2.5), Ok(Duration::from_millis(2500)));
}

#[test]
fn to_rust_rejects_a_bad_value_in_each_duration_field_and_keeps_the_config_usable() {
    type SetField = fn(&ClientConfig, f64);
    let fields: [(&str, SetField); 4] = [
        ("reconnect_delay", ClientConfig::set_reconnect_delay),
        ("request_timeout", ClientConfig::set_request_timeout),
        ("ping_interval", ClientConfig::set_ping_interval),
        ("idle_timeout", ClientConfig::set_idle_timeout),
    ];
    for (name, set) in fields {
        let config = default_config();
        set(&config, f64::NAN);
        let error = config.to_rust().expect_err(&format!("accepted NaN {name}"));
        assert!(error.contains(name), "{error}");
        set(&config, 1.0);
        assert!(
            config.to_rust().is_ok(),
            "{name}: config unusable after the error"
        );
    }
}

#[test]
fn client_config_defaults() {
    let config = default_config();
    let rust = config.to_rust().unwrap();
    assert_eq!(rust.forward_to, "http://localhost:8080");
    assert_eq!(rust.reconnect_delay.as_secs_f64(), 5.0);
    assert_eq!(rust.request_timeout.as_secs_f64(), 25.0);
    assert_eq!(rust.ping_interval.as_secs_f64(), 30.0);
    assert_eq!(rust.idle_timeout.as_secs_f64(), 75.0);
}

#[test]
fn client_config_custom_values() {
    let config = ClientConfig::new(
        "wss://example.com/ws".into(),
        "mysecret".into(),
        "my-service".into(),
        Some("http://localhost:8081".into()),
        Some(10.0),
        Some(30.0),
    );
    let rust = config.to_rust().unwrap();
    assert_eq!(rust.server_url, "wss://example.com/ws");
    assert_eq!(rust.secret, "mysecret");
    assert_eq!(rust.service, "my-service");
    assert_eq!(rust.forward_to, "http://localhost:8081");
    assert_eq!(rust.reconnect_delay.as_secs_f64(), 10.0);
    assert_eq!(rust.request_timeout.as_secs_f64(), 30.0);
}
