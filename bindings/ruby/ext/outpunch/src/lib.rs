use std::sync::Mutex;
use std::time::Duration;

use magnus::{Error, Ruby, function, method, prelude::*, wrap};

mod gvl;
mod logging;
mod server;

struct ClientConfigInner {
    server_url: String,
    secret: String,
    service: String,
    forward_to: String,
    reconnect_delay: f64,
    request_timeout: f64,
    ping_interval: f64,
    idle_timeout: f64,
}

#[wrap(class = "Outpunch::ClientConfig", free_immediately, size)]
pub struct ClientConfig(Mutex<ClientConfigInner>);

impl ClientConfig {
    fn new(
        server_url: String,
        secret: String,
        service: String,
        forward_to: Option<String>,
        reconnect_delay: Option<f64>,
        request_timeout: Option<f64>,
    ) -> Self {
        let defaults = outpunch_client::ClientConfig::default();
        Self(Mutex::new(ClientConfigInner {
            server_url,
            secret,
            service,
            forward_to: forward_to.unwrap_or(defaults.forward_to),
            reconnect_delay: reconnect_delay.unwrap_or(defaults.reconnect_delay.as_secs_f64()),
            request_timeout: request_timeout.unwrap_or(defaults.request_timeout.as_secs_f64()),
            ping_interval: defaults.ping_interval.as_secs_f64(),
            idle_timeout: defaults.idle_timeout.as_secs_f64(),
        }))
    }

    fn to_rust(&self) -> Result<outpunch_client::ClientConfig, String> {
        let inner = self.0.lock().unwrap();
        Ok(outpunch_client::ClientConfig {
            server_url: inner.server_url.clone(),
            secret: inner.secret.clone(),
            service: inner.service.clone(),
            forward_to: inner.forward_to.clone(),
            reconnect_delay: seconds("reconnect_delay", inner.reconnect_delay)?,
            request_timeout: seconds("request_timeout", inner.request_timeout)?,
            ping_interval: seconds("ping_interval", inner.ping_interval)?,
            idle_timeout: seconds("idle_timeout", inner.idle_timeout)?,
        })
    }

    fn server_url(&self) -> String {
        self.0.lock().unwrap().server_url.clone()
    }

    fn set_server_url(&self, v: String) {
        self.0.lock().unwrap().server_url = v;
    }

    fn secret(&self) -> String {
        self.0.lock().unwrap().secret.clone()
    }

    fn set_secret(&self, v: String) {
        self.0.lock().unwrap().secret = v;
    }

    fn service(&self) -> String {
        self.0.lock().unwrap().service.clone()
    }

    fn set_service(&self, v: String) {
        self.0.lock().unwrap().service = v;
    }

    fn forward_to(&self) -> String {
        self.0.lock().unwrap().forward_to.clone()
    }

    fn set_forward_to(&self, v: String) {
        self.0.lock().unwrap().forward_to = v;
    }

    fn reconnect_delay(&self) -> f64 {
        self.0.lock().unwrap().reconnect_delay
    }

    fn set_reconnect_delay(&self, v: f64) {
        self.0.lock().unwrap().reconnect_delay = v;
    }

    fn ping_interval(&self) -> f64 {
        self.0.lock().unwrap().ping_interval
    }

    fn set_ping_interval(&self, v: f64) {
        self.0.lock().unwrap().ping_interval = v;
    }

    fn idle_timeout(&self) -> f64 {
        self.0.lock().unwrap().idle_timeout
    }

    fn set_idle_timeout(&self, v: f64) {
        self.0.lock().unwrap().idle_timeout = v;
    }

    fn request_timeout(&self) -> f64 {
        self.0.lock().unwrap().request_timeout
    }

    fn set_request_timeout(&self, v: f64) {
        self.0.lock().unwrap().request_timeout = v;
    }

    fn inspect(&self) -> String {
        let inner = self.0.lock().unwrap();
        format!(
            "#<Outpunch::ClientConfig server_url={:?} service={:?} forward_to={:?}>",
            inner.server_url, inner.service, inner.forward_to
        )
    }
}

