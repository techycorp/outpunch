use std::collections::HashMap;
use std::panic;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use magnus::scan_args::scan_args;
use magnus::{
    Error, ExceptionClass, RArray, RHash, RModule, RString, Ruby, Value, prelude::*, wrap,
};
use outpunch_core::protocol::{HeaderPair, IncomingRequest, TunnelResponse, encode_body};
use outpunch_core::server::{
    Connection as CoreConnection, OutpunchServer, ServerConfig, TunnelError,
};
use tokio::runtime::Runtime;
use tokio::sync::{Mutex, mpsc};
use tokio::task::{JoinError, JoinHandle};

use crate::gvl::without_gvl;
use crate::seconds;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("outpunch")
            .build()
            .expect("failed to start outpunch runtime")
    })
}

/// Wait for a task on the runtime with the GVL released. An interrupt that raises nothing
/// (Thread#wakeup, the VM timer) keeps waiting; one that raises returns `Err` and leaves the
/// task running for the caller to stop.
fn wait_for<T>(ruby: &Ruby, task: &mut JoinHandle<T>) -> Result<T, Error> {
    loop {
        let joined = without_gvl(ruby, |cancel| {
            runtime().block_on(async {
                tokio::select! {
                    joined = &mut *task => Some(joined),
                    _ = cancel.notified() => None,
                }
            })
        })?;
        if let Some(joined) = joined {
            return joined.map_err(|err| task_failed(ruby, err));
        }
    }
}

fn task_failed(ruby: &Ruby, err: JoinError) -> Error {
    if err.is_panic() {
        panic::resume_unwind(err.into_panic());
    }
    Error::new(
        ruby.exception_runtime_error(),
        format!("outpunch task failed: {err}"),
    )
}

fn outpunch_error(ruby: &Ruby, name: &str) -> Result<ExceptionClass, Error> {
    ruby.class_object()
        .const_get::<_, RModule>("Outpunch")?
        .const_get(name)
}

/// The server's config from `Server.new`'s arguments (nil takes the default), or why a duration
/// is unusable.
fn server_config(
    secret: String,
    timeout: f64,
    max_body_size: Option<usize>,
    client_idle_timeout: Option<f64>,
) -> Result<ServerConfig, String> {
    let defaults = ServerConfig::default();
    Ok(ServerConfig {
        secret,
        timeout: seconds("timeout", timeout)?,
        max_body_size: max_body_size.unwrap_or(defaults.max_body_size),
        client_idle_timeout: client_idle_timeout
            .map(|v| seconds("client_idle_timeout", v))
            .transpose()?
            .unwrap_or(defaults.client_idle_timeout),
        ..defaults
    })
}

#[wrap(class = "Outpunch::Server", free_immediately, size)]
pub struct Server {
    inner: OutpunchServer,
}

impl Server {
    /// `Server.new(secret, timeout, max_body_size, client_idle_timeout = nil)`; nil means the
    /// default for that setting.
    fn new(ruby: &Ruby, args: &[Value]) -> Result<Self, Error> {
        let args = scan_args::<(String, f64, Option<usize>), (Option<f64>,), (), (), (), ()>(args)?;
        let (secret, timeout, max_body_size) = args.required;
        let (client_idle_timeout,) = args.optional;
        let config = server_config(secret, timeout, max_body_size, client_idle_timeout)
            .map_err(|message| Error::new(ruby.exception_arg_error(), message))?;
        Ok(Self {
            inner: OutpunchServer::new(config),
        })
    }

    fn create_connection(&self) -> Connection {
        let inner = self.inner.create_connection();
        let (tx, rx) = mpsc::unbounded_channel();
        let stall = Arc::new(StallCheck::new(self.inner.request_timeout()));
        let weak = inner.downgrade();
        let check = stall.clone();
        inner.on_message(move |msg| {
            if check.enqueued()
                && let Some(connection) = weak.upgrade()
            {
                tracing::warn!(
                    target: "outpunch_ruby",
                    conn = connection.id(),
                    service = %connection.service().unwrap_or_else(|| "-".into()),
                    wait_s = check.limit.as_secs(),
                    "client stopped reading; closing connection"
                );
                connection.close();
            }
            let _ = tx.send(msg);
        });
        Connection {
            inner,
            server: self.inner.clone(),
            outgoing: Mutex::new(rx),
            stall,
        }
    }

    fn is_connected(ruby: &Ruby, rb_self: &Self, service: String) -> Result<bool, Error> {
        loop {
            let result = without_gvl(ruby, |cancel| {
                runtime().block_on(async {
                    tokio::select! {
                        connected = rb_self.inner.is_connected(&service) => Some(connected),
                        _ = cancel.notified() => None,
                    }
                })
            })?;
            if let Some(connected) = result {
                return Ok(connected);
            }
        }
    }

