# AGENTS.md

Outpunch is a reverse WebSocket tunnel proxy written in Rust. It lets you expose services on a private network through a public-facing server without opening inbound ports. A client on the private network connects outbound via WebSocket to the server, which relays HTTP requests through the tunnel and returns responses. The core is a framework-agnostic Rust library that handles all tunnel logic — protocol parsing, request/response coordination, connection state, authentication — through plain types and message channels, with no dependency on any web framework or WebSocket library.

The project ships a standalone client binary and thin server framework adapters (axum first) that translate between a web framework's types and the core; a standalone server binary is planned ([docs/future.md](docs/future.md#standalone-server-binary)). Language bindings use per-language FFI tools (PyO3 for the Python client, Napi-RS for the Node.js server, Magnus for Ruby's client and server) rather than a single generator — each gets a thin wrapper, not a reimplementation.

## Commands

- `just check`: the gate, fast tier only: `just test-scripts` (the tests of `scripts/ci_paths.py`, `scripts/package_files.py`, `scripts/deep_imports.py`, `scripts/version.py` and `scripts/tla/mutants`, the last with a fake TLC), `just lint` (fmt, clippy with warnings as errors, also on the core with its `host-logging` feature, and the [import check](#imports)) and `just test` (`cargo test`, plus the core's `host-logging` tests, which no other root build turns on). Anything a merge, deploy or install requires is this tier. Per-change CI adds each binding's fast suite, on Linux.
- Slow tiers are separate `just slow-*` recipes, run on request ([docs/testing.md](docs/testing.md), "Tiers"): `slow-system-node`, `slow-license`, `slow-ruby-gems`, `slow-tla` (mutants and traces), `slow-tla-all` (every model, about 5 hours), `slow-ignored`, and `slow-all`. [`.github/workflows/slow.yml`](.github/workflows/slow.yml) runs them weekly (cron, plus `workflow_dispatch`), never on push or pull request, along with the fast suites on macOS and Windows (its steps mirror the recipes and can differ in detail); `slow-tla-all` and `slow-ignored` stay local. The repo is public, so runner minutes are free; estimates if it goes private: [docs/testing.md](docs/testing.md), "Tiers".
- CI runs only the suites a change affects: `scripts/ci_paths.py` maps the changed paths to [suite groups](docs/glossary.md#suite-group) (its docstring lists them; docs, `spec/` and agent instructions run none; a `LICENSE` or a published package's README runs only the seconds-long `package-files`; `crates/`, shared inputs and unmapped paths run all). [`ci-ok`](docs/glossary.md#ci-ok) sums up the run; it is not a required check (`master` has no branch protection). A new path that needs its own suite gets a rule there, with a test in `scripts/ci_paths_tests.py`.
- `just test` (Rust); `just test-all` (Rust, Python, Node).
- Ruby, using the Ruby pinned in `mise.toml`: `just test` in `bindings/ruby` (the extension's Rust unit tests, then compiles it and runs the specs; `just clippy` there lints the extension, a Cargo workspace of its own), `adapters/ruby/rack` and `adapters/ruby/rails`; `just test-rails8` in `adapters/ruby/rails` runs its specs on the second dependency set, Rails 8.1 on Rack 3 ([docs/testing.md](docs/testing.md), "Framework versions").
- Node: `just test` in `bindings/node` (builds the addon, then the unit and integration tests; `just test-system` runs the system tests); a fresh checkout needs `npm ci` there first.
- `just license-check`: builds or packs every published package and checks it ships the root `LICENSE` (the weekly workflow's `license-shipped` job).
- `just clean`: wipes all build output (Rust targets, TLC runs, built extensions, gems, JS output); keeps `.venv` and `node_modules`.
- `just tla-all`, `just tla-mutants`, `just tla-traces`: the TLA+ checks ([spec/README.md](spec/README.md)); the weekly workflow runs the last two.

## Conventions

### Test files are separate from source files

Unit tests go in `_tests.rs` files next to the source, not inline. This allows opening tests and code side-by-side in editor tabs.

```
src/
  protocol.rs           # code
  protocol_tests.rs     # tests
```

The source file links to the test file at the bottom:
```rust
#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
```

### Versions

Every package in every language shares one version. Never edit a version by hand: run
`python scripts/version.py bump <version>`, which updates every package and lockfile; CI runs
`python scripts/version.py check`. See [docs/releasing.md](docs/releasing.md).

### License

Every published package ships the root `LICENSE` through a copy in its own directory. Edit only the root `LICENSE`, then run `just license-sync`; the weekly workflow's `license-shipped` job builds or packs each package and fails if one ships no `LICENSE` or a different one.

### Imports

An import climbs at most one level; past that, use a fully qualified name. `scripts/deep_imports.py` (part of `just lint` and CI's `release-guard`) fails otherwise. Its docstring says what each language allows; its `ALLOWED` lists the exceptions and why. Node tests reach the source through package.json's `#js/*` and `#index.js`. The code we ship must use neither: the npm package leaves out `js/`, so `#js/*` resolves only in this repo.

### Dependencies

Always use the package manager (`cargo add`, `cargo remove`, `uv add`, `npm install`) to manage dependencies. Never hand-edit dependency sections in manifest files.

### TLS

All Rust code uses rustls. `native-tls` and OpenSSL stay out of the Linux dependency tree, so prebuilt packages don't depend on the OpenSSL of the machine they land on.

- Pass the crypto provider explicitly when building a TLS config. Never rely on or install the process-wide rustls default: the client runs inside other people's host processes.
- Verify certificates with `rustls-platform-verifier` (system roots), not bundled roots, so custom and corporate CAs keep working.
- TLS 1.0 and 1.1 endpoints are unsupported.
- TLS fixes reach users only through our releases: a TLS advisory means a new release of every package.

CI fails if `openssl`, `openssl-sys` or `native-tls` appears in a lockfile.

### Claims

Outpunch has no [claims](docs/glossary.md#claim) today, and no nmax ([ADR 0004](docs/decisions/0004-no-claims-today.md)). Claims are for remote or third-party systems the product relies on that our tests can't run and that are worth testing; none is worth it today, and a future integration of that kind reopens the question.

- A fact about an outside system earns a test only if it protects real product code, and then as an ordinary unit, integration or system test that runs in CI, with no third-party site. A fact a simple test can settle is not a claim. In-process libraries (tokio, axum, ws, PyO3, the Ruby VM and C API, Puma) get ordinary tests ([ADR 0003](docs/decisions/0003-in-process-libraries-get-ordinary-tests.md)).
- A library fact worth recording is a one-line comment citing the doc URL at the code that relies on it.
- Facts we can't or won't test are [assumptions](docs/glossary.md#assumption) in [spec/FINDINGS.md](spec/FINDINGS.md): 3 today, Heroku's router (C36, C37, under F8) and tokio's `Mutex` after a cancelled `lock()` (C21, under F2).
- Layout: [docs/testing.md](docs/testing.md). What happened to the old claims: [the claim audit's status](docs/research/2026-12-06-claim-audit.md#status-2026-12-13).

## Documentation

- [docs/product.md](docs/product.md) — Product overview, deployment modes, protocol spec, authentication model, integration strategy
- [docs/architecture.md](docs/architecture.md) — Crate structure, core design (why it exists, plain types, channel-based WS interface), server framework adapter pattern, dependencies
- [docs/testing.md](docs/testing.md) — Testing strategy: unit, integration and failure tests, the planned adapter conformance suite and fuzz tests, the per-package test layout, outside systems and assumptions, how CI picks suites
- [docs/logging.md](docs/logging.md) — Logging conventions: `tracing` in libraries, subscriber in binaries, format, levels, never-log list, event catalog
- [docs/glossary.md](docs/glossary.md) — Term definitions: core, server framework adapter, tunnel client, tunnel request/response, standalone/embedded modes, claims, assumptions, `ci-ok`
- [docs/project-structure.md](docs/project-structure.md) — Repo layout: Rust crates, language bindings directory structure, FFI tools per language, build/release strategy
- [docs/phases.md](docs/phases.md) — Implementation phases: Phase 1 (core + axum + client), Phase 2 (Python bindings), Phase 3 (JS server adapter + Vite)
- [docs/javascript-frameworks.md](docs/javascript-frameworks.md) — JS server adapter strategy: Napi-RS bindings, http.Server core, framework wrappers (Vite, Express, etc.)
- [docs/releasing.md](docs/releasing.md) — Cutting a release: lockstep version bump script, tag, what the release workflow checks and publishes
- [docs/registries.md](docs/registries.md) — Where each package is published, under which account, and how CI authenticates
- [docs/distributed.md](docs/distributed.md) — Open question: running the server across multiple instances (unreviewed analysis, no plans)
- [spec/README.md](spec/README.md) — TLA+ models (core, axum adapter, Ruby binding, multi-client design), trace validation and mutation checks: how to run them, what they check; [spec/REQUIREMENTS.md](spec/REQUIREMENTS.md) — sourced core requirements; [spec/FINDINGS.md](spec/FINDINGS.md) — what the model found
- [docs/future.md](docs/future.md) — Backlog: planned and deferred work, known limitations, feedback, the claim cleanup
- [docs/open-questions.md](docs/open-questions.md) — Product and architecture questions for the user, with their resolutions
- [docs/testing-holes.md](docs/testing-holes.md) — Known gaps in automated test coverage and why they exist
- [docs/research/2026-12-06-claim-audit.md](docs/research/2026-12-06-claim-audit.md) — Claim audit (2026-12-06), its triage, and the claim cleanup schedule ("What happens next")
- [docs/tunnel-proxy.md](docs/tunnel-proxy.md) — Original design doc with full architecture, protocol spec, and reference Ruby/Python implementation
