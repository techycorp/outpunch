use std::time::Duration;

use super::server_config;

#[test]
fn server_config_converts_the_durations() {
    let config = server_config("s".into(), 2.5, Some(10), Some(40.0)).unwrap();
    assert_eq!(config.timeout, Duration::from_millis(2500));
    assert_eq!(config.client_idle_timeout, Duration::from_secs(40));
    assert_eq!(config.max_body_size, 10);
}

#[test]
fn server_config_rejects_a_timeout_no_duration_holds() {
    for value in [f64::NAN, f64::INFINITY, -1.0, f64::MAX] {
        let error = server_config("s".into(), value, None, None)
            .expect_err(&format!("accepted timeout {value}"));
        assert!(error.starts_with("timeout "), "{error}");
    }
}

#[test]
fn server_config_rejects_a_client_idle_timeout_no_duration_holds() {
    for value in [f64::NAN, f64::INFINITY, -1.0, f64::MAX] {
        let error = server_config("s".into(), 5.0, None, Some(value))
            .expect_err(&format!("accepted client_idle_timeout {value}"));
        assert!(error.contains("client_idle_timeout"), "{error}");
    }
}