    /// `handle_request(service, method, path, query, headers, body, raw_path = nil,
    /// raw_query = nil, header_pairs = nil)`: raw_path and raw_query are the path after the
    /// service and the query string as the caller sent them; header_pairs is every request
    /// header as `[name, value]` arrays, in order, the value's bytes taken as they are.
    fn handle_request(ruby: &Ruby, rb_self: &Self, args: &[Value]) -> Result<RHash, Error> {
        type Required = (
            String,
            String,
            String,
            HashMap<String, String>,
            HashMap<String, String>,
            Option<RString>,
        );
        type Optional = (
            Option<Option<String>>,
            Option<Option<String>>,
            Option<Option<RArray>>,
        );
        let args = scan_args::<Required, Optional, (), (), (), ()>(args)?;
        let (service, method, path, query, headers, body) = args.required;
        let (raw_path, raw_query, header_pairs) = args.optional;
        let (raw_path, raw_query) = (raw_path.flatten(), raw_query.flatten());
        // SAFETY: the slices are copied before the GVL is released.
        let (body, body_encoding) = body
            .map(|b| encode_body(unsafe { b.as_slice() }))
            .unwrap_or_default();
        let header_pairs = header_pairs
            .flatten()
            .map(pairs_from_ruby)
            .transpose()?;
        let incoming = IncomingRequest {
            service: service.clone(),
            method,
            path,
            query,
            headers,
            body,
            body_encoding,
            raw_path,
            raw_query,
            header_pairs,
        };

        let server = rb_self.inner.clone();
        let mut task = runtime().spawn(async move { server.try_handle_request(incoming).await });
        let result = wait_for(ruby, &mut task).inspect_err(|_| task.abort())?;

        match result {
            Ok(response) => response_hash(ruby, response),
            Err(TunnelError::NotConnected) => Err(Error::new(
                outpunch_error(ruby, "NotConnectedError")?,
                format!("Service '{service}' not connected"),
            )),
            Err(TunnelError::Timeout) => Err(Error::new(
                outpunch_error(ruby, "TunnelTimeoutError")?,
                format!("Tunnel timeout for service '{service}'"),
            )),
            Err(err) => Err(Error::new(
                outpunch_error(ruby, "TunnelError")?,
                err.to_string(),
            )),
        }
    }
}

/// `[[name, value], ...]` as header pairs; each value's bytes are taken as they are, whatever
/// the string's encoding.
fn pairs_from_ruby(pairs: RArray) -> Result<Vec<HeaderPair>, Error> {
    (0..pairs.len())
        .map(|i| {
            let pair: RArray = pairs.entry(i as isize)?;
            let name: String = pair.entry(0)?;
            let value: RString = pair.entry(1)?;
            // SAFETY: the slice is copied at once, with the GVL held.
            Ok(HeaderPair::new(name, unsafe { value.as_slice() }))
        })
        .collect()
}

fn response_hash(ruby: &Ruby, response: TunnelResponse) -> Result<RHash, Error> {
    let hash = ruby.hash_new();
    hash.aset("request_id", response.request_id)?;
    hash.aset("status", response.status)?;
    hash.aset("headers", response.headers)?;
    // Names as UTF-8 strings, values as binary strings of the bytes the local service sent; nil
    // when the client sent no pairs, and then `headers` is what to write.
    match response.header_pairs {
        Some(header_pairs) => {
            let pairs = ruby.ary_new_capa(header_pairs.len());
            for pair in header_pairs {
                pairs.push((pair.name, ruby.str_from_slice(&pair.value)))?;
            }
            hash.aset("header_pairs", pairs)?;
        }
        None => hash.aset("header_pairs", ruby.qnil())?,
    }
    hash.aset("body", response.body)?;
    hash.aset("body_encoding", response.body_encoding)?;
    Ok(hash)
}

/// Detects a consumer that stopped calling `next_outgoing`: the message at the front of the
/// queue has waited longer than the request timeout. The binding does not own the socket, so
/// this stands in for the adapters' socket write timeout (F7 in spec/FINDINGS.md). Checked when
/// a message is queued, which is when a stalled consumer would make memory grow.
struct StallCheck {
    limit: Duration,
    state: std::sync::Mutex<StallState>,
}

struct StallState {
    queued: usize,
    head_since: Instant,
}

impl StallCheck {
    fn new(limit: Duration) -> Self {
        Self {
            limit,
            state: std::sync::Mutex::new(StallState {
                queued: 0,
                head_since: Instant::now(),
            }),
        }
    }

    /// Records a queued message; returns true if the consumer has stalled.
    fn enqueued(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let stalled = state.queued > 0 && state.head_since.elapsed() > self.limit;
        if state.queued == 0 {
            state.head_since = Instant::now();
        }
        state.queued += 1;
        stalled
    }

