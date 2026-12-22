# Outpunch — Testing Coverage Gaps

Known gaps in automated test coverage and why they exist.

## Adapter Bridge Loop: a Failed Socket Write

`crates/outpunch-axum/src/lib.rs`, `handle_ws`'s write task

When `ws_sink.send` returns an error, the write task logs `socket write failed` and closes the
connection. That needs the client's TCP connection to drop at exactly the moment the server is
writing a message, a network-level race no test triggers deterministically, and no test asserts
this branch. (The read task's other branches are tested: Ping and Pong frames call `heartbeat`,
`pinging_client_stays_registered`; the `_ => {}` catch-all ignores binary frames,
`client_sending_binary_frame_is_ignored` in `tests/integration/router.rs`.)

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

## F7 Write Timeout Under Puma's Own TLS

`adapters/ruby/rack/lib/outpunch/rack/connection.rb`

The Rack adapter's write timeout ([F7](../spec/FINDINGS.md#f7-a-client-that-stays-connected-but-stops-reading-makes-server-memory-grow-without-limit))
writes to the hijacked socket with `write_nonblock` and waits with `wait_writable` until a deadline
(`write_within`, lines 90-100). When Puma terminates TLS itself (an `ssl://` bind), the hijacked IO
is a `Puma::MiniSSL::Socket`: `MiniSSL::Server#accept` wraps each accepted socket in one (Puma
8.0.2, `lib/puma/minissl.rb:424-429`) and `full_hijack` hands over the client's IO
(`lib/puma/client.rb:142-145`). Its `write_nonblock` just calls `write`
(`lib/puma/minissl.rb:159-161`), which writes to the TCP socket with a blocking `@socket.write`
(`minissl.rb:120-141`). So against a client that stopped reading, the write blocks, never returns
`:wait_writable`, and the timeout silently doesn't apply.

It matters only when TLS terminates at Puma, not at a proxy or router in front (Heroku's router
terminates TLS, so the dyno sees plain TCP). The Ruby extension's outgoing-queue check still closes
such a connection (see Limitations in `docs/logging.md`). No test runs the adapter behind Puma's own
TLS.

## Axum Tests on Loopback TCP and the Wall Clock

`crates/outpunch-axum/src/lib_tests.rs`

`slow_reading_client_does_not_lose_requests`, `timed_out_requests_are_not_delivered_later` and
`socket_of_a_finished_connection_closes_even_if_the_client_never_reads` run on in-memory pipes under a
paused clock ([testing.md](testing.md#failure-and-edge-case-tests)), so none of them exercises the
kernel's socket buffers (unverified there: backpressure from a real TCP socket, and the kernel
resetting a socket the server dropped). That backpressure is still exercised, with wall-clock timing
that a loaded machine can upset, by `client_that_stops_reading_is_disconnected` (F7, stopped reader);
`silent_client_is_evicted` and `pinging_client_stays_registered` also wait on the wall clock. Moving
them onto the in-memory harness is in [future.md](future.md#loose-ends).

`client_that_stops_reading_is_disconnected` opens about 200 loopback connections and pushes about
50 MB per run. Several copies of the suite running at once on one macOS machine run out of local ports
(EADDRNOTAVAIL, os error 49) or kernel buffer memory (ENOBUFS, 55), and the uploads fail (34/60 runs
with six concurrent copies and four such tests; 0/20 with one copy under heavy CPU load, 2026-12-13).
Run one copy at a time; this is a machine limit, not a defect.

## RunDropOther.cfg's Added Invariants (unverified)

`spec/RunDropOther.cfg`

`NoTimeoutAfterDisconnect` and `NoPendingOnFinishedConn` were added to this config (2026-12-21) by
reading only, from a hand trace of `RunDropped` and `Cleanup` in `spec/Tunnel.tla`; TLC has not run
it since. Only `just tla-all` checks it (about 3 hours for this config alone), which no weekly job
runs, so it stays unverified until someone runs that locally.

## Mutation Check Baselines (unverified)

`scripts/tla/mutants`, run weekly by `.github/workflows/slow.yml`'s `tla` job

Before planting its bugs, the mutation check runs each mutated config's unmutated model
exhaustively (9 runs, liveness included). Neither their results nor their duration have been
measured: no TLC run has happened since the baseline was added (2026-12-21). `DrainDeath.cfg`'s
liveness run may take over an hour, so the job's timeout is 350 minutes; the first weekly run
measures it.

## Raw Request Target Under Puma (unverified)

`adapters/ruby/rails/app/controllers/outpunch/tunnel_controller.rb`, `raw_path`

The Rails request specs build the request with Rack's mock environment, whose `PATH_INFO` is the
undecoded path, and the controller reads it through Rails' `ORIGINAL_FULLPATH`. That Puma also leaves
`PATH_INFO` and `QUERY_STRING` undecoded was seen once, by hand, with Puma 6.6.1 on 2026-12-21
(`/outpunch/svc/files/a%2Fb/..%2Fx//y/?q=a%26b&a[]=1` arrived as sent); no test runs the adapter
under Puma. The client's climb check also rests on how local services read a path (one decoding,
`/` and `\` as separators); a service that decodes twice is not covered.

## Headers Under Puma (unverified)

`adapters/ruby/rails/app/controllers/outpunch/tunnel_controller.rb`, `render_tunnel_result`, `to_a`

The Rails request specs run without an app server, through Rack's mock request and response. Three
things they cannot show are unverified: that Puma joins a repeated request header into one env value
(so Rails sends one pair for it); that Puma writes each value of a repeated response header (a Rack 3
array, or Rack 2's newline-joined string) as its own line; and that Puma keeps the controller's
`Content-Length` on a `HEAD` response. The mock response recomputes `Content-Length` from the body,
so the spec for a length that does not match the body calls the Rails app directly. The controller's
`to_a`, which puts the local service's `Cache-Control` back after Rails rewrites it, overrides an
undocumented (`:nodoc:`) method of `ActionController::Metal`; the specs show it works on Rails 7.0
and 8.1 only.
