# AGENTS.md

Outpunch is a reverse WebSocket tunnel proxy written in Rust. It lets you expose services on a private network through a public-facing server without opening inbound ports. A client on the private network connects outbound via WebSocket to the server, which relays HTTP requests through the tunnel and returns responses. The core is a framework-agnostic Rust library that handles all tunnel logic — protocol parsing, request/response coordination, connection state, authentication — through plain types and message channels, with no dependency on any web framework or WebSocket library.

The project ships a standalone server binary, a standalone client binary, and thin server framework adapters (axum first) that translate between a web framework's types and the core. Language bindings for the client use per-language FFI tools (PyO3 for Python, Napi-RS for Node.js, Magnus for Ruby) rather than a single generator — each gets a thin wrapper, not a reimplementation.

## Commands

- `just check`: `cargo check`, the legacy claims check (`vending-machine check`), `just ratchet` and `just test-scripts` (the tests of `scripts/ci_paths.py`). A fresh checkout needs `vending-machine` installed, `npm ci` in `bindings/node` (Node 24 or later; `ratchet-ts` builds the addon itself, and without `node_modules` fails and says to run `npm ci`; the Node real tier needs `just build-node` too), and Ruby through mise (the version in `mise.toml`) with the Gemfiles' gems installed; the Rust ratchet builds the pinned `nmax` CLI into `target/nmax-cli/` on first use. CI runs more: `cargo test`, `just lint` (fmt, clippy with warnings as errors) and each binding's suite.
- CI runs only the suites a change affects: `scripts/ci_paths.py` maps the changed paths to [suite groups](docs/glossary.md#suite-group) (its docstring lists them; docs, `spec/` and agent instructions run none; `crates/`, shared inputs and unmapped paths run all). [`ci-ok`](docs/glossary.md#ci-ok) sums up the run; it is not a required check (`master` has no branch protection). A new path that needs its own suite gets a rule there, with a test in `scripts/ci_paths_tests.py`. The claims' fast tier runs inside each suite; `just ratchet` and `vending-machine check` run only locally, not in CI.
- `just test` (Rust); `just test-all` (Rust, Python, Node).
- Python's nmax dev dependency installs only where nmax 0.6.0 has wheels (macOS arm64, manylinux x86_64 and aarch64; no sdist), so `uv sync --group dev` in `bindings/python` fails on Intel macOS and musl Linux (Windows leaves it out by marker).
- Ruby, using the Ruby pinned in `mise.toml`: `just test` in `bindings/ruby` (compiles the extension first), `adapters/ruby/rack` and `adapters/ruby/rails`.
- Node: `just test` in `bindings/node` (builds the addon, then `npx vitest run --project fast`; the claim files are left out below Node 24 and on Windows); `--project real` is the real tier, run through `just real` or `just real-ts`, which don't build the addon: run `just build-node` first.
- `just ratchet`: nmax's assumption ratchet per language; each `nmax-assumptions` count file must match the assumptions declared (the Cargo workspace root, `bindings/python`, `bindings/node`, `bindings/ruby`, `adapters/ruby/rack`). `just ratchet-rust`, `just ratchet-python`, `just ratchet-ts`, `just ratchet-ruby` for one language.
- `just real`: the [real tier](docs/glossary.md#real-tier), every claim run against the real subject (local only, never in CI; the TLS and Heroku ones need network, and TypeScript's source claim fetches one nodejs.org page). `just real-rust`, `just real-python`, `just real-ts`, `just real-ruby` for one language. Without `OUTPUNCH_HEROKU_WS_URL`, `just real-rust` prints `claim_heroku NOT RUN` and still exits 0.
- `just license-check`: builds or packs every published package and checks it ships the root `LICENSE` (CI's `license-shipped` job).
- `just clean`: wipes all build output (Rust targets, TLC runs, built extensions, gems, JS output); keeps `.venv` and `node_modules`.
- `just tla-all`, `just tla-mutants`, `just tla-traces`: the TLA+ checks ([spec/README.md](spec/README.md)).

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

Every published package ships the root `LICENSE` through a copy in its own directory. Edit only the root `LICENSE`, then run `just license-sync`; CI's `license-shipped` job builds or packs each package and fails if one ships no `LICENSE` or a different one.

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

Facts the code relies on about outside systems (tokio, axum, ws, Puma, Ruby's C API, PyO3, rustls, Heroku, the build images) are [claims](docs/glossary.md#claim).

- Declared in code with nmax 0.6.0 in each package's `tests/claims/` (Ruby `spec/claims/`), checked by `just ratchet` (in `just check`); the real tier is `just real` or `just real-<lang>`. Layout and tiers: [docs/testing.md](docs/testing.md).
- The [network group](docs/glossary.md#network-group) (rustls against badssl.com, Heroku, ruby-builder, rb-sys-dock) is still in the [legacy manifest](docs/glossary.md#legacy-manifest), `vendor-claims.toml` (13 claims), checked by `vending-machine check` (`just vendor-claims`) until it moves to nmax.
- 25 facts are untested: 17 [assumptions](docs/glossary.md#assumption) (7 on nmax, per the `nmax-assumptions` count files: workspace root 4, `bindings/python` 1, `bindings/node` 1, `adapters/ruby/rack` 1, `bindings/ruby` 0; and the legacy manifest's 8 `unverified` and 2 `observed`), plus 8 nmax source claims, backed by quotes only (Python 7, in `bindings/python/tests/claims/test_claim_signal_check.py`; Node 1, in `bindings/node/tests/claims/ws-send-callback.claim.test.ts`).
- What moved and what remains: [the claim audit's status](docs/research/2026-12-06-claim-audit.md#status-2026-12-13) and [docs/future.md](docs/future.md#claim-cleanup).

## Documentation

- [docs/product.md](docs/product.md) — Product overview, deployment modes, protocol spec, authentication model, integration strategy
- [docs/architecture.md](docs/architecture.md) — Crate structure, core design (why it exists, plain types, channel-based WS interface), server framework adapter pattern, dependencies
- [docs/testing.md](docs/testing.md) — Testing strategy: adapter conformance suite, unit, integration and failure tests, fuzz testing, the per-package test layout, claims' fast and real tiers, how CI picks suites
- [docs/logging.md](docs/logging.md) — Logging conventions: `tracing` in libraries, subscriber in binaries, format, levels, never-log list, event catalog
- [docs/glossary.md](docs/glossary.md) — Term definitions: core, server framework adapter, tunnel client, tunnel request/response, standalone/embedded modes, claims, tiers, ratchet, `ci-ok`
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
