# Outpunch — Future Work

Things explicitly deferred from phase 1. Not prioritized — just captured so nothing is lost.

## Standalone Server Binary

A standalone `outpunch-server` binary with its own HTTP + WebSocket server. The host app reverse-proxies `/tunnel/*` to it. Useful when embedding isn't an option. Also enables Docker image and Helm chart distribution.

## Multiple Clients Per Service

The server accepts multiple client connections for the same service name and round-robins between them. This is a natural consequence of deploying multiple instances with embedded clients.

**Tradeoff**: adding any form of request distribution means outpunch takes on load balancer responsibilities. Even simple round-robin raises questions: health checks? Connection weighting? Sticky sessions? Failure detection when one client disappears? Each of these grows scope significantly.

**Alternative**: keep outpunch as one client per service. If you need multiple instances, the standalone client sits in front of a real load balancer (Traefik, nginx, HAProxy) on the private side. Outpunch is the tunnel, the load balancer is the load balancer.

This alternative only works when the instances share a private network. It does not fit the target deployment: the server on Heroku with clients for the same service in different regions, reachable only over the public internet, so there is no private side to put a load balancer on. Multiple clients per service is therefore a real requirement for that deployment. Design notes: [spec/notes/multi-client.md](../spec/notes/multi-client.md).

**Current behavior**: one client per service, newest wins. When a second client authenticates for a service, it replaces the first, and the server closes the replaced connection and fails its in-flight requests with 502. This favors fast reconnects: a client whose old socket died without the server noticing can take over immediately. Two live clients misconfigured with the same service will repeatedly displace each other, which shows up as reconnect churn in their logs and as `service registered; older connection replaced` warnings in the server's ([logging.md](logging.md#server-outpunch-outpunch-axum)).

**Open questions**:
- If it accepts multiple, is simple round-robin enough, or does that create false expectations of load balancer behavior?

## Multiple Services Per Client

