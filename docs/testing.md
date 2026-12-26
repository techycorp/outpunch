# Outpunch — Testing Strategy

Stability and maturity are the primary goals.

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

## Failure and Edge Case Tests

The happy path is easy. Failure modes are where production breaks. Not tested yet:

- A client unsubscribes from a service, and requests to it should 502 (needs an unsubscribe message, which the protocol doesn't have yet)
- The server shuts down cleanly while requests are in flight
- The WebSocket connection drops and reconnects under load

Tests whose outcome depends on timing or backpressure run without a real network or clock: in
`outpunch-axum`'s `lib_tests.rs`, `Network` serves the router over in-memory `tokio::io::duplex` pipes
and the test runs under a paused clock (`#[tokio::test(start_paused = true)]`), so timeouts and pacing
happen in virtual time and the result does not depend on the machine's load. The axum tests that still
use loopback TCP and the wall clock are in
[testing-holes.md](testing-holes.md#axum-tests-on-loopback-tcp-and-the-wall-clock).

## Property and Fuzz Tests

For a protocol library where stability matters. Planned, not built: `crates/outpunch/src/protocol_tests.rs`
has example round-trip and malformed-input tests only.

- Fuzz the JSON message parser with arbitrary bytes — should never panic
- Property test: any valid `TunnelRequest` survives serialize → deserialize round-trip identically
- Property test: any valid `TunnelResponse` survives serialize → deserialize round-trip identically

## Formal Models (TLA+)

The core's concurrency, the axum adapter's connection path and the Ruby binding's interrupt handling are
modeled in TLA+ and checked with TLC: [spec/README.md](../spec/README.md).

- A model checks the design, not the Rust. When it finds a violation, a unit test reproduces it in the
  code; open findings have `#[ignore]`d reproductions that fail until fixed (`just slow-ignored`).
- Run `just tla-traces` after changing `server.rs` or `Tunnel.tla`.
- When changing modeled code, follow "Keeping models in step with the code" in
  [spec/README.md](../spec/README.md): the models do not update themselves.

## Local Simulation

`just sim` replays a traffic file through a real server and client, for looking at behavior and logs; it is
not a test suite. See [crates/outpunch-sim/README.md](../crates/outpunch-sim/README.md).

## Tiers

The local gate (`just check`) and per-change CI run the fast tier only: unit and integration tests, lint and
the scripts' tests. Per-change CI runs on Linux, and covers every binding. The slow tiers are the `just slow-*`
recipes, run on request; [`slow.yml`](../.github/workflows/slow.yml) runs them weekly, never on push or pull
request, with these differences:

- `just slow-tla-all` (every TLA+ model, about 5 hours on all cores) stays local: it is past a runner's limits.
- `just slow-ignored` (reproductions of open findings) stays local: it fails until they are fixed.
- The fast suites on macOS and Windows run only in the workflow: only a runner of the platform can build and
  load its native extension.

The repo is public, so GitHub-hosted runner minutes are free. If it goes private, macOS minutes count 10x and
Windows 2x, and the macOS jobs would have to drop to monthly or a smaller matrix.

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

## Framework Versions

`adapters/ruby/rails` is tested on two dependency sets, each pinned by its lockfile: the oldest Rails it
supports, on Rack 2 (`just test`), and Rails 8 on Rack 3 (`just test-rails8`).

The Rails specs' dummy app loads the defaults of the Rails it runs on. They stub the tunnel
(`connected?`, `handle_request`), so the WebSocket path (hijack, the connection) runs only in the
Rack adapter's own specs, on Rack 3 and Puma, never under Rails; on Rack 2 only what the Rails
specs reach runs (the middleware passing requests on, header extraction, response shaping). The other
Rails versions the gemspec allows are not covered.

## Outside Systems

Outpunch has no [claims](glossary.md#claim) today and no real tier
([ADR 0004](decisions/0004-no-claims-today.md) (no claims today)).

- A fact about an outside system earns a test only if it protects real product code, and then as an
  ordinary unit, integration or system test that runs in CI, with no third-party site. A fact a simple test
  can settle is not a claim.
- In-process libraries (tokio, axum, ws, PyO3, CPython, the Ruby VM and C API, Puma) get ordinary tests in the
  package's suite, which run on the real library in CI
  ([ADR 0003](decisions/0003-in-process-libraries-get-ordinary-tests.md) (ordinary library tests)).
- A fact taken from a library's docs is a one-line comment citing the doc URL at the code that relies on it.
- Facts we can't or won't test are [assumptions](glossary.md#assumption) in
  [spec/FINDINGS.md](../spec/FINDINGS.md).

## How CI Picks Suites

CI runs only the suites a change affects. `scripts/ci_paths.py` turns the change's paths into
[suite groups](glossary.md#suite-group), and each job runs only if its group is on; the script's
docstring lists the groups and their jobs. A shared input, or a path the mapping doesn't name, turns on
everything. A new path that needs its own suite gets a rule there and a test in `scripts/ci_paths_tests.py`.
[`ci-ok`](glossary.md#ci-ok) sums up the run.
