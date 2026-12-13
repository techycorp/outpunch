# AGENTS.md

Outpunch is a reverse WebSocket tunnel proxy written in Rust. It lets you expose services on a private network through a public-facing server without opening inbound ports. A client on the private network connects outbound via WebSocket to the server, which relays HTTP requests through the tunnel and returns responses. The core is a framework-agnostic Rust library that handles all tunnel logic — protocol parsing, request/response coordination, connection state, authentication — through plain types and message channels, with no dependency on any web framework or WebSocket library.

The project ships a standalone server binary, a standalone client binary, and thin server framework adapters (axum first) that translate between a web framework's types and the core. Language bindings for the client use per-language FFI tools (PyO3 for Python, Napi-RS for Node.js, Magnus for Ruby) rather than a single generator — each gets a thin wrapper, not a reimplementation.

## Commands

- `just check`: `cargo check`, the legacy claims check (`vending-machine check`) and `just ratchet` (the nmax assumption ratchets, Rust, Python, TypeScript and Ruby; the Rust one builds the pinned `nmax` CLI into `target/nmax-cli/` on first use; the TypeScript one needs Node 24 or later, `npm ci` in `bindings/node`, and builds the addon first) and `just test-scripts` (the tests of `scripts/ci_paths.py`). CI runs more: `cargo test`, `just lint` (fmt, clippy with warnings as errors) and each binding's suite.
- CI runs only the suites a change affects: `scripts/ci_paths.py` maps the changed paths to suite groups (its docstring lists them; docs, `spec/` and agent instructions run none; `crates/`, shared inputs and unmapped paths run all). `ci-ok` is the one check that sums up the run. A new path that needs its own suite gets a rule there, with a test in `scripts/ci_paths_tests.py`.
- `just test` (Rust); `just test-all` (Rust, Python, Node).
- Python's nmax dev dependency installs only where nmax 0.6.0 has wheels (macOS arm64, manylinux x86_64 and aarch64; no sdist), so `uv sync --group dev` in `bindings/python` fails on Intel macOS and musl Linux (Windows leaves it out by marker).
- Ruby, using the Ruby pinned in `mise.toml`: `just test` in `bindings/ruby` (compiles the extension first), `adapters/ruby/rack` and `adapters/ruby/rails`.
- Node: `npx vitest run --project fast` in `bindings/node` (the claim files are left out below Node 24 and on Windows); `--project real` is the real tier, run through `just real`.
- `just ratchet`: nmax's assumption ratchet per language; each `nmax-assumptions` count file must match the assumptions declared (the Cargo workspace root, `bindings/python`, `bindings/node`, `bindings/ruby`, `adapters/ruby/rack`). `just ratchet-rust`, `just ratchet-python`, `just ratchet-ts`, `just ratchet-ruby` for one language.
- `just real`: the real tier, every claim run against the real subject (local only, never in CI; the TLS and Heroku ones need network, and TypeScript's source claim fetches one nodejs.org page). `just real-rust`, `just real-python`, `just real-ts`, `just real-ruby` for one language.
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

Facts the code relies on about outside systems (tokio, rustls, Puma, Ruby's C API, Heroku, the build images) are claims, listed in `vendor-claims.toml` and checked with `just vendor-claims` (part of `just check`). Their real-tier tests run locally, on demand, with `just real`, never in CI. 16 claims are untested: the 14 the 2026-12-07 triage turned into assumptions, plus 2 recorded as `observed`. `vending-machine check` runs only locally (`just check`), not in CI, so manifest drift isn't caught there. nmax is the successor to `techycorp/vending-machine` (see its README, "Roadmap"); its clause milestone adds per-clause wrong worlds and async test bodies. Which claims get rewritten, and what each waits on (mostly that milestone), is in [docs/research/2026-12-06-claim-audit.md](docs/research/2026-12-06-claim-audit.md#what-happens-next).

## Documentation

- [docs/product.md](docs/product.md) — Product overview, deployment modes, protocol spec, authentication model, integration strategy
- [docs/architecture.md](docs/architecture.md) — Crate structure, core design (why it exists, plain types, channel-based WS interface), server framework adapter pattern, dependencies
- [docs/testing.md](docs/testing.md) — Testing strategy: adapter conformance suite, core unit tests, integration tests, failure/edge cases, fuzz testing
- [docs/logging.md](docs/logging.md) — Logging conventions: `tracing` in libraries, subscriber in binaries, format, levels, never-log list, event catalog
- [docs/glossary.md](docs/glossary.md) — Term definitions: core, server framework adapter, tunnel client, tunnel request/response, standalone/embedded modes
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
