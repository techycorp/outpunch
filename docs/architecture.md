# Outpunch — Architecture

## Design Principle: Framework-Agnostic Core

The core library (`outpunch`) has no dependency on any web framework. It defines its own plain types (method, path, headers, body as strings/maps) and handles all tunnel logic: protocol parsing, pending request tracking, WebSocket message handling, connection state.

Framework integration happens through **thin adapters** that translate between a specific framework's request/response types and outpunch's plain types. Each adapter is small (a few hundred lines of glue at most).

## Crate Structure

```
crates/
  outpunch/              # core library — protocol types, pending request map, WS handling
  outpunch-axum/         # adapter: axum types <-> outpunch types
  outpunch-client/       # client library + binary
  outpunch-sim/          # local simulator (`just sim`), not published
bindings/
  python/                # Python client binding via PyO3
  node/                  # Node.js server binding via Napi-RS (http.Server adapter, Vite plugin)
  ruby/                  # Ruby client and server binding via Magnus
adapters/
  ruby/rack, ruby/rails  # Rack and Rails server adapters, on the Ruby binding
```

See [project-structure.md](project-structure.md) for the full layout including language bindings.

## Core Crate (`outpunch`)

### Why the Core Exists

The tunnel has two routing problems — two sides of the same coin:

1. **Inbound (service routing)**: an HTTP request arrives at the server — which *client* should handle it? Solved by the service name in the URL path.
2. **Outbound (response matching)**: a response arrives on the WebSocket — which *HTTP handler* is waiting for it? Solved by matching the `request_id`.

Both happen over the same WebSocket connection. Multiple HTTP requests can be in-flight simultaneously, all waiting for responses. Even with a single client and a single service, two users hitting the tunnel endpoint at the same time need their responses delivered to the right caller.

The **pending request map** is what makes response matching work. When an HTTP request arrives, the core assigns a unique `request_id`, parks a waiting handler in the map, and sends the request over the WebSocket. When a response comes back, the core looks up the `request_id`, finds the right waiting handler, and delivers the response. If no response arrives, the core times out and cleans up.

This coordination has real concurrency hazards: race conditions between timeouts and responses arriving simultaneously, cleanup when a client disconnects mid-request, atomic connection state transitions so a stale disconnect doesn't clobber a fresh connection. Getting this wrong means hung requests, leaked resources, or silent data loss.

Writing this once in Rust — where the type system enforces thread safety and ownership — means every adapter and every language binding inherits correct behavior. The alternative is reimplementing this coordination logic in every language, with each implementation carrying its own concurrency bugs.

Everything else the core provides (protocol types, auth) is straightforward. The request/response coordination is the reason the core exists.

### Framework-Free Types

The core defines its own request and response types using only basic Rust types — `String`, `HashMap`, `u16`, etc. No framework dependencies, no framework traits, no borrowed lifetimes tied to a specific HTTP library.

```rust
// What the core works with — just data
struct TunnelRequest {
    request_id: String,
    service: String,
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    header_pairs: Option<Vec<HeaderPair>>, // every header as given, in order; None: use headers
    body: Option<String>,
}

struct TunnelResponse {
    request_id: String,
    status: u16,
    headers: HashMap<String, String>,
    header_pairs: Option<Vec<HeaderPair>>,
    body: Option<String>,
    body_encoding: Option<String>,
}
```

