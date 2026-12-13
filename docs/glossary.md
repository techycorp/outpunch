# Glossary

### Assumption

Short: a belief about an outside system that nothing checks.

A fact our code relies on that no test or quoted source backs, written down so it stays visible and counted.

On [nmax](#nmax), a skipped test named `nmax_assumption`, counted by the [ratchet](#ratchet); in the [legacy manifest](#legacy-manifest), an `unverified` or `observed` entry. nmax's [assumption](https://github.com/techycorp/nullius-maximus/blob/master/docs/glossary.md#assumption).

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

Declared in code with [nmax](#nmax) in each package's `tests/claims/` (Ruby `spec/claims/`), or, for the [network group](#network-group), listed in the [legacy manifest](#legacy-manifest). nmax's [claim](https://github.com/techycorp/nullius-maximus/blob/master/docs/glossary.md#claim).

### Core

Short: the framework-agnostic tunnel library.

The `outpunch` library crate. Contains all tunnel logic: protocol types, message serialization, pending request tracking, connection state, authentication. Has zero web framework dependencies and zero WebSocket library dependencies — it works entirely with its own plain types (`TunnelRequest`, `TunnelResponse`, etc. built from `String`, `HashMap`, `u16`) and communicates through tokio message channels.

### Embedded Mode

Short: outpunch mounted inside the host app.

The host app imports an adapter crate and mounts outpunch's routes into its own server. Single process, no extra port. Requires an adapter for the host app's framework.

### Fast Tier

Short: tests that run with the ordinary suite, offline.

The quick checks that run every time the tests run, each claim's runs against its stand-ins included.

A claim's runs against its faithful and wrong-world [stand-ins](#stand-in) (nmax's `nmax_fast` tests), run by `cargo test`, pytest, vitest's `fast` project and rspec, locally and in CI. nmax's [fast tier](https://github.com/techycorp/nullius-maximus/blob/master/docs/glossary.md#fast-tier).

### Incoming Request

Short: what an adapter hands the core.

What the adapter passes to the core: service, method, path, query, headers, body. No `request_id` — the core generates that. This is the boundary type between the adapter and the core.

### Legacy Manifest

Short: `vendor-claims.toml`, the old list of claims.

The file that lists the claims not yet moved to nmax, checked by the older tool, vending-machine.

`vendor-claims.toml`, checked by `vending-machine check` through `just vendor-claims` (part of `just check`, local only), which checks that each named test exists, not that it can fail. It holds only the [network group](#network-group) and is retired once that group moves to nmax ([ADR 0002](decisions/0002-claims-on-nmax-and-the-test-layout.md)).

### Network Group

Short: the claims that need the internet to test.

The claims about public TLS test servers, Heroku and Ruby build images, still kept in the legacy manifest.

The [legacy manifest](#legacy-manifest)'s claims: rustls against badssl.com's TLS endpoints, Heroku's router, ruby-builder's Ruby builds and the rb-sys-dock cross-build image.

### nmax

Short: the claims library and checker outpunch uses.

nullius-maximus, a tool that keeps each claim checked and shows that its test fails when the claim is wrong.

nmax 0.6.0, a Unix-only dev dependency in every language (crates.io and PyPI `nmax`, npm `@techycorp/nmax`, RubyGems `techycorp-nmax`); its own terms are in [its glossary](https://github.com/techycorp/nullius-maximus/blob/master/docs/glossary.md).

### Pending Request Map

Short: requests waiting for their response.

The core's central coordination structure. Maps `request_id` to a waiting HTTP handler. When an HTTP request enters the tunnel, the core parks a handler in the map and sends the request over the WebSocket. When a response arrives, the core matches the `request_id` to the waiting handler and delivers the response. Handles timeouts, cleanup, and concurrent access. This is the primary reason the core exists as a shared Rust component.

### Ratchet

Short: the check that the assumption count matches.

A check that fails unless each package's recorded number of assumptions equals the number it declares, so adding or removing one shows in review.

`just ratchet` (part of `just check`, local only) runs nmax's ratchet per language against each `nmax-assumptions` count file. nmax's [ratchet](https://github.com/techycorp/nullius-maximus/blob/master/docs/glossary.md#ratchet).

### Real Tier

Short: claim tests run against the real outside system.

The checks that run each claim against the real library, platform or service, on demand on a developer's machine, never in CI.

`just real`, or `just real-rust`, `just real-python`, `just real-ts`, `just real-ruby`: nmax's `nmax_real` tests behind its empty-run guard, plus the [network group](#network-group)'s legacy tests. nmax's [real tier](https://github.com/techycorp/nullius-maximus/blob/master/docs/glossary.md#real-tier).

### Server Framework Adapter

Short: glue between a web framework and the core.

A thin translation layer between a web framework and the core. The adapter handles three things:

1. **Tunnel endpoint** (`/tunnel/*path`) — translates the framework's HTTP request type into a `TunnelRequest`, calls the core, translates the `TunnelResponse` back into the framework's HTTP response type.
2. **WebSocket upgrade** (`/ws`) — uses the framework's HTTP upgrade mechanism to establish a WebSocket connection.
3. **WebSocket bridge** — a small loop that pipes messages between the WebSocket stream and the core's message channels.

The core never touches a WebSocket type. The adapter bridges the WebSocket I/O to the core's channels. This is what makes outpunch multi-language — any language's WebSocket library can feed messages into the same channel interface.

Each adapter is small and specific to one framework. Examples: `outpunch-axum` (Rust/axum), `outpunch-ruby-rack` (Ruby), `outpunch-asgi` (Python), `outpunch-express` (Node.js).

### Stand-in

Short: something that takes an outside system's place in a test.

A fake, stub or canned answer used instead of the real system, so tests run fast and offline.

On nmax, each claim names faithful stand-ins, which behave like the subject, and wrong-world stand-ins, which behave as if the claim were false. nmax's [stand-in](https://github.com/techycorp/nullius-maximus/blob/master/docs/glossary.md#stand-in).

### Standalone Mode

Short: outpunch as its own process.

Outpunch runs as its own process with its own HTTP + WebSocket server. The host app reverse-proxies `/tunnel/*` to it. Framework-agnostic — works with any stack.

### Suite Group

Short: a set of CI jobs a change can turn on.

A label such as "python" or "ruby" that decides which test jobs CI runs for a change.

One of `rust`, `python`, `node`, `ruby`, `license`, `release` and `scripts`, picked from the changed paths by `scripts/ci_paths.py`; docs, `spec/` and agent instructions pick none.

### Tunnel Client

Short: the process on the private network.

The outpunch client binary. Runs on the private network, connects outbound via WebSocket to the server, receives proxied HTTP requests, forwards them to local services, and sends responses back. No framework compatibility concerns — it's always a standalone process.

### Tunnel Request

Short: a request on the wire, server to client.

The wire protocol type sent over the WebSocket from server to client. Contains: `request_id`, `service`, `method`, `path`, `query`, `headers`, `body`. Built by the core from an `IncomingRequest` plus a generated `request_id`. Adapters never see this type.

### Tunnel Response

Short: a response from the proxied service.

A plain data struct representing the response from the proxied service. Contains: `request_id`, `status`, `headers`, `body`, `body_encoding`. Used as both the core's internal type and the JSON message sent back over the WebSocket.