    /// Records a message taken off the queue; the next one starts waiting now.
    fn taken(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.queued = state.queued.saturating_sub(1);
        state.head_since = Instant::now();
    }
}

#[wrap(class = "Outpunch::Connection", free_immediately, size)]
pub struct Connection {
    inner: CoreConnection,
    server: OutpunchServer,
    outgoing: Mutex<mpsc::UnboundedReceiver<String>>,
    stall: Arc<StallCheck>,
}

impl Connection {
    /// Feed one WebSocket text message from the tunnel client into the core. Blocks while the
    /// core's queue is full.
    fn push_message(ruby: &Ruby, rb_self: &Self, text: String) -> Result<(), Error> {
        // A cancelled send delivered nothing, so send again until it lands or Ruby raises.
        loop {
            let sent = without_gvl(ruby, |cancel| {
                runtime().block_on(async {
                    tokio::select! {
                        _ = rb_self.inner.push_message(text.clone()) => Some(()),
                        _ = cancel.notified() => None,
                    }
                })
            })?;
            if sent.is_some() {
                return Ok(());
            }
        }
    }

    /// Block until the core has a message for the tunnel client. Returns nil once the
    /// connection has ended. Skips requests whose caller has already been answered.
    fn next_outgoing(ruby: &Ruby, rb_self: &Self) -> Result<Option<String>, Error> {
        loop {
            let result = without_gvl(ruby, |cancel| {
                runtime().block_on(async {
                    // The lock is taken inside the select!, so an interrupt also stops a
                    // thread still waiting for it (F2 in spec/FINDINGS.md).
                    let next_pending = async {
                        let mut outgoing = rb_self.outgoing.lock().await;
                        loop {
                            let msg = outgoing.recv().await;
                            if msg.is_some() {
                                rb_self.stall.taken();
                            }
                            match msg {
                                Some(msg) if !rb_self.server.is_pending(&msg) => continue,
                                msg => break msg,
                            }
                        }
                    };
                    tokio::select! {
                        msg = next_pending => Some(msg),
                        _ = cancel.notified() => None,
                    }
                })
            })?;
            if let Some(msg) = result {
                return Ok(msg);
            }
        }
    }

    fn close(&self) {
        self.inner.close();
    }

    /// The connection's id, as logged in `conn=`.
    fn id(&self) -> u64 {
        self.inner.id()
    }

    /// The service it registered, or nil before authentication.
    fn service(&self) -> Option<String> {
        self.inner.service()
    }

    /// Record that the client is alive; call it for every WebSocket ping frame.
    fn heartbeat(&self) {
        self.inner.heartbeat();
    }

    /// Run the connection lifecycle (auth, relay, cleanup). Blocks until the connection ends.
    /// An exception raised into this thread (Thread#raise, Thread#kill, Timeout) closes the
    /// connection and then propagates.
    fn run(ruby: &Ruby, rb_self: &Self) -> Result<(), Error> {
        let inner = rb_self.inner.clone();
        let mut task = runtime().spawn(async move { inner.run().await });
        wait_for(ruby, &mut task).inspect_err(|_| {
            rb_self.inner.close();
            let _ = runtime().block_on(task);
        })
    }
}

pub fn init(ruby: &Ruby, module: &RModule) -> Result<(), Error> {
    ruby.require("timeout")?;
    let timeout_error: ExceptionClass = ruby
        .class_object()
        .const_get::<_, RModule>("Timeout")?
        .const_get("Error")?;
    module.define_error("NotConnectedError", ruby.exception_runtime_error())?;
    module.define_error("TunnelError", ruby.exception_runtime_error())?;
    module.define_error("TunnelTimeoutError", timeout_error)?;

    let server = module.define_class("Server", ruby.class_object())?;
    server.define_singleton_method("new", magnus::function!(Server::new, -1))?;
    server.define_method(
        "create_connection",
        magnus::method!(Server::create_connection, 0),
    )?;
    server.define_method("connected?", magnus::method!(Server::is_connected, 1))?;
    server.define_method(
        "handle_request",
        magnus::method!(Server::handle_request, -1),
    )?;

    let connection = module.define_class("Connection", ruby.class_object())?;
    connection.define_method("push_message", magnus::method!(Connection::push_message, 1))?;
    connection.define_method(
        "next_outgoing",
        magnus::method!(Connection::next_outgoing, 0),
    )?;
    connection.define_method("close", magnus::method!(Connection::close, 0))?;
    connection.define_method("id", magnus::method!(Connection::id, 0))?;
    connection.define_method("service", magnus::method!(Connection::service, 0))?;
    connection.define_method("heartbeat", magnus::method!(Connection::heartbeat, 0))?;
    connection.define_method("run", magnus::method!(Connection::run, 0))?;

    Ok(())
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
