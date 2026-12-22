# Changelog

## v0.7.0

**Upgrade servers first, then clients.** A 0.7.0 server works with a 0.6.0 client and the other way
round. The Rails hook fix below needs only the server; exact URLs, repeated headers and binary uploads
need both sides.

### Breaking changes

- **Rust: new public fields.** `IncomingRequest` and `TunnelRequest` gain `body_encoding`, `raw_path`,
  `raw_query` and `header_pairs`, and `TunnelResponse` gains `header_pairs`; code that builds them with
  every field listed must add these.
- **Request bodies over 10 MB get a 413 on Rails and Node**, which used to accept any size. Raise
  `max_body_size` (Rack and Rails configuration) or `maxBodySize` (Node) if you need more. axum answers
  413 instead of 400.
- **Rails refuses paths with a `.` or `..` segment** (400), and a one-segment URL with an extension
  (`/outpunch/svc.json`) no longer matches the route.
- **Rails: tunnelled responses are no longer forced to download.** They carry the local service's own
  headers, so a service that relied on the forced `Content-Disposition: attachment` must send it.
- **The client no longer follows the local service's redirects**; the caller gets them.
- **Python and Ruby: `run_connection` raises `RuntimeError`** when the server connection breaks, where it
  used to return. `run` still reconnects.
- **Narrower version ranges:** `railties < 9`, Node `^18.17.0 || >=20.3.0`, and vite `>=5.0.0 <9` when
  installed beside the Node package.

### Changed

- **`request` messages carry `raw_path` and `raw_query`.** Rust: `IncomingRequest` and
  `TunnelRequest` gain `raw_path` and `raw_query` (`Option<String>`), so struct literals must set
  them. Node: `handleRequest` accepts `rawPath` and `rawQuery`. Ruby: `Outpunch::Server#handle_request`
  takes them as optional 7th and 8th arguments, `Outpunch::Rack::Server#handle_request` as `raw_path:`
  and `raw_query:` keywords, and the Rails hook payload holds them. The decoded `path` and `query`
  are still sent.
- **Rails: a `before_proxy` hook that rewrites the URL is forwarded as it left it.** A new client
  forwards `payload[:raw_path]` and `payload[:raw_query]` when there is a raw path. A hook that
  changes only `payload[:path]` or `payload[:query]` and leaves the raw fields alone still has its
  way: the controller then sends no raw fields, so the client uses the decoded ones. A hook that
  changes the raw fields gets those forwarded.
- **`request` and `response` messages carry `header_pairs`**, every header in order with repeats
  kept ([ADR 0006](docs/decisions/0006-headers-as-ordered-pairs.md) (header pairs)). Rust:
  `IncomingRequest`, `TunnelRequest` and `TunnelResponse` gain
  `header_pairs: Option<Vec<HeaderPair>>`, so struct literals must set it (`None` sends none; an
  empty list is sent and means no headers); `protocol::without_hop_by_hop` is new. Node:
  `handleRequest` accepts `headerPairs` and its result may have `headerPairs`
  (`{name, value: Buffer}`). Ruby: `Outpunch::Server#handle_request` takes them as an optional 9th
  argument and returns `"header_pairs"` (`nil` when the client sent none);
  `Outpunch::Rack::Server#handle_request` takes `header_pairs:`, `extract_proxy_header_pairs` is
  new, `success_response` returns `:header_pairs`; the Rails hook payload holds `:header_pairs`.
  The `headers` map is still sent both ways.
- **Rails: hooks that edit headers are forwarded as they left them.** A new client forwards
  `payload[:header_pairs]` instead of `payload[:headers]`. A `before_proxy` hook that changes only
  `payload[:headers]` still has its way: the controller then sends no pairs, so the client uses the
  map. Likewise in `after_proxy`: the controller writes `result[:header_pairs]`, unless the hook
  changed only `result[:headers]`, which is then written. The caller's `Connection` header and the
  headers it names are left out of `payload[:header_pairs]` before the hook runs, so a caller can no
  longer have a header the hook added (`X-User-Id`, say) dropped as hop-by-hop.
- **The copyright holder is TechyCorp.** The MIT license's notice now reads "Copyright (c) 2026
  TechyCorp"; the license itself is unchanged.
