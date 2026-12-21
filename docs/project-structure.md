# Project Structure

## Rust Crates

```
crates/
  outpunch/              # Core library — protocol types, request matching, auth, connection handling
  outpunch-axum/         # Axum server adapter — thin bridge between axum HTTP/WS and core
  outpunch-client/       # Client library — WebSocket tunnel client with HTTP forwarding
  outpunch-sim/          # Local simulator (`just sim`); not published
```

All four are workspace members in the root `Cargo.toml`, with the Python and Node bindings. The core has zero framework dependencies. The adapter and client depend on the core via path dependency.

## Language Bindings

Each language binding lives in `bindings/<language>/` with its own package manifest, build config, and a Rust FFI crate: Python wraps `outpunch-client`, Node wraps the core (`outpunch`), Ruby wraps both. For Python and Node the FFI crate and package config live at the binding root (following uv/maturin and Napi-RS conventions); Ruby's crate is in `ext/outpunch/`.

```
bindings/
  python/                      # Python client binding
    Cargo.toml                 # PyO3 FFI crate (workspace member)
    pyproject.toml             # uv + Maturin config
    justfile                   # build/dev/test commands
    src/
      lib.rs                   # PyO3 glue code
      lib_tests.rs             # Rust-side unit tests
      outpunch/                # Python package
        __init__.py            # Re-exports from _core
        _core.pyi              # Type stubs for editors
        py.typed               # PEP 561 marker
    tests/
      unit/test_config.py      # Python unit tests
      integration/test_run.py  # Python integration tests

  node/                        # Node.js server binding
    package.json
    Cargo.toml                 # Napi-RS crate (workspace member)
    src/lib.rs                 # OutpunchServer, OutpunchConnection
    js/                        # http.Server adapter (server.ts), Vite plugin (vite.ts)
    tests/                     # integration/, system/ (vitest)

  ruby/                        # Ruby binding (client + core server)
    outpunch-ruby.gemspec
    ext/outpunch/Cargo.toml    # Magnus crate (outside the workspace)
    ext/outpunch/src/lib.rs
    spec/                      # unit/, integration/ (RSpec)

adapters/
  ruby/rack/                   # outpunch-ruby-rack: Rack server adapter, on outpunch-ruby
  ruby/rails/                  # outpunch-ruby-rails: Rails engine, on the Rack adapter
```

### How it works

Each binding has two layers:

1. **Rust FFI crate** — uses the language-specific FFI tool (PyO3, Napi-RS, Magnus) to expose outpunch's types and functions to the target language. The Python and Node crates are workspace members, so `cargo build` covers them; all three use path dependencies on the crates they wrap.

2. **Language-native package** — the files users actually install (`pyproject.toml`, `package.json`, `.gemspec`). The language's build tooling compiles the FFI crate into a native extension as part of the package build.

### FFI tools per language

| Language | FFI Tool | Async Bridging | Package Tool |
|----------|----------|----------------|--------------|
| Python | PyO3 + pyo3-async-runtimes | Rust async fn → Python awaitable | Maturin → PyPI |
| Node.js | Napi-RS | Rust async fn → JS Promise | @napi-rs/cli → npm |
| Ruby | Magnus + rb-sys | Manual reactor pattern (GVL release + channel) | rb-sys → RubyGems (precompiled for `x86_64-linux`, compiled on install elsewhere) |

### Build and release

Each language has its own test suite (in that language), but every package is released together
at one shared version from a single workflow. See [releasing.md](releasing.md).

The Rust workspace builds everything together (`cargo build`, `cargo test`), but language-specific builds are handled by their respective toolchains (Maturin, @napi-rs/cli, rake-compiler).

## Server Adapters vs Client Bindings

The client bindings (Python, Ruby) wrap the **client** — it's framework-agnostic, so a single Rust library works for every user regardless of their web framework.

**Server adapters** are different. They must integrate with the user's web framework, so each is written natively in that language: the Node http.Server adapter and Vite plugin in TypeScript, the Rack and Rails adapters in Ruby. The adapter translates framework HTTP/WS types into core types; the core logic (pending request map, auth, protocol) runs in Rust, called through the language's binding (Node, Ruby).

```
Server side:  framework-native adapter → language binding (via FFI) → outpunch core (Rust)
Client side:  language binding (via FFI) → outpunch-client (Rust)
```

## Documentation

```
docs/
  product.md             # Product overview, protocol spec, auth model
  architecture.md        # Crate design, core principles, adapter pattern
  project-structure.md   # This file
  testing.md             # Testing strategy
  testing-holes.md       # Known coverage gaps
  logging.md             # Logging conventions and event catalog
  phases.md              # Implementation phases
  future.md              # Future work and open questions
  open-questions.md      # Questions for the user, with their resolutions
  glossary.md            # Term definitions
  javascript-frameworks.md # JS server adapter strategy
  releasing.md           # Cutting a release
  registries.md          # Where each package is published
  distributed.md         # Open question: several server instances
  tunnel-proxy.md        # Original design doc
  decisions/             # Architecture decision records (ADRs)
  research/              # Dated research and audit records
spec/                    # TLA+ models, requirements and findings (spec/README.md)
```
