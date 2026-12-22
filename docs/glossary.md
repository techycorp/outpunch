# Glossary

### Assumption

Short: a belief about an outside system that nothing checks.

A fact our code relies on that no test or quoted source backs, written down so it stays visible and counted.

A fact [spec/FINDINGS.md](../spec/FINDINGS.md) records as assumed; today Heroku's router facts, C36 and C37, under F8, and tokio's `Mutex` after a cancelled `lock()`, C21, under F2.

### Caller

Short: whoever sends an HTTP request into the tunnel.

Whoever sends the HTTP request to the server's tunnel endpoint: a browser, an API consumer, or the host app's own code. The caller gets the tunnel client's response, or a 502 or 504 that the server generates itself (no client connected, client disconnected, timeout).

### `ci-ok`

Short: the one CI check that sums up a run.

The CI job that passes only when every test suite the change needed has passed.

A job in `.github/workflows/ci.yml` with `if: always()` that runs `scripts/ci_paths.py verdict` on its `needs`: it fails unless the `changes` job set every [suite group](#suite-group) to true or false and each suite job succeeded, or was skipped with its group off.

### Claim

Short: one fact about an outside system our code relies on.

A sentence about a library, platform or service that outpunch depends on, tied to the evidence that backs it: a test, a quoted source, or none (an [assumption](#assumption)).

For remote or third-party systems the product relies on that our tests can't run and that are worth testing ([ADR 0004](decisions/0004-no-claims-today.md)); outpunch has none today. In-process libraries get ordinary tests instead ([ADR 0003](decisions/0003-in-process-libraries-get-ordinary-tests.md)).

### Core

Short: the framework-agnostic tunnel library.

The `outpunch` library crate. Contains all tunnel logic: protocol types, message serialization, pending request tracking, connection state, authentication. Has zero web framework dependencies and zero WebSocket library dependencies — it works entirely with its own plain types (`TunnelRequest`, `TunnelResponse`, etc. built from `String`, `HashMap`, `u16`) and communicates through tokio message channels.

### Drain Task

Short: the task that hands outgoing messages to the adapter.

A background task each connection runs to pass the messages the core sends to the client on to the adapter, which writes them to the socket.

Spawned by `Connection::run` in `crates/outpunch/src/server.rs`; it calls the `on_message` callback for each message on the outgoing channel, and its `CloseOnDrop` guard closes the connection if it ends early (F4 in [spec/FINDINGS.md](../spec/FINDINGS.md)).

### Embedded Mode

Short: outpunch mounted inside the host app.

The host app imports an adapter crate and mounts outpunch's routes into its own server. Single process, no extra port. Requires an adapter for the host app's framework.

### Finding

Short: a defect found in the design or code, numbered F1, F2, ...

A problem the formal models, a review or production turned up, recorded with its evidence, fix and status.

An entry in [spec/FINDINGS.md](../spec/FINDINGS.md), each with a reproducing test and, where modeled, a TLC config and a mutation in `spec/mutations.txt` that undoes its fix.

### Header Pair

Short: one header line, name and value.

One line of a request's or response's headers: its name and its value, neither lost nor corrupted on the way.

On the wire it is `[name, value]`, or `[name, base64 of the value, "base64"]` when the value is not UTF-8, and a [Tunnel Request](#tunnel-request) or [Tunnel Response](#tunnel-response) carries them in order in `header_pairs`, repeated names kept, beside the old one-value `headers` map that still travels for older peers ([ADR 0006](decisions/0006-headers-as-ordered-pairs.md) (header pairs)).

### Incoming Request

Short: what an adapter hands the core.

What the adapter passes to the core: service, method, path, query, headers, body, body encoding (`base64` for a body that is not UTF-8), the raw path and raw query (the path after the service and the query string exactly as the caller sent them), and the request's [header pairs](#header-pair) as the framework gave them. No `request_id` — the core generates that. This is the boundary type between the adapter and the core.

### nmax

Short: a claims library and checker, no longer used here.

nullius-maximus, a tool that keeps each claim checked and shows that its test fails when the claim is wrong; outpunch used it for a while and no package depends on it now.

Its own terms are in [its glossary](https://github.com/techycorp/nullius-maximus/blob/master/docs/glossary.md). [ADR 0002](decisions/0002-claims-on-nmax-and-the-test-layout.md) moved the claims that need no network onto it; [ADR 0003](decisions/0003-in-process-libraries-get-ordinary-tests.md) turned those into ordinary tests; [ADR 0004](decisions/0004-no-claims-today.md) left no claims.

### Pending Request Map

Short: requests waiting for their response.

The core's central coordination structure. Maps `request_id` to a waiting HTTP handler. When an HTTP request enters the tunnel, the core parks a handler in the map and sends the request over the WebSocket. When a response arrives, the core matches the `request_id` to the waiting handler and delivers the response. Handles timeouts, cleanup, and concurrent access. This is the primary reason the core exists as a shared Rust component.

### Requirement

Short: a numbered rule the server core must follow, R1, R2, ...

A rule about the tunnel's behavior, written down with where it comes from, that the formal models and tests check.

An entry in [spec/REQUIREMENTS.md](../spec/REQUIREMENTS.md); [spec/README.md](../spec/README.md), "Requirement coverage", says how each is checked.

### Server Framework Adapter

Short: glue between a web framework and the core.

A thin translation layer between a web framework and the core. The adapter handles three things:

1. **Tunnel endpoint** (`/tunnel/*path`) — translates the framework's HTTP request type into an `IncomingRequest`, calls the core, translates the `TunnelResponse` back into the framework's HTTP response type.
2. **WebSocket upgrade** (`/ws`) — uses the framework's HTTP upgrade mechanism to establish a WebSocket connection.
3. **WebSocket bridge** — a small loop that pipes WebSocket messages into the core's `push_message` and sends what the core hands its `on_message` callback back out.

The core never touches a WebSocket type. The adapter bridges the WebSocket I/O to the core's `Connection`, which owns its channels. This is what makes outpunch multi-language — any language's WebSocket library can feed messages into the same channel interface.

Each adapter is small and specific to one framework. Shipped: `outpunch-axum` (Rust/axum), the http.Server adapter and Vite plugin in the `outpunch` npm package (Node.js), `outpunch-ruby-rack` and `outpunch-ruby-rails` (Ruby). Planned: `outpunch-asgi` (Python), `outpunch-express` (Node.js) and others ([future.md](future.md#language-bindings)).

### Stand-in

Short: something that takes an outside system's place in a test.

A fake, stub or canned answer used instead of the real system, so tests run fast and offline.

A stand-in for a remote system our tests can't run encodes [claims](#claim) about it ([ADR 0004](decisions/0004-no-claims-today.md)); outpunch's tests stand in for no such system today.

### Standalone Mode

Short: outpunch as its own process.

Outpunch runs as its own process with its own HTTP + WebSocket server. The host app reverse-proxies `/tunnel/*` to it. Framework-agnostic — works with any stack.

Planned: no standalone server binary ships yet ([future.md](future.md#standalone-server-binary)); `crates/outpunch-axum/examples/server.rs` is a minimal one for development.

### Suite Group

Short: a set of CI jobs a change can turn on.

A label such as "python" or "ruby" that decides which test jobs CI runs for a change.

One of `rust`, `python`, `node`, `ruby`, `release`, `packaging` and `scripts`, picked from the changed paths by `scripts/ci_paths.py`; docs, `spec/`, agent instructions and an unpublished package's README pick none, and a `LICENSE` or a published package's README picks only `packaging`.

### Tunnel Client

Short: the process on the private network.

The outpunch client: the `outpunch-client` binary, or the same Rust library run from Python or Ruby through their bindings. Runs on the private network, connects outbound via WebSocket to the server, receives proxied HTTP requests, forwards them to local services, and sends responses back. No framework compatibility concerns.

### Tunnel Request

Short: a request on the wire, server to client.

The wire protocol type sent over the WebSocket from server to client. Contains: `request_id`, `service`, `method`, `path`, `query`, `headers`, `body`, `body_encoding` when the body is base64, and `raw_path` and `raw_query`, the URL exactly as the caller sent it, which clients forward instead of the decoded `path` (the Rails adapter percent-encodes what a URL needs encoded in it) and `query` ([ADR 0005](decisions/0005-raw-request-target-on-the-wire.md) (raw request target)), and `header_pairs`, the [header pairs](#header-pair) clients forward instead of `headers`. Built by the core from an `IncomingRequest` plus a generated `request_id`. Adapters never see this type.

### Tunnel Response

Short: a response from the proxied service.

A plain data struct representing the response from the proxied service. Contains: `request_id`, `status`, `headers`, `header_pairs` (every response header as [header pairs](#header-pair), which adapters write instead of `headers`), `body`, `body_encoding`. Used as both the core's internal type and the JSON message sent back over the WebSocket.