- **Logging follows `docs/logging.md`.** The Rust crates log through `tracing`; the client CLI and the
  axum example server print `HH:MM:SS.ffffffZ LEVEL target: message key=value` to stderr, filtered by
  `RUST_LOG`. The client's lines change format: one `request` line per request (status, duration)
  instead of two, and `connection closed` says why and how long it lasted. The server now logs auth,
  registration and replacement, idle eviction, write stalls and every connection's close (reason,
  failed requests); these are visible where a subscriber is installed (the CLI, the example server)
  and in the Ruby packages, not yet through the Python or Node packages. Secrets, bodies, headers and
  query strings are never logged.
- **Ruby: outpunch's events go to the host's logger.** Under Rails they go to `Rails.logger`
  (`config.logger = false` keeps stderr); elsewhere set `Outpunch.logger`, or the Rack adapter's
  `configuration.logger`. Server events (auth, registration, eviction, close) are now visible in Ruby
  apps; before, only the client's events printed, to stderr. The logger's level decides what outpunch
  emits.
- **Rails: `outpunch-ruby-rails` requires `railties < 9`.** The bound was `>= 7.0` with no upper
  limit; CI covers Rails 7.0 and 8.1, so Rails 9 is refused until it is tested.

### Added

- **Rust:** `outpunch::logging::init_host` (feature `host-logging`): a binding receives outpunch's
  events as records, at a level it can change at runtime.
- **Ruby:** `Outpunch.logger=`, `Outpunch.log_level=`, `Outpunch.flush_log`, `Outpunch.log`; Rack
  `configuration.logger`; Rails `config.logger`.
- **Rust:** `outpunch::logging::init_stderr` (feature `stderr-logging`) and
  `outpunch_client::init_stderr_logging`; `Connection::id()` and `Connection::service()`;
  `outpunch_client::ConnectionError`; `protocol::short_id`.
- **Node: `engines` declares the Node versions the package runs on**, `^18.17.0 || >=20.3.0`: the
  addon needs Node-API 9. npm warns when installing on an older Node.
- **Node: vite is an optional peer dependency (`>=5.0.0 <9`).** `outpunch/vite`'s types import
  vite, which was only a development dependency. Installing outpunch still does not install vite;
  npm now refuses a vite older than 5 or from 9 on beside it. The plugin is tested on Vite 8 only;
  Vite 5 to 7, which also have the hooks it uses (`configureServer`, the dev server's
  `middlewares` and `httpServer`), are allowed but untested.
- **`just sim`**: a local simulator (`crates/outpunch-sim`, not published) that runs a server, a
  client and a stand-in service, replays traffic from a file with failure events, and shows every
  log live and in files.
- **axum example server:** `OUTPUNCH_TIMEOUT` and `OUTPUNCH_CLIENT_IDLE_TIMEOUT` (seconds) set its
  timeouts.

### Fixed

