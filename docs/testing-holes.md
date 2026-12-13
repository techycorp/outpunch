# Outpunch — Testing Coverage Gaps

Known gaps in automated test coverage and why they exist.

## Adapter Bridge Loop (3 lines)

`crates/outpunch-axum/src/lib.rs`

These are defensive `break` statements in the WebSocket bridge loop that fire during connection teardown races. They're correct but hard to trigger deterministically in tests.

- **Line 115** — `incoming_tx.send` fails. The core dropped its receiver (i.e., `handle_connection` returned) while the read bridge is still pulling messages from the WebSocket. Only happens during shutdown when the core finishes before the bridge loop does.

- **Line 119** — `_ => {}` catch-all for WS frame types that aren't Text or Close (e.g., Ping, Pong). These are handled at the WebSocket protocol level by tungstenite before reaching application code, so this branch effectively never fires in practice.

- **Line 128** — `ws_sink.send` fails. The client's TCP connection dropped mid-write. Requires the client to disconnect at exactly the moment the server is writing a message — a network-level race condition.

## Client Binary (thin CLI wrapper)

`crates/outpunch-client/src/main.rs` — 0% coverage

The client was refactored into a library (`lib.rs`, 92% coverage) + thin CLI wrapper (`main.rs`). The wrapper is just clap arg parsing → `ClientConfig` → `outpunch_client::run()`. Tarpaulin can't instrument the binary since it runs as a separate process, but the actual logic is tested through the library.

## Log Capture Install Window (unverified)

`crates/outpunch/src/test_capture.rs`

The first `test_capture::start` in a test process installs the global capture subscriber. tracing
registers the new dispatcher in `Dispatch::new` (tracing-core 0.1.36, `dispatcher.rs:472-479`,
called from tracing 0.1.44 `subscriber.rs:42`) before `set_global_default` marks the global
default set (`dispatcher.rs:299-327`); until then `get_global` (`dispatcher.rs:446-447`) still
returns no subscriber. A thread that registers a new log call site in that gap caches it as
"never" heard. The `rebuild_interest_cache` call in `start` repairs that, unless the thread stays
paused between computing the interest and storing it for the whole span from install to rebuild.
Only the first capture in a process can be hit; later captures install nothing.

Closing the window fully needs an installer that runs before `main` (e.g. the `ctor` crate, a new
dev dependency, not added). No deterministic test can force the pause, so this is recorded as
unverified rather than tested.

## Concurrent Copies of the Axum Slow-Reader Tests

`crates/outpunch-axum/src/lib_tests.rs`

The outpunch-axum slow-reader tests open about 700 loopback connections and push tens of MB per run.
Several copies of the suite running at once on one macOS machine run out of local ports
(EADDRNOTAVAIL, os error 49) or kernel buffer memory (ENOBUFS, 55), and the uploads fail (34/60 runs
with six concurrent copies; 0/20 with one copy under heavy CPU load, 2026-12-13). Run one copy at a
time; this is a machine limit, not a defect.
