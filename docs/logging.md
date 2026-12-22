# Logging

Conventions for what outpunch logs and how. Status: **implemented for the Rust crates and the Ruby
packages** (gem, Rack, Rails). The Python binding prints the client's events to stderr; the Node
binding prints none (both in `docs/future.md`). `just sim` shows the output (see
[crates/outpunch-sim/README.md](../crates/outpunch-sim/README.md)).

## Mechanism

- **Libraries emit, binaries decide.** The library crates log through the
  [`tracing`](https://docs.rs/tracing) facade and never install a subscriber, print, or choose a
  format: outpunch runs inside other people's processes. `eprintln!` and `println!` are not used in
  library code.
- **Binaries install the subscriber.** The client CLI and the axum example server call
  `outpunch::logging::init_stderr` (feature `stderr-logging` of the `outpunch` crate; the client
  re-exports it as `init_stderr_logging`): stderr, filtered by `RUST_LOG` (default `info`).
- **Bindings route events into the host's logging, and never go silent.** A binding hands the core a
  level and a callback (`outpunch::logging::init_host`, feature `host-logging`); the core sends each
  outpunch event to it as a record (level, target, message, typed fields, formatted text). The host's
  level decides what is produced, not `RUST_LOG`. The level is process-global: two loggers in one
  process get the more verbose of their levels. A binding not yet routed (Python) installs the stderr
  formatter when it loads, so its output does not disappear.
- **Ruby:** `Outpunch.logger = logger` (a `Logger`, `Rails.logger`, anything with `#add`) sends events
  to it; its level governs. Without one they print to stderr at info (`Outpunch.log_level=` changes
  that). The Rails engine sets `Rails.logger` by default (`config.logger = false` keeps stderr); the
  Rack adapter takes `configuration.logger`. Native events are written by a background thread
  (Ruby can't be called from the runtime's threads), so their line carries the write time, a few
  milliseconds late; the queue holds 1024 and counts what it drops. Events from Ruby code are written
  on the calling thread and keep its tags (Rails' request id); their order relative to native events
  is not kept. Call `Outpunch.flush_log` before exit, or queued events may be lost.
- The `trace` cargo feature is unrelated: it records model steps for trace validation
  (`spec/README.md`) and stays off in normal builds.

## Format

One line per event: time, level, target (the module), message, then fields as `key=value`:

```
18:02:58.123456Z  INFO outpunch::server: service registered service=sim conn=2
18:03:02.456789Z  WARN outpunch::server: client silent; evicting conn=2 service=sim idle_s=90
```

- **Time:** UTC time of day with microseconds, `HH:MM:SS.ffffffZ`. Fixed width, so the level and
  message line up; no date, since platform logs (Heroku, Kubernetes) and log files carry it, and
  sub-millisecond ordering matters more here than the date.
- **Level:** padded to five characters (` INFO`, ` WARN`, `ERROR`), right after the time.
- **Debug output:** `RUST_LOG=debug` also turns on the dependencies' debug logs (hyper, reqwest,
  tungstenite), which drown outpunch's. For outpunch's own:
  `RUST_LOG=info,outpunch=debug,outpunch_axum=debug,outpunch_client=debug`.
- **Message:** a short lowercase phrase saying what happened, the same text every time. Anything that
  varies goes in a field, never in the message, so lines can be searched and counted.
- **Values:** identifiers, numbers and fixed words are bare (`reason=idle`); free text that can
  contain spaces (`error`, a peer's message) is quoted (`error="connection refused"`). In code: `%`
  or a plain number for the first; a plain `&str` for the second (`error = msg.as_str()`), never `?`,
  so hosts with structured logging get the text itself rather than its Debug form.
- **Color:** only when stderr is a terminal; log files and platform logs get plain text.
- **Fields** (snake_case, the same name everywhere):

| Field | Meaning |
|---|---|
| `conn` | server-side connection id (a counter, unique per server process) |
| `service` | service name; `-` on a server connection that has not authenticated yet |
| `req` | request id, first 8 characters |
| `method`, `path` | the tunneled request; path without the query string |
| `status` | HTTP status |
| `duration_ms` | how long the request or operation took |
| `reason` | why something ended or failed, from a fixed set of words per event |
| `error` | an underlying error's text |
| `failed` | how many in-flight requests a cleanup failed with 502 |

## Levels

| Level | Use for | Examples |
|---|---|---|
| `error` | a bug or broken invariant; needs a code change | the outgoing-message callback panicked |
| `warn` | something cost a caller a 502 or 504, or points at a misbehaving peer or misconfiguration | auth rejected, client evicted, connection replaced, request timed out |
| `info` | lifecycle and one summary line per request | connected, authenticated, registered, connection closed, `request` |
| `debug` | detail for investigating | ignored client messages, a stale request dropped (F5) |
| `trace` | not used | |

## Never log

- the secret or any auth token;
- request or response bodies;
- header values (they carry `Authorization` and cookies);
- query strings (they can carry tokens), so log `path`, not the full URL;
- anything from a client message beyond its type and request id.

## Events

The catalog. An event not listed here is added here first.

### Server (`outpunch`, `outpunch-axum`)

| Level | Message | Fields |
|---|---|---|
| info | `client authenticated` | `conn`, `service` |
| warn | `auth rejected` | `conn`, `reason` (`invalid_token`; `secret_not_set`, the server's own misconfiguration; `not_auth`, the first message is not an auth message or not valid JSON; `too_large`, axum only, a message before auth over `MAX_AUTH_MESSAGE_SIZE`, with `size` and `limit`, followed by `auth not completed` `reason=closed`) |
| info | `auth not completed` | `conn`, `reason` (`timeout`, `closed`) |
| info | `service registered` | `service`, `conn` |
| warn | `service registered; older connection replaced` | `service`, `conn`, `replaced` |
| warn | `client silent; evicting` | `conn`, `service`, `idle_s` |
| warn | `client stopped reading; closing connection` | `conn`, `service`, `wait_s` |
| error | `outgoing message callback panicked; closing connection` | `conn`, `service` |
| info | `connection closed` | `conn`, `service`, `reason` (`closed`, `idle`, `dropped`, `replaced`, `drain_died`), `failed`, `duration_s` |
| warn | `request timed out` | `req`, `service`, `duration_ms` |
| debug | `no client for service` | `req`, `service` |
| debug | `ignored client message` | `conn`, `reason` |
| debug | `dropped request whose caller was already answered` | `req` |
| debug | `socket write failed` | `conn`, `error` (the socket was already gone; the connection closes) |
| info | `request body too large` | `service`, `limit` |
| warn | `response body not valid base64; sent as is` | `req` (axum: the client marked the body base64) |
| warn | `invalid response header; responding 502` | `req` (axum: a header name or value from the client is not valid HTTP) |
| warn | `invalid response status; responding 502` | `req`, `status` (axum: the client's status is not 100 to 999) |

### Client (`outpunch-client`)

| Level | Message | Fields |
|---|---|---|
| info | `starting` (CLI only) | `server` (URL without query), `service`, `forward_to` |
| info | `connecting` | `server` (URL without query), `service` |
| warn | `connect failed` | `error` |
| info | `authenticated` | `service` |
| error | `auth rejected` | `reason` (the server's message) |
| warn | `no message from the server; reconnecting` | `idle_s` |
| warn | `write to the server timed out; reconnecting` | `wait_s` |
| info | `connection closed` | `reason` (`server_closed`, `auth_rejected`, `idle`, `write_timeout`), `duration_s` |
| warn | `connection closed` | `reason=error`, `duration_s`, `error` (anything else: a reset, a protocol error) |
| info | `reconnecting` | `delay_s` |
| info | `request` | `req`, `method`, `path`, `status`, `duration_ms` (one line when it completes) |
| warn | `local service failed` | `req`, `status` (502 or 504), `error` |
| warn | `path climbs above the forward_to path; not forwarded` | `req`, `status` (400); never the path |
| warn | `invalid method; not forwarded` | `req`, `status` (400); never the method |

## Limitations

- **A stalled client can be logged twice under Rack and Rails.** Two checks detect a client that
  stopped reading: the Rack adapter's socket write timeout (target `outpunch_rack`) and the Ruby
  extension's outgoing-queue check (target `outpunch_ruby`). Under Rack both can fire for one stall,
  so `client stopped reading; closing connection` may appear twice for the same `conn`. Both are
  kept on purpose. The extension's check also catches a writer that stopped for any other reason,
  and some sockets make Rack's timeout ineffective: Puma terminating TLS itself hands over a
  socket whose `write_nonblock` blocks. Turning either check off would leave such a stalled client
  registered, with requests queuing in memory without bound.

### Ruby (`outpunch_ruby`, `outpunch_rack`, `outpunch_rails`)

| Level | Message | Fields |
|---|---|---|
| warn | `log records dropped` | `count` (the log queue was full) |
| warn | `client stopped reading; closing connection` | `conn`, `service`, `wait_s` (`outpunch_ruby`: a message waited for `next_outgoing` past the request timeout; `outpunch_rack`: a socket write did) |
| debug | `websocket error` | `conn`, `error` (Rack: a protocol error from the peer) |
| error | `request failed` | `service`, `error_class`, `error` (Rails: an unexpected exception; `error` only for outpunch's own errors, since others can quote request data) |

## Testing

Lifecycle events are behavior: the tests for eviction, replacement, auth and close assert that the
event was emitted with its fields, using a capturing subscriber in the test. Per-request and
debug events are not asserted.