- **Security, Rails: a caller could skip a `before_proxy` hook.** Hooks are chosen by the decoded path,
  but the client could then request another one: with a hook on `^api/generate-report$`,
  `api/generate-report%3Fx`, `api/generate%252Dreport` or `api/x/../generate-report` reached
  `/api/generate-report` without running it. Affects 0.6.0 and older; upgrading the server fixes it with
  any client version. Paths with a `.` or `..` segment, or a literal `\`, now get a 400; the decoded path
  sent to the client is percent-encoded where a URL needs it (so a hook that rewrites `payload[:path]`
  must write it decoded); patterns also match when the path's slashes are written `%2F`, at its ends or
  repeated, and handlers get that squeezed path in `path:`; and on a URL with no path, a `service_path`
  query or body parameter no longer sets the path, for hooks or for the host app's
  `params[:service_path]`. See [product.md](docs/product.md#requestresponse).
- **Repeated headers and header values that are not ASCII cross the tunnel.** A response with two
  `Set-Cookie` lines reached the caller with only the last (likewise `Link`, `Vary`,
  `WWW-Authenticate`); repeated request headers kept one value (axum, Node) or Node dropped all but
  the first; values with bytes above 127 were dropped (axum, the client) or garbled (Node), and failed
  the request on Rails. No header value is lost or corrupted any more; hop-by-hop headers are still
  dropped, and the local service still gets `forward_to`'s `Host`, as reverse proxies commonly do.
  [product.md](docs/product.md#requestresponse) lists what each framework keeps (order, case).
  Mixed versions: both sides must be from this release; an older peer on either side still sends and
  reads one value per name, as before.
- **An empty POST keeps its `Content-Length: 0`.** The caller's `Content-Length` was dropped and the
  client's HTTP library sends none for an empty body, so some services answered 411. It now goes
  through (new server and client).
- **Rails: the local service's `Cache-Control` and `Content-Length` reach the caller as sent.** Rails
  rewrote `Cache-Control` (`max-age=60` became `max-age=60, private`, `s-maxage=300` became `private,
  s-maxage=300`, `no-cache, no-store` became `no-store`), and the controller dropped
  `Content-Length`, so a `HEAD` got the wrong length. Two `Cache-Control` lines both reach the
  caller (on Rails 8 they no longer give a 500). With any client version.
- **Rails: a response without a `Content-Type` stays without one.** When the local service sent none,
  Rails labelled the body `text/plain` or `text/html`, whatever it was. A type set by the service or by an
  `after_proxy` hook goes through, as before.
- **A response whose `Content-Length` does not match its body is framed right.** The axum and Node
  adapters wrote whatever length the client sent, so the caller's connection went out of step (or, in
  a debug build of an axum host, the connection's task panicked). A wrong or repeated
  `Content-Length` is now left out and the framework frames the body. A `HEAD` keeps the
  local service's, if it is a single number (Rails now leaves out a repeated or invalid one there
  too). So does a 304 on Node; on a GET's 304, hyper removes it over HTTP/1 (axum), and Rails always
  removes it.
- **A `Transfer-Encoding` from the client is no longer written to the caller.** The core drops the
  hop-by-hop headers from every response, whichever way the client sent them. A 0.6.0 client passed on
  the local service's: a chunked response got no answer on axum, and on Node one with a
  `Content-Length` too carried both.
- **axum: a `HEAD` no longer gets a made-up `Content-Length: 0`** when the local service sent none (a
  chunked resource, say); the caller was told a `GET` would return an empty body. Nor does a 304.
- **Node: a host server created with `rejectNonStandardBodyWrites` no longer goes down** on a `HEAD`,
  204 or 304 whose answer has a body, the 502 for an offline service included.
- **Node: the 502 for an invalid response carries none of its headers.** When host middleware had set
  a header, the 502 kept those before the invalid one, `Set-Cookie` and a wrong `Content-Length`
  included. The host's own headers stay.
- **The client no longer reaches the local service through a proxy.** With `HTTP_PROXY` or
  `ALL_PROXY` set (or a system proxy), requests for `forward_to` went through it, which failed or
  altered them.
- **The client answers an invalid method with 400** instead of sending the request as `GET`.
- **axum: a response from the client with an invalid status or header gets a 502**, as on Node,
  instead of a 500.
- **Error bodies are valid JSON whatever the message.** `{"error": "..."}` was built by pasting the
  message in, so a `"` or `\` in an HTTP library error made it invalid.
- **axum and Node: a message over 8 KiB before auth closes the connection.** An unauthenticated
  peer's first message (axum: any message before the first text message) larger than
  `outpunch::protocol::MAX_AUTH_MESSAGE_SIZE` ends the connection at once, with no close handshake
  (Node terminates the socket), and never reaches the core; before, it was taken as the auth message,
  padding and all. axum logs `auth rejected` with `reason=too_large`. Authenticated clients keep the
  WebSocket library's own limits, so large responses still go through. The message is still read in
  full before the check (up to 64 MiB in axum, 100 MiB in Node). Rack and Rails are unchanged.
- **Local services receive the URL exactly as the caller sent it.** Node and Rails decoded the query
  and the client joined it back unencoded, so `?q=a%26b` arrived as `q=a&b` and a value with `#`,
  `=` or `%` was corrupted; axum and Rails decoded `%2F` in the path; axum dropped `?flag` and
  repeated keys; Rails flattened `a[]=1&a[]=2`. Every adapter now sends the raw path and query
  string, and the client appends them to `forward_to` unchanged
  ([ADR 0005](docs/decisions/0005-raw-request-target-on-the-wire.md) (raw request target)).
