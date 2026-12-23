# Outpunch — Testing Strategy

Stability and maturity are the primary goals. The test suite is structured in layers, from fast isolated unit tests to full-stack integration and failure mode coverage.

## Adapter Conformance Tests

Planned, not built: today each adapter has its own suite (see Layout), which covers these behaviors
separately.

A single test suite that defines the product contract. Written once, runs against every server framework adapter. Each test is a **technical product requirement** documented in clear English.

Examples:

- "A GET request to /tunnel/my-service/api/test is forwarded to the local service and the response is returned to the caller"
- "When no tunnel client is connected, requests return 502"
- "When the local service doesn't respond within the timeout, requests return 504"
- "A tunnel client must authenticate with a valid shared secret or the connection is rejected"
- "Request headers (except `Host` and the hop-by-hop ones) are forwarded to the local service"
- "Response headers from the local service are returned to the caller"
- "Multiple services are multiplexed on a single WebSocket connection"
- "Binary response bodies are base64-encoded and decoded correctly"

The test harness spins up a real server (using whichever adapter is under test), a real client, and a real local HTTP service. The tests don't know or care which adapter is running — they make HTTP requests and assert on responses.

When someone writes a new adapter (`outpunch-actix`, `outpunch-ruby-rack`, `outpunch-asgi`), they plug it into this same suite. If it passes, the adapter is conformant. If a test fails for one adapter but not another, it's caught a subtle framework difference.

This suite is the living spec. It is the most important layer.

## Core Unit Tests

Pure logic, no network. The core crate tested in isolation:

- Protocol serialization/deserialization (round-trip every message type)
- Pending request map lifecycle (register, complete, timeout, cleanup)
- Auth validation (valid token, invalid token, empty token, missing secret, constant-time comparison)
- Message dispatch (request routed to correct service, unknown service rejected)

These are fast, deterministic, and thorough. They cover every branch in the core. Header filtering
(hop-by-hop headers stripped, meaningful headers preserved) lives in the adapters and is tested there
(e.g. `extract_headers_strips_hop_by_hop` in `outpunch-axum`).

## Integration Tests

Real network, real WebSocket connections, real HTTP. Server and client as separate async tasks (or processes):

