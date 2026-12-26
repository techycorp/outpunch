# Project Structure

The directory tree and the FFI tool of each language are in [architecture.md](architecture.md#crate-structure).

## Language Bindings

Each language binding lives in `bindings/<language>/` and has two layers:

1. **Rust FFI crate**: exposes outpunch's types and functions to the language. Python's wraps `outpunch-client`, Node's wraps the core (`outpunch`), Ruby's wraps both.
2. **Language-native package**: what users install. The language's build tooling (Maturin, `@napi-rs/cli`, rb-sys with rake-compiler) compiles the FFI crate into a native extension as part of the package build.

For Python and Node the FFI crate and package config live at the binding root (following uv/maturin and Napi-RS conventions), and the crate is a member of the root Cargo workspace. Ruby's crate is in `ext/outpunch/`, in a workspace of its own, so the root's `cargo build` and `cargo test` don't cover it.

## Server Adapters vs Client Bindings

The client bindings (Python, Ruby) wrap the **client**, which is framework-agnostic: one Rust library works for every user, whatever their web framework.

**Server adapters** must integrate with the user's web framework, so each is written natively in its language. The adapter translates the framework's HTTP and WebSocket types into core types; the core logic runs in Rust, called through the language's binding.

```
Server side:  framework-native adapter → language binding (via FFI) → outpunch core (Rust)
Client side:  language binding (via FFI) → outpunch-client (Rust)
```
