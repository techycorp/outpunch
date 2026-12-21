use std::time::Duration;

use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

/// How often run() lets Python handle pending signals (Ctrl-C's SIGINT) while it blocks.
const SIGNAL_CHECK_INTERVAL: Duration = Duration::from_millis(100);

#[pyclass(from_py_object)]
#[derive(Clone)]
struct ClientConfig {
    #[pyo3(get, set)]
    server_url: String,
    #[pyo3(get, set)]
    secret: String,
    #[pyo3(get, set)]
    service: String,
    #[pyo3(get, set)]
    forward_to: String,
    #[pyo3(get, set)]
    reconnect_delay: f64,
    #[pyo3(get, set)]
    request_timeout: f64,
    #[pyo3(get, set)]
    ping_interval: f64,
    #[pyo3(get, set)]
    idle_timeout: f64,
}

#[pymethods]
impl ClientConfig {
    #[new]
    #[pyo3(signature = (
        server_url,
        secret,
        service,
        forward_to = "http://localhost:8080".to_string(),
        reconnect_delay = 5.0,
        request_timeout = 25.0,
        ping_interval = 30.0,
        idle_timeout = 75.0,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        server_url: String,
        secret: String,
        service: String,
        forward_to: String,
        reconnect_delay: f64,
        request_timeout: f64,
        ping_interval: f64,
        idle_timeout: f64,
    ) -> Self {
        Self {
            server_url,
            secret,
            service,
            forward_to,
            reconnect_delay,
            request_timeout,
            ping_interval,
            idle_timeout,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "ClientConfig(server_url={:?}, service={:?}, forward_to={:?})",
            self.server_url, self.service, self.forward_to,
        )
    }
}

impl ClientConfig {
    fn to_rust(&self) -> Result<outpunch_client::ClientConfig, String> {
        Ok(outpunch_client::ClientConfig {
            server_url: self.server_url.clone(),
            secret: self.secret.clone(),
            service: self.service.clone(),
            forward_to: self.forward_to.clone(),
            reconnect_delay: seconds("reconnect_delay", self.reconnect_delay)?,
            request_timeout: seconds("request_timeout", self.request_timeout)?,
            ping_interval: seconds("ping_interval", self.ping_interval)?,
            idle_timeout: seconds("idle_timeout", self.idle_timeout)?,
        })
    }
}

/// `value` seconds of the setting `name`, or why no Duration holds it (NaN, infinite, negative or
/// too large).
fn seconds(name: &str, value: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(value).map_err(|e| {
        format!("{name} must be a finite, non-negative number of seconds, got {value:?}: {e}")
    })
}

/// Run the tunnel client forever, reconnecting on failure.
/// This is a blocking call that releases the GIL. Called on the main thread, it raises
/// whatever a signal handler raises (KeyboardInterrupt on Ctrl-C), once the tunnel's
/// connection is closed; in-flight forwarded requests are aborted. Raises ValueError, before
/// connecting, if a duration in `config` is NaN, infinite, negative or too large.
#[pyfunction]
fn run(py: Python<'_>, config: &ClientConfig) -> PyResult<()> {
    let rust_config = config.to_rust().map_err(PyValueError::new_err)?;
    let interval = signal_check_interval(is_main_thread(py)?);
    py.detach(|| {
        // Multi-threaded by default (TOKIO_BUILDER): https://github.com/PyO3/pyo3-async-runtimes/blob/6320af5dcb62e5b4d1556fdb5ed81fb06a4fadf0/src/tokio.rs
        let runtime = pyo3_async_runtimes::tokio::get_runtime();
        let Some(interval) = interval else {
            runtime.block_on(outpunch_client::run(&rust_config));
            return Ok(());
        };
        // The client runs on the runtime's worker threads, so a wait for the GIL in the check
        // below only delays the check. The check runs on this thread, block_on's: Python handles
        // signals only on the main thread.
        let client = runtime.spawn(async move { outpunch_client::run(&rust_config).await });
        // block_on runs the future on the calling thread: https://docs.rs/tokio/1.50.0/tokio/runtime/struct.Runtime.html#method.block_on
        runtime.block_on(until_signalled(client, interval, || {
            // Runs pending signal handlers, Err if one raises: https://docs.rs/pyo3/0.28.2/pyo3/marker/struct.Python.html#method.check_signals
            Python::attach(|py| py.check_signals())
        }))
    })
}

/// How long run() waits between signal checks, or None where it makes none: off the main thread,
/// where Python handles no signals and attaching panics once the interpreter is finalized (a
/// daemon thread at exit).
fn signal_check_interval(on_main_thread: bool) -> Option<Duration> {
    on_main_thread.then_some(SIGNAL_CHECK_INTERVAL)
}

/// Whether this is the thread Python handles signals on, the main thread:
/// https://docs.python.org/3/library/signal.html#signals-and-threads
fn is_main_thread(py: Python<'_>) -> PyResult<bool> {
    let threading = py.import("threading")?;
    let main = threading.call_method0("main_thread")?;
    Ok(main.is(&threading.call_method0("current_thread")?))
}

/// Waits for `task`, calling `check` every `interval` (the first call one interval in) on the
/// calling thread. When `check` fails, aborts `task`, waits until its future has been dropped
/// (for the client: its connection closed, its JoinSet of forwarders dropped, which aborts them
/// without waiting: https://docs.rs/tokio/1.50.0/tokio/task/struct.JoinSet.html), and returns the
/// failure.
async fn until_signalled<E>(
    mut task: JoinHandle<()>,
    interval: Duration,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            joined = &mut task => {
                if let Err(e) = joined
                    && e.is_panic()
                {
                    std::panic::resume_unwind(e.into_panic());
                }
                return Ok(());
            }
            _ = ticks.tick() => {
                if let Err(e) = check() {
                    task.abort();
                    // Returns once the aborted task's future is dropped: https://docs.rs/tokio/1.50.0/tokio/task/index.html#cancellation
                    let _ = task.await;
                    return Err(e);
                }
            }
        }
    }
}

/// Run a single connection attempt. Returns a Python awaitable; raises ValueError if a duration in
/// `config` is NaN, infinite, negative or too large.
#[pyfunction]
fn run_connection<'py>(py: Python<'py>, config: &ClientConfig) -> PyResult<Bound<'py, PyAny>> {
    let rust_config = config.to_rust().map_err(PyValueError::new_err)?;
    pyo3_async_runtimes::tokio::future_into_py(py, async move {
        outpunch_client::run_connection(&rust_config)
            .await
            .map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
        Ok(())
    })
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // The client's events go to stderr, as its lines always have, until they are routed into
    // Python's logging (docs/logging.md, Mechanism). RUST_LOG overrides the filter.
    outpunch_client::init_stderr_logging("outpunch_client=info");
    m.add_class::<ClientConfig>()?;
    m.add_function(wrap_pyfunction!(run, m)?)?;
    m.add_function(wrap_pyfunction!(run_connection, m)?)?;
    Ok(())
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