- Full round-trip: HTTP request → server → WS → client → local service → response back
- Multiple concurrent requests through the tunnel
- Multiple services multiplexed on one connection (planned: today a connection serves one service,
  [future.md](future.md#multiple-services-per-client))
- Binary/large body handling
- All HTTP methods (GET, POST, PUT, PATCH, DELETE)
- Query parameter forwarding

## Failure and Edge Case Tests

The happy path is easy. Failure modes are where production breaks:

- Client disconnects mid-request — pending request fails immediately with 502, not hang or wait for the timeout
- Client reconnects after disconnect — new requests should work immediately
- Server receives a response for an already-timed-out request — silently ignored, no panic
- Malformed WebSocket messages — invalid JSON, missing fields, wrong types
- Auth with wrong token, empty token, no auth message at all
- Client subscribes to a service then unsubscribes — requests to that service should 502 (needs an unsubscribe message, which the protocol doesn't have yet)
- Two clients register for the same service — the newer one takes over and the older connection is closed (see [future.md](future.md))
- A caller is cancelled while its request is pending — the pending entry is removed (F1 in [spec/FINDINGS.md](../spec/FINDINGS.md))
- Server shuts down cleanly while requests are in-flight (no test yet)
- WebSocket connection drops and reconnects under load (no test yet)

Tests whose outcome depends on timing or backpressure run without a real network or clock: in
`outpunch-axum`'s `lib_tests.rs`, `Network` serves the router over in-memory `tokio::io::duplex` pipes
(64 KiB each way) and the test runs under a paused clock (`#[tokio::test(start_paused = true)]`), so
timeouts and pacing happen in virtual time and the result does not depend on the machine's load.
`slow_reading_client_does_not_lose_requests`, `timed_out_requests_are_not_delivered_later` and
`socket_of_a_finished_connection_closes_even_if_the_client_never_reads` use it; the axum tests that still use loopback TCP and the wall clock are in
[testing-holes.md](testing-holes.md#axum-tests-on-loopback-tcp-and-the-wall-clock).

## Property and Fuzz Tests

For a protocol library where stability matters. Planned, not built: `crates/outpunch/src/protocol_tests.rs`
has example round-trip and malformed-input tests only.

- Fuzz the JSON message parser with arbitrary bytes — should never panic
- Property test: any valid `TunnelRequest` survives serialize → deserialize round-trip identically
- Property test: any valid `TunnelResponse` survives serialize → deserialize round-trip identically

## Formal Models (TLA+)

The core's concurrency (auth, connection replacement, pending requests, timeouts, cleanup), the axum
adapter's connection path and the Ruby binding's interrupt handling are modeled in TLA+ in
[spec/](../spec/README.md) and checked with TLC: `just tla-all`. Requirements are in
[spec/REQUIREMENTS.md](../spec/REQUIREMENTS.md); results in [spec/FINDINGS.md](../spec/FINDINGS.md); what the
runs do, in [spec/HOW-IT-WORKS.md](../spec/HOW-IT-WORKS.md).

- A model checks the design, not the Rust. When it finds a violation, a unit test reproduces it in the
  code; open findings have `#[ignore]`d reproductions that fail until fixed
  (`cargo test -p outpunch -- --ignored`, `cargo test -p outpunch-axum -- --ignored`).
- `just tla-traces` checks that executions of the core's unit tests are behaviors of the core model
  (trace validation, using the `trace` feature). Run it after changing `server.rs` or `Tunnel.tla`.
- `just tla-mutants` checks that the core model's properties catch a list of known bugs. It first
  checks that the unmutated model passes each mutant's config, so a broken model fails the check
  instead of making every mutant look caught.
- When changing modeled code, follow "Keeping models in step with the code" in
  [spec/README.md](../spec/README.md): the models do not update themselves.

## Local Simulation

`just sim` runs the axum example server and the client CLI as real processes, plus a stand-in local
service, replays a traffic file through the tunnel (with events: freeze, kill or restart the client,
restart the server), and keeps each part's log, interleaved and live in the terminal. For looking at
behavior and logs, not a test suite: see [crates/outpunch-sim/README.md](../crates/outpunch-sim/README.md).

## Tiers

The local gate (`just check`) and per-change CI run the fast tier only; slow tiers run on request or weekly.

| Tier | Contents | Where it runs |
|---|---|---|
| Fast | unit and integration tests of every package, lint, the CI path mapping tests, the release guard | `just check` (Rust and scripts); per-change CI on Linux (every binding) |
| Slow: system | `bindings/node/tests/system` and the installed-package smoke test (`just slow-system-node`) | weekly workflow |
| Slow: packaging | every package ships the root `LICENSE` (`just slow-license`); Ruby platform and source gems, with the Rack and Rails adapters booted (`just slow-ruby-gems`) | weekly workflow (the source gem also on macOS and Linux arm) |
| Slow: models | TLA+ mutation and trace checks (`just slow-tla`) | weekly workflow |
| Slow: models, all | every TLA+ model, about 5 hours on all cores (`just slow-tla-all`) | local only: past a runner's limits |
| Slow: findings | `#[ignore]`d reproductions of open findings (`just slow-ignored`) | local only: fail until fixed |
| Slow: platforms | the fast suites on macOS and Windows (Node also its system suite, and its installed-package smoke test on macOS) | weekly workflow; only a runner of the platform can build and load its native extension |

[`slow.yml`](../.github/workflows/slow.yml) runs on a weekly cron and `workflow_dispatch`, never on push or pull request. The repo is public, so GitHub-hosted runner minutes are free and cost nothing today. If it goes private (free plan: 2,000 minutes a month, macOS counted 10x, Windows 2x), the estimates are: per-change CI about 70 raw minutes for a run of every suite, about 30 on average, so 20 runs a month is about 600; the weekly run about 53 Linux, 68 Windows-weighted and 500 macOS-weighted minutes, about 620, so 2,700 a month. Then macOS would have to drop to monthly or a smaller matrix. These are estimates, not measurements: check the first runs' billed time and correct them here.

## Layout

Each package has one test directory, `tests/` (Ruby `spec/`), split the same way
([ADR 0002](decisions/0002-claims-on-nmax-and-the-test-layout.md)):

- `unit/`: one function or module, no network. Rust unit tests stay beside the source, in
  `src/*_tests.rs` (AGENTS.md, "Test files are separate from source files").
- `integration/`: composed parts over real loopback sockets and HTTP.
- `system/`: the built package end to end, where a package has one (today only `bindings/node`).

Cargo finds only `tests/*.rs`, so each Rust crate with integration tests pulls its directory in
through one entry file, `tests/integration.rs`. `crates/outpunch-client` also has
`tests/integration_env.rs`, a separate test binary for the integration test that sets process
environment variables.

| Package | Unit | Integration | System |
|---|---|---|---|
| `crates/outpunch` | `src/*_tests.rs` | | |
| `crates/outpunch-axum` | `src/*_tests.rs` | `tests/integration/` | |
| `crates/outpunch-client` | `src/*_tests.rs` | `tests/integration/` | |
| `bindings/python` | `src/lib_tests.rs`, `tests/unit/` | `tests/integration/` | |
| `bindings/node` | `src/lib_tests.rs` | `tests/integration/` | `tests/system/` |
| `bindings/ruby` | `ext/outpunch/src/*_tests.rs`, `spec/unit/` | `spec/integration/` | |
| `adapters/ruby/rack` | `spec/unit/` | `spec/integration/` | |
| `adapters/ruby/rails` | `spec/unit/` | `spec/integration/` | |

## Framework Versions

Per-change CI runs the Ruby adapters' specs on these sets, each pinned by its lockfile, on Ruby 3.1,
3.2 and 3.3 unless noted:

| Package | Set | Lockfile | Runs with |
|---|---|---|---|
| `adapters/ruby/rack` | Rack 3.2, Puma 8.0 | `Gemfile.lock` | `just test` |
| `adapters/ruby/rails` | Rails 7.0 on Rack 2.2, rspec-rails 6.1 | `Gemfile.lock` | `just test` |
| `adapters/ruby/rails` | Rails 8.1 on Rack 3.2, rspec-rails 8.1; Ruby 3.2 and 3.3 only (Rails 8 needs 3.2) | `Gemfile.rails8.lock` | `just test-rails8` |

The Rails specs' dummy app loads the defaults of the Rails it runs on. They stub the tunnel
(`connected?`, `handle_request`), so the WebSocket path (hijack, the connection) runs only in the
Rack adapter's own specs, on Rack 3.2 and Puma, never under Rails; on Rack 2 only what the Rails
specs reach runs (the middleware passing requests on, header extraction, response shaping). Not
covered: Rails 7.1, 7.2 and 8.0, which the gemspec's `railties >= 7.0, < 9` allows, and any Rails
8 after 8.1; Rails 9, the next untested major, is refused by that upper bound.
`python scripts/version.py bump` refreshes both Rails lockfiles.

## Outside Systems

Outpunch has no [claims](glossary.md#claim) today and no real tier
([ADR 0004](decisions/0004-no-claims-today.md)). A fact about an outside system earns a test only if
it protects real product code, and then as an ordinary unit, integration or system test that runs
in CI, with no third-party site. In-process
libraries (tokio, axum, ws, PyO3, CPython, the Ruby VM and C API, Puma) get ordinary tests in the
package's suite, which run on the real library in CI
([ADR 0003](decisions/0003-in-process-libraries-get-ordinary-tests.md)). A fact taken from a
library's docs is a comment citing the doc URL at the code that relies on it, such as rustls's
TLS 1.0 and 1.1 refusal at `crates/outpunch-client/src/tls.rs`. The client's TLS policy is tested
against a local rustls server: `tests/integration/tls.rs` (a certificate outside the trust store is
refused; TLS 1.2 is agreed) and, on Linux, `tls_system_roots.rs` (a CA in the system store is
trusted).

Facts we can't or won't test are [assumptions](glossary.md#assumption) in
[spec/FINDINGS.md](../spec/FINDINGS.md): today Heroku's router facts (C36, C37, under F8) and tokio's `Mutex`
after a cancelled `lock()` (C21, under F2).

## How CI Picks Suites

CI runs only the suites a change affects. `scripts/ci_paths.py` turns the change's paths into
[suite groups](glossary.md#suite-group), and each job runs only if its group is on; the script's
docstring lists the groups and their jobs.

- Docs, `spec/` and agent instructions (AGENTS.md, CLAUDE.md) turn on no suite, nor does the README
  of a package we don't publish (`crates/outpunch-sim`).
- A `LICENSE` (the root or a package's copy) or a `.md` in a published package's directory turns on
  only `package-files`: in seconds and with no build, `scripts/package_files.py` checks that every
  package's `LICENSE` copy is a real file (not a symlink) equal to the root, and that every readme
  a `Cargo.toml` or `pyproject.toml` names exists as UTF-8 text. That is what such a change can
  break.
- A binding's or adapter's other files, its manifest and include list among them, turn on its
  language and `release-guard` (versions agree, no import climbs more than one level
  (`scripts/deep_imports.py`), the release path suppresses no errors,
  shellcheck, no OpenSSL), plus Rust for the Python and Node bindings' Rust files.
  `license-shipped` (builds or packs every package and checks each ships the root `LICENSE`) runs
  only in the weekly workflow.
- `crates/`, `Cargo.toml`, `Cargo.lock`, the justfile, `scripts/`, `.github/`, the mise and
  toolchain pins, and any path the mapping doesn't name turn on everything.

[`ci-ok`](glossary.md#ci-ok) sums up the run. The mapping's own tests are
`scripts/ci_paths_tests.py`, the package files check's `scripts/package_files_tests.py`, the
import check's `scripts/deep_imports_tests.py`, the version
script's `scripts/version_tests.py`, and `scripts/tla/mutants_tests.py`, which tests the mutation
check's logic against a fake TLC (all in `just test-scripts`, part of `just check`, and CI's
`scripts-test`); a new path that needs its own suite gets a rule and a test there.