- **A path can no longer climb out of `forward_to`'s path.** `..%2F`, `%2e%2e/`, `..%5c` and plain
  `../` that would reach above a `forward_to` such as `http://host/base` get a 400 from the client and
  are not forwarded; `a/../b` still is, except on Rails, whose server refuses every dot segment (above).
  Mixed versions: a new client behind an old server applies the check to the decoded path and forwards
  the decoded query as before. An old client behind a new server ignores the raw fields and has no
  check of its own, so upgrade clients to get both fixes. Behind a new Rails server, the service gets
  the path the hooks matched whatever the client; only a new client keeps `%2F`, doubled and trailing
  slashes, and the raw query.
- **Rust: `ServerConfig`, `ClientConfig` and `AuthMessage` no longer print the secret.** Their `Debug`
  output shows `secret: "<redacted>"` (`token` for `AuthMessage`, also inside `Message::Auth`) and
  every other field; `ClientConfig` shows `server_url` without its query string.
- **axum: a request body that fails to arrive is a 400, not a 413.** A broken request body stream
  now gets `400 could not read request body`; only a body over `max_body_size` gets `413 request body
  too large` (and its log line).
- **axum: a malformed response from the client is logged.** A body marked base64 that is not
  base64 (still sent as is) and an invalid response header or status (answered 502) each log a
  warning with the request id.
- **Rails keeps a file extension in the forwarded path.** `/outpunch/svc/files/report.pdf` reached the
  local service as `files/report`: the routes moved the extension to Rails' format parameter. They now
  forward `files/report.pdf`. A single-segment URL with an extension (`/outpunch/svc.json`) no longer
  matches the route; it used to reach service `svc` with the extension dropped.
- **Python and Ruby: a duration no tunnel can use raises an error instead of crashing.** A
  `reconnect_delay`, `request_timeout`, `ping_interval` or `idle_timeout` that is NaN, infinite,
  negative or too large made `run` and `run_connection` panic: Python got a `PanicException`, Ruby a
  `fatal`, after which every use of that `Outpunch::ClientConfig` failed too. They now raise
  `ValueError` (Python) or `ArgumentError` (Ruby) naming the setting, and the config stays usable.
  Likewise, `Outpunch::Server.new` (and so the Rack and Rails adapters) raises `ArgumentError` for
  such a `timeout` or `client_idle_timeout` instead of `fatal`.
- **Ruby (Rails 8): the request body reaches the local service.** On Rails 8 the controller read the
  body after Rails had parsed the parameters, which leaves the stream at its end, so a form-encoded
  POST was forwarded with an empty body and the `max_body_size` check never saw it. The controller now
  rewinds the stream first. The adapter specs also run on Rails 8.1 / Rack 3.2, mordor's versions.
- **Every server adapter enforces the maximum body size, and answers 413 past it.** Node's
  `maxBodySize` option did nothing (the adapter buffered any body); it now stops reading, answers
  `413 request body too large` and closes the connection. Rails read any body in full; its controller
  now reads at most the limit from the request stream, set by the new Rack configuration's
  `max_body_size` (default 10 MB), and answers `413` with a JSON error. axum answered 400 instead of 413.
  An oversized body is never forwarded to the tunnel client.
- **Binary request bodies reach the local service intact.** The axum adapter, the Ruby server and the
  Node server turned a request body that is not UTF-8 (an image, a zip) into text, replacing invalid
  bytes with U+FFFD, so uploads arrived corrupted and with the wrong length. Such a body now travels
  base64-encoded, with `"body_encoding": "base64"` on the `request` message, and the tunnel client
  decodes it before forwarding; UTF-8 bodies travel as text, as before. The adapters leave the
  caller's `Content-Length` out of the `headers` map; the client sets it from the body it sends (the
  header pairs carry the caller's own, which the client keeps when it matches). Binary uploads need both
  the server and the client from this release: an older client forwards the base64 text as is.