A single client registers for and forwards to multiple services. Sketched in the protocol spec (`"services": [...]`, [product.md](product.md#handshake)); every outpunch client today (the CLI, Python, Ruby) registers one service per connection.

## Language Bindings

Bindings use per-language FFI tools (not UniFFI — its Node.js support is experimental and Ruby support is deprecated). The Python (PyO3) and Ruby (Magnus + rb-sys) client bindings have shipped, and the Node.js (Napi-RS) server binding with its http.Server adapter and Vite plugin.

Server-side adapters for other languages are written natively in each language:

- Ruby: `outpunch-ruby-rack` (Rack, Sinatra) and `outpunch-ruby-rails` — shipped, running on the Rust core via the native `outpunch-ruby` gem
- Python: `outpunch-asgi` (Django, FastAPI), `outpunch-wsgi` (Flask)
- Node.js: `outpunch-express`, `outpunch-hono`

## Additional Rust Adapters

`outpunch-actix`, `outpunch-warp`, etc. Each is a new adapter crate — no core changes.

## Binary WebSocket Frames

Alternative to base64-encoding binary bodies. The protocol currently uses JSON text frames with base64 for binary content. Binary WS frames would reduce overhead for large payloads (PDFs, images). Requires changes to both protocol types and the channel interface.

## TLS / mTLS

Mutual TLS for client authentication as an alternative to shared secrets. Stronger security model but more complex to configure and deploy.

## Service Authorization

Enforce which services a given client token is allowed to register for. Currently the shared secret grants access to all services. Service-level authorization would let you issue scoped tokens.

## Hot-Reload Service Configuration

The client detects changes to its service configuration file and subscribes/unsubscribes without restarting. Needs a services config file and multiple services per client first; the clients today take one service from flags, environment variables or their binding's `ClientConfig`.

## Standalone Client Distribution

Docker image, Helm chart, and pre-built binaries for the standalone client. Makes it easy to deploy the client as a sidecar or standalone container.

## Bounded Outgoing Queue

The axum, Node and Ruby adapters queue messages for a client without a limit. A client that reads slower than requests arrive, for a sustained period, makes server memory grow by roughly one request body per queued message. Since F7's fix, memory under overload is about arrival rate × request timeout, bodies included
([spec/FINDINGS.md](../spec/FINDINGS.md), F7): a sizing concern for small servers (a 512 MB dyno) with
sustained large uploads. A bounded queue that fails new requests fast (503) when full would cap it lower.

## Bound Memory Before Auth

The axum and Node adapters close a connection whose message before auth is over 8 KiB, but only after
the WebSocket library has read it whole (up to 64 MiB on axum, 100 MiB on Node), so many unauthenticated
connections at once can make the server buffer that much each. Left so
([Q13 (memory before auth)](questions/closed/Q13-memory-before-auth.md)): neither library has a supported way to
raise its limit once the peer has authenticated. When one does, set a small limit until then.

## Request Deadline in the Protocol

After a 504, a request can still reach the client and run: the one being written when its caller timed
out, and anything already in the socket buffers (F5 residual in
[spec/FINDINGS.md](../spec/FINDINGS.md)). No adapter can prevent that. Send a deadline with each request
and have the client drop requests that arrive after it. Needs a protocol change in every client.

## Client Concurrency Limit

The client forwards every tunneled request to the local service at once, with no cap. Add an optional `max_concurrent` setting so a burst can't overload a small local service.

## Trim `forward_to` When the Config Is Read

A `forward_to` with spaces at either end (`"http://h/base "`) is trimmed by the URL parser when it is
parsed alone but not when a path is joined to it, so the final-URL check in the client refuses every
request with a 400 (before the check the requests went to `/base%20/...`, already the wrong path). Trim
the value, or reject it, when `ClientConfig` is built. Also pin with a small table test that a
`forward_to` ending in `/`, an empty `raw_path` and a unicode path are forwarded.

## CLI Request Timeout Flag

The `outpunch-client` binary has no `--request-timeout` (nor `OUTPUNCH_REQUEST_TIMEOUT`), so its
forwarded requests always use `ClientConfig`'s default of 25 s; the Python and Ruby clients can set
`request_timeout`. Add the flag beside `--idle-timeout`, its default taken from `ClientConfig::default()`.

## Precompiled Ruby Gems for More Platforms

`outpunch-ruby` ships precompiled for `x86_64-linux` only (since v0.5.4), with the source gem as the fallback. Everywhere else, installing it needs a Rust toolchain. Add more platform gems (e.g. `aarch64-linux`, `arm64-darwin`) with rb-sys's cross-compilation tooling.

## Running Across Multiple Server Instances

The server only works as a single instance, because connected clients and pending requests live in one process's memory. Supporting a horizontally scaled app is an open question with no plans yet. See [distributed.md](distributed.md) for a first-pass, unreviewed analysis of the options.

## Ruby on Windows

The Ruby gems are unsupported on Windows. In CI (MSYS2/UCRT, Ruby 3.1 to 3.3) the native gem's spec run exits with code 1 after about 17 examples and prints no error, which suggests a crash in the native extension (likely the GVL-release path). Diagnose it, then add Windows to the weekly workflow (`slow.yml`).

## Ruby Client in a Forked Child on macOS

Known, pre-existing, not fixed. On macOS, a process that forks while it has other threads (any Ruby
app server with threads, e.g. clustered Puma) and then starts the client in the child can be
aborted by the Objective-C runtime: `+[...] initialize may have been in progress in another thread
when fork() was called ... Crashing instead`. The client's first Core Foundation use (likely the
system proxy lookup when it builds its HTTP client) comes after the fork. Seen in our own spec (a
forked child running `Outpunch.run` crashed in about 1 run in 3 on macOS), not in a real host; Linux
is unaffected. `OBJC_DISABLE_INITIALIZE_FORK_SAFETY=YES` avoids it. Options: initialize the Core
Foundation classes the client needs when the extension loads (before any fork), or document the
variable for macOS development.

## Claim Cleanup

No [claims](glossary.md#claim) are left ([ADR 0004](decisions/0004-no-claims-today.md)); what
happened to each: [the claim audit, "Status (2026-12-13)"](research/2026-12-06-claim-audit.md#status-2026-12-13).
Left:

- **Heroku heartbeat facts: is this worth testing at all?** C36 and C37 now live in
  [spec/FINDINGS.md](../spec/FINDINGS.md) as [assumptions](glossary.md#assumption), under F8,
  and their test (`claim_heroku`) was deleted. The user's lean (2026-12-13) is that testing them
  probably isn't worth it.
  - The heartbeat (the F8 fix: the client gives up after 75 s idle, the server evicts after 90 s)
    is our own code and is already tested locally. Testing it with outpunch deployed on Heroku
    would mostly re-test what we already know works.
  - Did we need to prove it works on Heroku for a reason? The reason was F8, the 2026-10-24
    outage. But F8's cause was our missing pong check, not Heroku.
  - How would we prove it works on Heroku specifically, without re-testing what we already
    know? Only the router is Heroku-specific. Its facts: (1) it forwards ping frames to the
    dyno, rather than answering or dropping them; (2) it passes the dyno's pong back; (3)
    missing from the assumptions today: Heroku's 55 s WebSocket idle timeout, and whether
    ping frames count as activity, given our 30 s ping interval.
  - Today: (2) is C36, resting on one run of the deleted test (2026-11-09), which couldn't tell
    whether the router or the dyno answered. (1) is C37, resting on one production observation
    (2026-11-09: 6 min registered on pings alone, past the 90 s eviction).
  - If it's ever needed, cheapest first: (a) a doc comment citing Heroku's own docs, if they
    cover ping frames and the idle timeout; (b) only if (a) is silent and it matters, a
    throwaway probe app on Heroku that we control. The dyno logs pings and answers with a
    distinguishable payload or not at all, and the client sends only pings for more than 55 s.
    That isolates the router, and costs a Heroku app.

## Model the Ruby Client's GVL Release

`spec/RubyGvl.tla` models the server-side calls, which retry a cancelled operation. The client
(`block_on_without_gvl` in `bindings/ruby/ext/outpunch/src/lib.rs`) instead resumes one long-lived
future after an interrupt that raises nothing, and drops it on one that raises. Its specs
(`bindings/ruby/spec/integration/gvl_spec.rb`) check both, plus that other threads run; a model would add the
interleavings the specs can't reach.

## Formal Model Checks in CI

`just tla-traces` (about 15 s) and `just tla-mutants` run weekly (`.github/workflows/slow.yml`); a fast subset of `spec/models.txt` should join them, and traces should run per change, so a change to
`crates/outpunch/src/server.rs` that the model does not allow fails the build. `just tla-all` takes
about 5 hours on all cores (most of it `RunDropOther.cfg` and `DrainDeath.cfg`), so it needs splitting into a fast CI set and a slow nightly set.

## Model Drift Check

`AxumBridge.tla` and `RubyGvl.tla` have no trace validation, so nothing notices when their code changes.
A check that maps code to models (`server.rs` → `Tunnel.tla`, `crates/outpunch-axum/src/lib.rs` →
`AxumBridge.tla`, `bindings/ruby/ext/` → `RubyGvl.tla`) and fails when a branch changes the code without
touching its model, unless the commit says why. See "Keeping models in step with the code" in
`spec/README.md`.


## Feedback

Raised while reviewing logs with `just sim` during the logging work (docs/logging.md).

### Stable Error Codes for Tunnel Failures

An HTTP caller cannot tell outpunch's failures apart, or from the local app's own errors:

| What happened | Status | Body |
|---|---|---|
| No client connected (core) | 502 | `{"error":"no client connected for service"}` |
| Request could not be handed to the client | 502 | `{"error":"client connection lost"}` |
| Client disconnected mid-request | 502 | `{"error":"client disconnected"}` |
| Local service unreachable, or its response cut off (client) | 502 | `{"error":"local service error: …"}` |
| The local service itself answered 502 | 502 | whatever it sent |
| Tunnel timeout | 504 | `{"error":"tunnel timeout"}` |
| Local service timed out (client) | 504 | `{"error":"local service timeout"}` |
| Rails: service offline | 502 | `"Service 'x' offline"` (the Rails adapter's own wording) |

The messages differ only in free text, and by adapter, and the log events' `reason` words are a
third vocabulary. Proposal: one stable code per failure (`not_connected`, `connection_lost`,
`disconnected`, `timeout`, `local_unreachable`, `local_timeout`), used in three places:
- an `X-Outpunch-Error: <code>` response header, set only on errors outpunch produced, so its
  presence alone means "tunnel, not app" (non-breaking);
- a `code` field in the JSON error body;
- the `reason` of the matching log events, so a caller's error lines up with a log line.

Every adapter maps its errors onto the same codes (Rails' catch-all included).

### A Killed Client Looks Like a Clean Close

When a client process dies (SIGKILL, crash), the server logs `connection closed reason=closed`, the
same as a client that disconnected on purpose: the core only sees its incoming channel end. The axum
adapter knows how the socket ended (a close frame, a reset, end of stream) and could pass that on,
for example as `reason=client_closed` versus `reason=socket_lost`.

### Logging in the Other Languages

The Rust crates and the Ruby packages follow docs/logging.md; Python and Node do not yet. Neither has
a user who needs it today.
- **Python:** route the client's events into Python's `logging` instead of the stderr fallback.
- **Node:** decide how server events reach the host (it logs nothing today, including WebSocket
  protocol errors, which close the connection silently); stop swallowing `connection.run()`
  failures (`.catch(() => {})` in `bindings/node/js/server.ts`).

### A Stalled Client's Close Says `closed`

After the axum adapter's write timeout, the server logs `connection closed reason=closed`, right
after the `client stopped reading` warning. Same cause as "A Killed Client Looks Like a Clean
Close": adapters cannot pass the core a reason when they close a connection.

### Loose Ends

- A 1xx status sent by the client is written by the Node adapter as the final response.
- Rails under Puma sends `Content-Length: 0` on a `HEAD` and a 304 when the local service sent none.
- A 204 whose response message has a body goes out with a `Content-Length` and no body on axum and
  Node, and over HTTP/2 axum adds `content-length: 0` to an empty 204. Compliant callers ignore both.
- The Python binding's local venv has a stale `pytest` script (it points at the repo's old path), so
  `uv run pytest` fails locally; `uv run python -m pytest` works. CI builds a fresh venv.
- GitHub Actions warns that `actions/checkout@v4`, `setup-node@v4`, `setup-python@v5`,
  `upload-artifact@v4` and `astral-sh/setup-uv@v4` target the deprecated Node 20.
- No test reliably asserts the F5 drop event (`dropped request whose caller was already answered`):
  whether a stale request reaches the front of the queue before the connection closes depends on
  timing. A deterministic test needs a way to hold a stale request in the write queue.
- `CHANGELOG.md` writes `## Unreleased` and has no link references, where Keep a Changelog writes
  `## [Unreleased]` with links at the bottom; `README.md`'s License section says only "MIT".
- [`ci-ok`](glossary.md#ci-ok) is not a required status check: `master` has no branch protection
  and no rulesets. Recommended: require `ci-ok` on `master`.
- Move the outpunch-axum tests that still use loopback TCP and the wall clock onto the in-memory,
  paused-clock harness (`Network` in `lib_tests.rs`): `client_that_stops_reading_is_disconnected`
  (F7, stopped reader), `silent_client_is_evicted` and `pinging_client_stays_registered`. Each then
  passes on a loaded machine and opens no loopback connections; the kernel-buffer backpressure the
  first exercises needs another home first ([testing holes](testing-holes.md#axum-tests-on-loopback-tcp-and-the-wall-clock)).
- Open questions also live outside `docs/open-questions.md`: `docs/future.md` (Multiple Clients Per
  Service), `docs/product.md` and `spec/notes/multi-client.md`.
- `wait_s` and `idle_s` log whole seconds, so a sub-second timeout (tests, short `just sim` runs) logs
  `0`.
