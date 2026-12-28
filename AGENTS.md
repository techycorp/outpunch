# AGENTS.md

Outpunch is a reverse WebSocket tunnel proxy: it exposes services on a private network through a public server without opening inbound ports. The core is a framework-agnostic Rust library with no web framework or WebSocket library dependency. Server framework adapters and language bindings are thin wrappers around it, never reimplementations.

## Commands

`just --list` shows the recipes. Each binding and Ruby adapter has its own justfile (`just test` in its folder).

- `just check` is the gate, fast tier only: Rust and the repo's scripts. Per-change CI adds each binding's fast suite, on Linux. Anything a merge, deploy or install requires is this tier.
- Slow tiers are the `just slow-*` recipes, run on request; [`slow.yml`](.github/workflows/slow.yml) runs weekly the ones GitHub can ([docs/testing.md](docs/testing.md), "Tiers").
- **Don't wait for macOS on GitHub.** Merge and finish your work. If a macOS job fails, or finds no machine, whoever works
  here next sees it and deals with it.
- CI runs only the suites a change affects: `scripts/ci_paths.py` maps the changed paths to [suite groups](docs/glossary.md#suite-group). A new path that needs its own suite gets a rule there, with a test in `scripts/ci_paths_tests.py`.
- `bindings/node`: a fresh checkout needs `npm ci` first.
- `bindings/ruby` is a Cargo workspace of its own, which the root's `just check` doesn't cover; `just clippy` there lints it.
- `adapters/ruby/rails`: `just test-rails8` runs the specs on the second dependency set ([docs/testing.md](docs/testing.md), "Framework versions").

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
`python scripts/version.py bump <version>`. See [docs/releasing.md](docs/releasing.md).

### License

Every published package ships a copy of the root `LICENSE`. Edit only the root one, then run `just license-sync`.

### Imports

Node tests reach the source through package.json's `#js/*` and `#index.js`. The code we ship must use neither: the npm package leaves out `js/`, so `#js/*` resolves only in this repo.

### Dependencies

Never hand-edit the dependency sections of a manifest; use the package manager, removals included.

### TLS

All Rust code uses rustls. `native-tls` and OpenSSL stay out of the Linux dependency tree, so prebuilt packages don't depend on the OpenSSL of the machine they land on.

- Pass the crypto provider explicitly when building a TLS config. Never rely on or install the process-wide rustls default: the client runs inside other people's host processes.
- Verify certificates with `rustls-platform-verifier` (system roots), not bundled roots, so custom and corporate CAs keep working.
- TLS 1.0 and 1.1 endpoints are unsupported.
- TLS fixes reach users only through our releases: a TLS advisory means a new release of every package.

### Claims

Outpunch has no claims and no nmax ([ADR 0004](docs/decisions/0004-no-claims-today.md) (no claims today)). An integration with a remote system our tests can't run reopens the question. How facts about outside systems are tested or recorded instead: [docs/testing.md](docs/testing.md), "Outside Systems"; assumptions are in [spec/FINDINGS.md](spec/FINDINGS.md).

## Stackrat

Outpunch's tasks, questions and decisions are run on Stackrat. Its file, `.stackrat`, is git-ignored because Stackrat has no public side yet, so a new clone or worktree doesn't have it. Rethink this when Stackrat has a public side.

## Documentation

- `docs/`: start with [product.md](docs/product.md) (what outpunch does, the wire protocol) and [architecture.md](docs/architecture.md). Terms are in [glossary.md](docs/glossary.md); the backlog is [future.md](docs/future.md).
- [docs/logging.md](docs/logging.md): what may be logged and how, and the event catalog. A new event is added there first.
- `docs/decisions/`: ADRs. `docs/research/`: dated research.
- `spec/`: TLA+ models of the core, the axum adapter and the Ruby binding. A change to modeled code follows "Keeping models in step with the code" in [spec/README.md](spec/README.md).