(Abridged: [product.md](product.md#requestresponse) lists every field.)

These same types are what gets serialized to/from JSON over the WebSocket. They're also what adapters translate to and from.

### Responsibilities

The core owns:

- Protocol message types (`Auth`, `AuthOk`, `TunnelRequest`, `TunnelResponse`)
- Message serialization/deserialization (serde, keyed on `type` field)
- Pending request map: track in-flight requests by `request_id`, wait for responses with timeout
- Connection state management (register/unregister, connected check, atomic compare-and-set on disconnect)
- Auth validation (constant-time shared secret comparison)
- Dropping hop-by-hop headers and `Host` from a request's [header pairs](glossary.md#header-pair)
  (`build_tunnel_request`), and hop-by-hop headers from a response's pairs and `headers` map; the
  client drops them from the response's pairs with the same function, `protocol::without_hop_by_hop`

The core does **not** own: HTTP routing, the filtering of a request's old `headers` map (each adapter leaves `host`, `connection`, `upgrade`, `transfer-encoding` and `content-length` out of it, as before), WebSocket upgrade mechanics, WebSocket I/O, or anything framework- or library-specific.

### Connection-Based WebSocket Interface

The core never touches a WebSocket type directly. Instead, it provides a `Connection` object that adapters interact with through simple method calls:

```rust
// Adapter creates a connection
let connection = server.create_connection();

// Adapter pushes incoming WS messages into the connection
connection.push_message(text).await;

// Adapter registers a callback for outgoing messages
connection.on_message(|msg| { /* send on WS */ });

// Core runs the connection lifecycle (auth, request routing, etc.)
connection.run().await;
```

The `Connection` owns the message channels internally. The adapter doesn't create or manage channels — it just calls `push_message` when a WS message arrives and handles `on_message` callbacks to send messages back. It doesn't know or care what's happening inside — auth, pending request matching, timeouts are all handled by the core.

**This is what makes outpunch truly multi-language.** The adapter (or FFI binding) only needs to wrap two methods:

- **Rust adapter (e.g., axum)**: calls `push_message` from the WS read loop, sends messages from `on_message` to the WS write side.
- **JS adapter (via Napi-RS)**: wraps `push_message` as a method call, wraps `on_message` as a `ThreadsafeFunction` callback. Two thin bindings.
- **Test harness**: calls `push_message` directly with scripted messages — no network needed.

All logic — auth, message routing, pending request matching, timeouts — lives inside the `Connection`, behind a simple push/callback interface.

## Server Framework Adapter

The adapter is the only part of outpunch that touches a web framework. It handles two HTTP-level concerns and a WebSocket bridge:

1. **Tunnel endpoint** (`/tunnel/*path`) — translates the framework's HTTP request into an `IncomingRequest`, calls `server.handle_request()`, translates the `TunnelResponse` back into the framework's HTTP response.
2. **WebSocket upgrade** (`/ws`) — uses the framework's upgrade mechanism to establish a WebSocket connection.
3. **WebSocket bridge** — pipes WS messages into `connection.push_message()` and sends `on_message` callbacks back through the WS. No channel management — the `Connection` handles that internally.

After the bridge is set up, the adapter is no longer involved in the WebSocket logic. The core handles authentication, message routing, pending request tracking, and heartbeat through the channels. The adapter only exists at the HTTP boundary.

This is why adapters stay thin: they're type translation plus a bridge loop. All logic lives in the core.

For example, `outpunch-axum`:

- Provides an axum `Router` (`outpunch_axum::router(server)`) with the `/tunnel/{service}/{*path}` and `/tunnel/{service}` routes and the `/ws` upgrade endpoint
- Converts `axum::extract::Request` → `IncomingRequest`
- Converts `TunnelResponse` → `axum::response::Response`
- On WS upgrade: bridges axum's WebSocket to the `Connection` (`push_message`, `on_message`, and `heartbeat` on every ping or pong)

The planned standalone server binary would use `outpunch-axum` internally, the same adapter a user embeds in their own axum app. Until then, `crates/outpunch-axum/examples/server.rs` is a minimal standalone server.

Adding support for a new framework or language means writing a new adapter. No core changes.

## Language Bindings

Language bindings use per-language FFI tools rather than a single generator — each language has a mature, async-capable tool that provides the best developer experience:

| Language | FFI Tool | Async Bridging | Wraps | Status |
|----------|----------|----------------|-------|--------|
| Python | PyO3 + pyo3-async-runtimes | Rust async → Python awaitable | client | Shipped |
| Node.js | Napi-RS | Rust async → JS Promise | server core | Shipped |
| Ruby | Magnus + rb-sys | Manual reactor pattern (GVL release + channel) | client and server core | Shipped |

Server adapters for other languages are written natively in each language and call the core through that language's binding: the Node http.Server adapter and Vite plugin (TypeScript, in `bindings/node/js/`) and the Rack and Rails adapters (Ruby, in `adapters/ruby/`). See [project-structure.md](project-structure.md) for details.

## Core Server API

The adapter-facing API is `OutpunchServer::new`, `server.handle_request` (or `try_handle_request`) and `server.create_connection`, plus the `Connection` methods above. Adapters also call `server.is_pending(&msg)` before writing a request to the socket (F5 in [spec/FINDINGS.md](../spec/FINDINGS.md)) and use `server.request_timeout()` as the limit on one socket write (F7).

Limitation: the Rack adapter's write timeout does nothing when Puma terminates TLS itself (an `ssl://` bind). The hijacked socket is then Puma's TLS socket, whose `write_nonblock` is a blocking write that never returns `:wait_writable`, so a write to a client that stopped reading blocks past the deadline. The Ruby extension's outgoing-queue check still closes such a connection ([logging.md](logging.md#limitations)). TLS terminated in front of the app (a proxy, or Heroku's router) is not affected. Details, and why no test covers it: [testing-holes.md](testing-holes.md#f7-write-timeout-under-pumas-own-tls).

### `OutpunchServer::new(config)`

Creates the server with a shared secret, the request timeout (25 s), the auth timeout (10 s), the client idle timeout (90 s) and the maximum body size (10 MB); `ServerConfig::default()` holds the defaults.

The core does not read HTTP bodies, so each adapter enforces the maximum body size itself: it reads at most that many bytes (plus one) from the request stream and answers 413 past it, forwarding nothing. Rails parameter parsing and the app server in front of the Rails adapter may still buffer a larger body before the controller runs. The setting is `max_body_size` in `ServerConfig` (axum), `maxBodySize` in the Node adapter's options, and `max_body_size` in the Rack configuration, which the Rails controller applies.

WebSocket messages keep each library's own size limit (axum: 64 MiB per message, 16 MiB per frame; Node's `ws`: 100 MiB), except before auth: the axum and Node adapters drop a connection whose message before the auth message is larger than `protocol::MAX_AUTH_MESSAGE_SIZE` (8 KiB; the auth message is about 60 bytes plus the token and service name), with no close handshake (Node terminates the socket: after `ws.close()`, `ws` keeps reading the peer's messages for up to 30 s), so it never reaches the core and an unauthenticated peer cannot hold such a message until the auth timeout. Neither library can change its limit once the socket is up, so the check runs once the message has arrived: before auth, memory is still bounded only by the library's limit ([Q9 (response size limit)](questions/closed/Q9-response-size-limit.md); left so, [Q13 (memory before auth)](questions/closed/Q13-memory-before-auth.md)). The Rack and Rails adapters have no such cap.

```rust
let server = OutpunchServer::new(ServerConfig {
    secret: "shared-secret".into(),
    ..Default::default()
});
```

### `server.handle_request(request)`

Called by the adapter when an HTTP request hits `/tunnel/*path`. The adapter translates the framework's request into an `IncomingRequest` (service, method, path, query, headers, body — no `request_id`).

The core:
1. Looks up the service in the service map → if no client, returns 502 immediately
2. Generates a `request_id`
3. Parks a handler in the pending request map
4. Sends the `TunnelRequest` (with `request_id`) through the client's channel
5. Waits for a response (or timeout → 504)
6. Returns a `TunnelResponse` to the adapter; failures become 502 or 504 error responses
   (`try_handle_request` returns them as a `TunnelError` instead)

```rust
let response: TunnelResponse = server.handle_request(IncomingRequest {
    service: "my-service".into(),
    method: "POST".into(),
    path: "api/test".into(),
    query: HashMap::new(),
    headers: HashMap::new(),
    body: Some("...".into()),
}).await;
```

### `server.create_connection()` and `connection.run()`

Called by the adapter on each WebSocket upgrade: it creates a `Connection`, registers `on_message`, then
awaits `run()`, which lasts as long as the connection.

`run()`:
1. Waits up to `auth_timeout` for the first message, which must be auth with the token and a service name
2. Validates the token → if invalid, sends `auth_error` and returns
3. Registers the service → connection mapping (the newest connection wins; a replaced one is closed), then sends `auth_ok`
4. Loops: reads responses pushed by the adapter, matches each `request_id` to the pending map, delivers it; evicts a client silent for `client_idle_timeout`
5. On every exit: removes the service mapping (unless a newer connection holds it) and fails this connection's pending requests with 502

```rust
let connection = server.create_connection();
connection.on_message(|msg| { /* send on WS */ });
connection.run().await;
```

## Client Architecture

The client is simpler — no adapters, no framework concerns. `outpunch-client` is a library with a thin CLI binary; the Python and Ruby bindings wrap the library.

### `ClientConfig`

```rust
let config = ClientConfig {
    server_url: "ws://localhost:3000/ws".into(),
    secret: "shared-secret".into(),
    service: "my-service".into(),
    forward_to: "http://localhost:8080".into(),
    ..Default::default() // reconnect_delay 5 s, request_timeout 25 s, ping_interval 30 s, idle_timeout 75 s
};
```

### `outpunch_client::run(&config)`

Runs forever, calling `run_connection(&config)` in a loop. Each connection:

1. Connects to the server via tokio-tungstenite (TLS through rustls), giving up after `idle_timeout`
2. Sends the auth message with token and service name
3. Waits for `auth_ok` (or returns on rejection); steps 2 and 3 together give up after `idle_timeout`
4. Loops: receives a `TunnelRequest`, forwards it to the local service via reqwest, sends the `TunnelResponse` back; pings every `ping_interval` and gives up after `idle_timeout` without hearing from the server
5. When the connection ends, `run` waits `reconnect_delay` and goes to step 1

```rust
outpunch_client::run(&config).await; // runs until process exits
```

## Rust Dependencies

### Decided

| Crate | Role | Used by |
|-------|------|---------|
| `tokio` | async runtime (including message channels) | core, axum adapter, client |
| `serde` / `serde_json` | protocol serialization | core |
| `uuid` | request ID generation | core |
| `tracing` | logging facade ([logging.md](logging.md)) | core, axum adapter, client |
| `axum` (`ws` feature) | HTTP routes and the WebSocket upgrade | axum adapter |
| `tokio-tungstenite` | WebSocket client connection | client |
| `rustls`, `rustls-platform-verifier` | TLS, verified against the system's roots | client |
| `reqwest` | HTTP client (forwarding requests to local services) | client |

Note: no WebSocket library is a dependency of the core. The axum adapter uses axum's own WebSocket support; only the client depends on `tokio-tungstenite`. The core communicates through tokio channels only.

The core itself has no framework or WebSocket library dependency — additional adapters can be added later without core changes.

## Standalone vs Embedded

**Standalone** (planned; [future.md](future.md#standalone-server-binary)): an `outpunch-server` binary runs its own process on its own port. The host app reverse-proxies `/tunnel/*` to it. Framework-agnostic — works with anything.

**Embedded**: the host app imports the adapter crate (e.g., `outpunch-axum`) and mounts the routes into its own server. Single process, no extra port, but couples to a specific framework's adapter.

Both modes use the same core logic. The standalone binary would be the adapter + a `main()` that starts the server, as `crates/outpunch-axum/examples/server.rs` is today.