- **Ruby (Rack, Rails): the request's `Content-Type` reaches the local service.** Rack keeps it outside
  the `HTTP_` keys, so every POST or PUT arrived without one. `Content-Length` and
  `Transfer-Encoding` are left out of the `headers` map.
- **Ruby (Rails): tunnelled responses keep their headers.** Every response went through `send_data`,
  which dropped `Set-Cookie`, `Location`, `Cache-Control` and `ETag` and forced `Content-Disposition:
  attachment`, so browsers downloaded HTML and JSON. The upstream headers are now copied as sent.
- **The tunnel client returns the local service's redirects** instead of following them, so callers
  see the `Location` and `Set-Cookie` of a 302.
- **The tunnel client no longer turns a broken local response into a 200.** A response cut off
  mid-body now gives a 502 (a 504 when it stalls past the request timeout) instead of a 200 with an
  empty body, and a 502's body no longer names the local service's address, path or query string.
- **The tunnel client logs a broken server connection as an error.** A connection that ends without
  a close frame is logged as `reason=error` with its error, not as `server_closed`. In Python and
  Ruby, `run_connection` now raises `RuntimeError` for it instead of returning normally.
- **The tunnel client no longer hangs on a server that accepts and then says nothing.** Connecting
  and authenticating each give up after the idle timeout (75 s by default) and reconnect.
- **Python: Ctrl-C stops `outpunch.run()`.** It used to block through SIGINT, so Ctrl-C did nothing.
  Called on the main thread, `run()` now checks for signals every 100 ms; on Ctrl-C it closes the
  tunnel's connection, aborts in-flight forwarded requests, and raises `KeyboardInterrupt` (or
  whatever a custom handler raises). On another thread it makes no checks and runs on as before,
  since Python handles signals only on the main thread.
- **Every package ships the MIT license text.** The crates, the npm packages (main and platform),
  the Python wheels and sdist, and the gems now include `LICENSE`; earlier releases carried none.
- **Rails: an unexpected error no longer sends its message to the caller.** The catch-all returns a
  fixed `502 Tunnel request failed` and logs `request failed` with the exception's class.
- **Node: bad input no longer crashes the host process.** A WebSocket peer sending a protocol
  violation (such as a text frame that is not valid UTF-8), even before authenticating, raised an
  unhandled `'error'`; the connection is now just closed. A tunnel client responding with a status or
  header Node rejects caused an unhandled rejection; the caller now gets a 502.