/// Drives `future` to completion with the GVL released, so other Ruby threads run meanwhile.
/// An interrupt that raises (Thread#raise, Thread#kill, Timeout, Ctrl-C) drops the future and
/// raises; one that raises nothing (VM timer, Thread#wakeup) resumes the same future.
fn block_on_without_gvl<T>(
    ruby: &Ruby,
    future: impl std::future::Future<Output = T>,
) -> Result<T, Error> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut future = Box::pin(future);
    let result = loop {
        match gvl::without_gvl(ruby, |cancel| {
            runtime.block_on(async {
                tokio::select! {
                    output = &mut future => Some(output),
                    _ = cancel.notified() => None,
                }
            })
        }) {
            Ok(Some(output)) => break Ok(output),
            Ok(None) => {}
            Err(error) => break Err(error),
        }
    };
    // The GVL is held again here, so don't wait for blocking-pool work still running, such as a
    // DNS lookup on a slow resolver: dropping the runtime would.
    drop(future);
    runtime.shutdown_background();
    result
}

/// `value` seconds of the setting `name`, or why no Duration holds it (NaN, infinite, negative or
/// too large).
fn seconds(name: &str, value: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(value).map_err(|e| {
        format!("{name} must be a finite, non-negative number of seconds, got {value:?}: {e}")
    })
}

/// The client's config, or an ArgumentError naming the setting no Duration holds.
fn rust_config(ruby: &Ruby, config: &ClientConfig) -> Result<outpunch_client::ClientConfig, Error> {
    config
        .to_rust()
        .map_err(|message| Error::new(ruby.exception_arg_error(), message))
}

fn run(ruby: &Ruby, config: &ClientConfig) -> Result<(), Error> {
    let rust_config = rust_config(ruby, config)?;
    block_on_without_gvl(ruby, outpunch_client::run(&rust_config))
}

fn run_connection(ruby: &Ruby, config: &ClientConfig) -> Result<(), Error> {
    let rust_config = rust_config(ruby, config)?;
    block_on_without_gvl(ruby, outpunch_client::run_connection(&rust_config))?.map_err(
        |e: Box<dyn std::error::Error + Send + Sync>| {
            Error::new(ruby.exception_runtime_error(), e.to_string())
        },
    )
}

#[magnus::init]
fn init(ruby: &Ruby) -> Result<(), Error> {
    logging::install();
    let module = ruby.define_module("Outpunch")?;
    logging::init(ruby, &module)?;

    let config_class = module.define_class("ClientConfig", ruby.class_object())?;
    config_class.define_singleton_method("new", function!(ClientConfig::new, 6))?;
    config_class.define_method("server_url", method!(ClientConfig::server_url, 0))?;
    config_class.define_method("server_url=", method!(ClientConfig::set_server_url, 1))?;
    config_class.define_method("secret", method!(ClientConfig::secret, 0))?;
    config_class.define_method("secret=", method!(ClientConfig::set_secret, 1))?;
    config_class.define_method("service", method!(ClientConfig::service, 0))?;
    config_class.define_method("service=", method!(ClientConfig::set_service, 1))?;
    config_class.define_method("forward_to", method!(ClientConfig::forward_to, 0))?;
    config_class.define_method("forward_to=", method!(ClientConfig::set_forward_to, 1))?;
    config_class.define_method("reconnect_delay", method!(ClientConfig::reconnect_delay, 0))?;
    config_class.define_method(
        "reconnect_delay=",
        method!(ClientConfig::set_reconnect_delay, 1),
    )?;
    config_class.define_method("request_timeout", method!(ClientConfig::request_timeout, 0))?;
    config_class.define_method(
        "request_timeout=",
        method!(ClientConfig::set_request_timeout, 1),
    )?;
    config_class.define_method("ping_interval", method!(ClientConfig::ping_interval, 0))?;
    config_class.define_method(
        "ping_interval=",
        method!(ClientConfig::set_ping_interval, 1),
    )?;
    config_class.define_method("idle_timeout", method!(ClientConfig::idle_timeout, 0))?;
    config_class.define_method("idle_timeout=", method!(ClientConfig::set_idle_timeout, 1))?;
    config_class.define_method("inspect", method!(ClientConfig::inspect, 0))?;
    config_class.define_method("to_s", method!(ClientConfig::inspect, 0))?;

    module.define_module_function("run", function!(run, 1))?;
    module.define_module_function("run_connection", function!(run_connection, 1))?;

    server::init(ruby, &module)?;

    Ok(())
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