- **Ruby: the client no longer stops every other Ruby thread while it runs.** `Outpunch.run` and
  `Outpunch.run_connection` held the GVL for the life of the tunnel, so no other thread of the host
  ran (outpunch's own log thread included) and `Timeout`, `Thread#raise` and `Thread#kill` could not
  stop the client. They now release it while they run: other threads run alongside the client
  (outpunch's log thread included); an interrupt that raises ends the connection; one that raises
  nothing (`Thread#wakeup`, the VM timer) leaves it open.
- **Python: `asyncio.run(run_connection(config))` works.** `run_connection` returned an asyncio
  future that had to be created inside a running loop, so `asyncio.run` failed with
  `RuntimeError: no running event loop` (the type stub said it returned a coroutine). It is now a
  coroutine function; `await run_connection(config)` works as before.
- **Ruby: the source gem builds on Ruby 3.2 compiled in C23 mode** (for example GCC 15's default, as on
  ubuntu-26.04), whose headers bindgen could not parse (`unknown type name 'bool'`).

## v0.6.0

### Breaking changes

- **Rust: `ServerConfig` and `ClientConfig` have new fields** (`client_idle_timeout`; `ping_interval`,
  `idle_timeout`). Code that builds them with every field listed must add these or use
  `..Default::default()`.
- **Connections are now dropped in cases where they used to hang.** A client that sends nothing, not even
  a WebSocket ping, for 90 s is unregistered (clients from this repo ping every 30 s). A client that
  cannot take one message within the request timeout is disconnected. A client that hears nothing from
  the server for 75 s reconnects. Callers see 502 instead of waiting for a timeout.

### Fixed

- **A request whose caller was cancelled no longer leaves its entry in the server's pending map** until the
  client disconnected. Cancellation happens when the request future is dropped, for example when the Ruby
  binding aborts it after a `Timeout::Error`. Found by the new TLA+ model of the core
  ([spec/FINDINGS.md](spec/FINDINGS.md), F1).
- **axum, Ruby and Node: a request whose caller already got an answer (for example a 504 timeout) is no longer
  written to a client that was slow to read.** The adapter now drops it from its outgoing queue instead of delivering
  it when the client recovers. The one request already being written at that moment can still arrive.
  Found by the TLA+ model of the axum adapter (F5).

- **A dropped `Connection::run()` future now cleans up**: the service is unregistered and its in-flight
  requests fail fast with 502, instead of the service staying routed to a dead connection (F3).
- **A panicking `on_message` callback now closes its connection**, so the service is unregistered instead
  of staying routed to a connection that can no longer send (F4).
- **Ruby: `Connection#next_outgoing` can be interrupted while another thread holds the queue**
  (`Thread#raise`, `Timeout`) (F2).
- **axum: the socket of a finished connection closes even if the client never reads** (F6).
- **A client that stays connected but stops reading is disconnected** once one write to it has waited
  longer than the request timeout (axum, Rack/Rails, Node). Its service is unregistered and new requests
  fail fast with 502 instead of piling up in server memory (F7). The native Ruby gem, which does not own
  the socket, closes the connection when a queued message has waited longer than the request timeout for
  `next_outgoing`.

- **Half-open connections are noticed within about a minute and a half**, instead of when TCP gives
  up (about 15 minutes). The client reconnects when it hears nothing from the server, not even a pong,
  for `idle_timeout` (75 s); the server unregisters a client that sends nothing, not even a ping, for
  `client_idle_timeout` (90 s) and fails its in-flight requests with 502. Existing clients already ping
  every 30 s, so they stay connected. Caused two 20-minute StormSnap outages on 2026-10-24 (F8).
- **`auth_ok` is sent only after the service is registered**, so a request made as soon as the client
  has `auth_ok` is routed to it instead of getting 502.

### Added

- **TLA+ models** in `spec/`, checked with TLC (`just tla-all`): the server core, the axum adapter's
  connection path, the Ruby binding's interrupt handling, and the planned multi-client design. The core
  model is trace-validated against 19 of the core's unit tests (`just tla-traces`) and mutation-checked
  (`just tla-mutants`). Requirements and their sources are in `spec/REQUIREMENTS.md`; open findings
  (F1-F8, all fixed) are in `spec/FINDINGS.md`.
- **Rust: a `trace` feature on the `outpunch` crate** that writes one event per model step for trace
  validation. Off by default; compiled out entirely when off.
- **Rust: `OutpunchServer::is_pending(&msg)`**, false for a request message whose caller has already been
  answered. Server adapters call it before writing an outgoing message. Node: `OutpunchServer#isPending`.
- **Heartbeat settings.** Client: `ping_interval` and `idle_timeout` in `ClientConfig` (Rust, Python,
  Ruby) and `--ping-interval` / `--idle-timeout` in the CLI. Server: `client_idle_timeout` in
  `ServerConfig`, `clientIdleTimeoutMs` (Node), `client_idle_timeout:` (Rack/Rails), and
  `Connection::heartbeat()` / `connection.heartbeat()` for adapters to report WebSocket pings.
- **Rust: `OutpunchServer::request_timeout()`**, which adapters also use as the write timeout, and
  `Connection::downgrade()` / `WeakConnection`, a handle that does not keep the connection alive.

## v0.5.6

### Fixed

- **Ruby: the Rack adapter follows Rack 3's full hijack.** It runs the tunnel on the socket that
  `rack.hijack` returns instead of reading `rack.hijack_io`, which Rack 3 dropped from the spec;
  on a server that doesn't set it, every tunnel connection failed with `KeyError`. It worked on
  Puma only because Puma still sets the old key.
- **Ruby: the Rack adapter answers a hijacked upgrade with a valid response,** `200` instead of
  `-1`, which `Rack::Lint` rejects. The server ignores it either way.

### Changed

- **Ruby: `Outpunch::Rack::Connection#run` takes the hijacked socket:** `run(env, io)`.
- **The Rack adapter's specs run on Puma 8**, and vendor specs check on a real Puma the two facts
  about full hijack it relies on (`just test-vendor`). The Rails adapter's specs also pass on
  Rails 8.1 and Rack 3.2, though CI still runs them on Rails 7.0.

## v0.5.5

### Fixed

- **Ruby: `outpunch-ruby` is installable on every platform again.** 0.5.4 published only the
  `x86_64-linux` gem, because the release's registry check took that gem as proof the source gem
  existed too. On macOS and arm64 Linux, `outpunch-ruby` 0.5.4 and the Rack and Rails gems that pin
  it can't be installed; use 0.5.5.
- **Ruby: the Rack and Rails adapters load with the precompiled gem.** On `x86_64-linux`, 0.5.4's
  adapters failed at boot with `cannot load such file -- outpunch/outpunch`.

### Changed

- **The `outpunch-ruby` source gem ships its `Cargo.lock`,** so a compile on install uses the
  dependency versions we tested.
- **npm Linux binaries need glibc 2.17** instead of 2.34, so they load on older distributions.
- **README:** Node.js is listed as a server adapter only; the npm package has no tunnel client.
- **Package metadata:** the Ruby gems have a homepage, and the Python package has a license and
  project URLs.

## v0.5.4

### Added

- **Ruby: `outpunch-ruby` ships precompiled for `x86_64-linux`** (Ruby 3.1 to 4.0), so installing it
  there needs no Rust toolchain. Bundler projects need `bundle lock --add-platform x86_64-linux`.
  Other platforms still compile from the source gem.

### Changed

- **The client uses rustls instead of OpenSSL on every platform and binding.** Certificates are
  still verified against the system trust store, so custom and corporate CAs keep working. TLS 1.0
  and 1.1 servers are refused, and TLS error messages have changed.

## v0.5.3

### Added

- **Ruby: a `before_proxy` hook can stop a request with `Outpunch::HookHalt`.** Raise
  `Outpunch::HookHalt.new(status, body)` from the hook and the tunnel answers with that status
  and JSON body without forwarding anything to the service (for example a 402 when a user may
  not use it). Any other error a hook raises still answers 502, as before.

## v0.5.2

### Fixed

- **Ruby: the native gem no longer drops messages, skips calls or closes connections when a
  thread is interrupted without an exception.** Ruby's `rb_thread_call_without_gvl2` does not run
  the native function at all while an interrupt is pending, and the VM timer makes one pending
  whenever threads compete for the GVL (routine in a multi-threaded Puma server). The gem treated
  that as a completed call, so `push_message` could silently drop a client's message (including
  its `auth`, leaving the client without `auth_ok`), `run` could return without running the
  connection, and `handle_request` could fail with `tunnel request interrupted`. `Thread#wakeup`
  also closed a running connection and failed waiting requests. Calls now retry until they run;
  only an exception (`Thread#raise`, `Thread#kill`, `Timeout`) stops them. This was the
  intermittent `auth_ok` failure in the Rack specs on Linux (8 of 25 suite runs in a 2-CPU Linux
  container before the fix, 0 of 25 after).

## v0.5.1

No package changes. npm now publishes through trusted publishing, like crates.io, PyPI and
RubyGems; this release is the first npm publish to use it.

## v0.5.0

Every package now shares one version, the release tag's. Versions between a package's last
release and 0.5.0 were skipped.

| Package | Registry | Version |
|---|---|---|
| `outpunch`, `outpunch-axum`, `outpunch-client` | crates.io | 0.5.0 |
| `outpunch` | npm | 0.5.0 (first publish) |
| `outpunch` | PyPI | 0.5.0 |
| `outpunch-ruby`, `outpunch-ruby-rack`, `outpunch-ruby-rails` | RubyGems | 0.5.0 (first publish under these names) |

### Breaking changes

- **Ruby gems are renamed:** `outpunch` → `outpunch-ruby`, `outpunch-rack` → `outpunch-ruby-rack`,
  `outpunch-rails` → `outpunch-ruby-rails`. Due to a clerical error we lost access to the RubyGems
  account that owns the original names. We created those gems; they are orphaned at 0.1.x. Remove
  them before installing the new names, since both provide `require "outpunch"`. If we recover the
  account, we'll move back to the original names. `require` paths and module names are unchanged.
- **Ruby: `outpunch-ruby-rack` requires `outpunch-ruby` at exactly its own version.**

### Fixed

- **npm: `import { outpunch } from "outpunch/vite"` works.** The package now ships compiled
  JavaScript with an `exports` map for `outpunch` and `outpunch/vite`; it previously shipped raw
  TypeScript with no `outpunch/vite` entry point. The release installs the packed package into an
  empty project and loads both entry points through `require` and `import` before publishing.

### Changed

- **One version for every package.** `python scripts/version.py bump <version>` sets it everywhere;
  the release fails if any package disagrees with the tag. See [docs/releasing.md](docs/releasing.md).
- **Releases fail on any publish error.** Previously every publish error was ignored, so v0.4.0
  reported success while npm and RubyGems publishes failed.
- **Releases publish through trusted publishing** on crates.io, PyPI and RubyGems; no long-lived
  registry tokens for those.
- **Repository moved** to `github.com/techycorp/outpunch`; package metadata now points there.
- The Ruby gems are not supported on Windows; CI no longer runs the Ruby tests on Windows.

### Release notes for v0.4.0

The v0.4.0 release published only to crates.io and PyPI. The npm and RubyGems publishes failed
and the release workflow ignored the errors.

## v0.4.0

| Package | Registry | Version |
|---|---|---|
| `outpunch`, `outpunch-axum`, `outpunch-client` | crates.io | 0.2.0 |
| `outpunch` | npm | 0.2.0 (not published, see "Release notes for v0.4.0" under v0.5.0) |
| `outpunch` | PyPI | 0.2.2 |
| `outpunch` (native gem), `outpunch-rack`, `outpunch-rails` | RubyGems | 0.2.0 (not published, see "Release notes for v0.4.0" under v0.5.0) |

### Breaking changes

- **Rust: `ServerConfig` has a new public field, `auth_timeout`.** Code that builds
  `ServerConfig` with a struct literal must add the field or end with
  `..ServerConfig::default()`.
- **Ruby: `outpunch-rack` and `outpunch-rails` now run on the Rust core** through the
  native `outpunch` gem (0.2.0), which is a new runtime dependency. The public Ruby API is
  unchanged. Query and header values are converted to strings, and `Outpunch::Rack::Server`
  raises `ArgumentError` when the secret is blank. Installing the gem compiles a Rust
  extension, so a Rust toolchain (`cargo`) must be available at install time.
- **Ruby: `outpunch-rails` no longer ships `lib/outpunch.rb`.** Apps that call
  `require "outpunch"` to load the Rails adapter should require `outpunch/rails` instead.
  Bundler's auto-require is unaffected.
- **A server with an empty secret rejects every client.** Previously, a client sending an
  empty token was accepted.

### Fixed

- A client reconnecting before the server noticed its old socket had closed could take the
  tunnel offline.
- Requests in flight when a client disconnected waited for the full timeout (504) instead of
  failing immediately (502).
- One client that stopped reading could stall requests to every service, and the send to that
  client ignored the request timeout.
- The axum adapter silently dropped requests when a client read slowly.
- The client handled one request at a time, so a slow request delayed all others and paused
  keepalive pings.
- Connections that never sent an auth message were held open forever. They are now closed after
  `auth_timeout` (default 10s).
- Any authenticated client could answer a request sent to a different service.
- The native `outpunch` gem can now be installed from RubyGems. Earlier versions referenced
  Rust crates outside the gem and failed to compile on install.
- The Node adapter now closes the WebSocket when the server ends a connection (failed auth,
  auth timeout, or replaced by a newer client).

### Changed

- When a second client authenticates for a service that already has one, the newer client
  takes over and the older connection is closed.

### Added

- Rust: `OutpunchServer::try_handle_request`, which returns tunnel failures as a typed
  `TunnelError` instead of an error response.
- Ruby: `Outpunch::Server` and `Outpunch::Connection` in the native gem, with
  `Outpunch::NotConnectedError`, `Outpunch::TunnelTimeoutError` (a `Timeout::Error`) and
  `Outpunch::TunnelError`.
