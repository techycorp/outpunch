# Outpunch — Product Overview

Outpunch is a reverse tunnel proxy. It lets you expose services running on a private network through a public-facing server, without opening inbound ports or configuring NAT/firewall rules.

## The Problem

You have a service on a private machine (behind NAT, no public IP). You have a public web app. You want the web app to make HTTP requests that reach the private service. The private machine can't accept inbound connections.

## How Outpunch Solves It

The private machine runs the **outpunch client**, which opens an outbound WebSocket connection to the **outpunch server** running on (or embedded in) the public app. The server uses this persistent connection as a bidirectional tunnel to relay HTTP requests to the private service and return responses.

The public app's frontend has no awareness of the tunnel — it hits a normal HTTP endpoint.

```
Browser / API consumer
  |
  |  HTTP request: POST /tunnel/my-service/api/do-thing
  v
Public App (with outpunch server embedded, or proxying to standalone outpunch)
  |
  |  Packages request, sends over WebSocket
  v
Outpunch Client (on private network, connected outbound)
  |
  |  Forwards to local service
  v
Local Service (e.g., http://localhost:8080)
  |
  |  Response flows back through the tunnel
  v
Browser / API consumer
```

## Components

### Outpunch Server

The server-side component. Responsibilities:

- Accept and authenticate WebSocket connections from outpunch clients
- Expose an HTTP endpoint (e.g., `/tunnel/:service_name/*path`) that captures incoming requests
- Package HTTP requests as JSON, send them through the WebSocket to the appropriate client
- Block until the client responds (with a configurable timeout), then return the response to the original HTTP caller
- Track pending requests and match responses by `request_id`

**Deployment modes:**

1. **Embedded** — imported as a library into your web app. You mount it as middleware or a route handler. This is the primary use case: outpunch runs in the same process as your web server.
2. **Standalone** (planned, [future.md](future.md#standalone-server-binary)) — runs as its own process with its own HTTP + WebSocket server. Your app reverse-proxies tunnel routes to it. Useful when you can't or don't want to embed it.

### Outpunch Client

The client-side component. Runs on the private machine. Responsibilities:

- Connect outbound via WebSocket to the outpunch server
- Authenticate with a shared secret
- Subscribe to a named service (one per connection; several is planned, see [future.md](future.md#multiple-services-per-client))
- Receive proxied HTTP requests, forward them to the configured local URL
- Send responses back through the WebSocket
- Reconnect automatically on disconnect, and when the server goes silent (see Heartbeat)
- Hot-reloading service configuration without restart is planned ([future.md](future.md#hot-reload-service-configuration))

**Deployment:** the `outpunch-client` binary, configured with command-line flags or `OUTPUNCH_*` environment variables; or embedded in a Python or Ruby process through its binding.

## Multi-Service Routing

The service name is part of the URL path, and the server routes each request to the client connection registered for that service. Today each connection registers one service, so serving several takes one client per service. The plan is for a single WebSocket connection to multiplex several services:

```
POST /tunnel/my-service/api/report    → forwarded to my-service's local URL
POST /tunnel/pdf-gen/convert          → forwarded to pdf-gen's local URL
```

The client would declare which services it handles via configuration (planned; not implemented):

```yaml
services:
  my-service:
    url: http://localhost:8080
  pdf-gen:
    url: http://localhost:9000
```

The server routes each request to the client subscription matching the service name.

## Protocol

Outpunch uses a simple raw WebSocket protocol. No framework-specific abstractions (no ActionCable, no Socket.IO).

### Handshake

```
Client connects via WebSocket
Client → Server:  {"type": "auth", "token": "shared-secret", "service": "my-service"}
Server → Client:  {"type": "auth_ok"}
  or {"type": "auth_error", "message": "..."}, then the server closes the connection
  (axum and Node: an auth message over 8 KiB drops the connection with no reply and no close handshake)
```

One service per connection is implemented. Multiple services per connection (`"services": [...]`) is the
plan; see [future.md](future.md).

### Request/Response

```
Server → Client:  {
  "type": "request",
  "request_id": "550e8400-e29b-41d4-a716-446655440000",
  "service": "my-service",
  "method": "POST",
  "path": "api/do thing",
  "query": {"foo": "a&b"},
  "raw_path": "api/do%20thing",
  "raw_query": "foo=a%26b",
  "headers": {"Authorization": "Bearer eyJ...", "Cookie": "b=2"},
  "header_pairs": [["Authorization", "Bearer eyJ..."], ["Cookie", "a=1"], ["Cookie", "b=2"],
                   ["X-Name", "Sm9z6Q==", "base64"]],
  "body": "...",
  "body_encoding": "base64"
}

Client → Server:  {
  "type": "response",
  "request_id": "550e8400-e29b-41d4-a716-446655440000",
  "status": 200,
  "body": "...",
  "headers": {"content-type": "application/pdf", "set-cookie": "b=2"},
  "header_pairs": [["content-type", "application/pdf"], ["set-cookie", "a=1"], ["set-cookie", "b=2"]],
  "body_encoding": "base64"
}
```

The URL travels in its raw form ([ADR 0005](decisions/0005-raw-request-target-on-the-wire.md)
(raw request target)). `raw_path` is the path after the tunnel prefix and the service
(`/tunnel/<service>/` for axum and Node, `<route_prefix>/<service>/` for Rails, `/outpunch` by default)
exactly as the caller sent it, percent-encoding intact and with no leading slash (`""` when there is
none); `raw_query` is the query string after `?` exactly as sent. Every adapter sends `raw_path`, and
`raw_query` whenever the query is not empty, except in the fallback below. The client builds the local URL as `forward_to` (without its trailing `/`), `/`, `raw_path`, then
`?` and `raw_query` when there is one, re-encoding and decoding nothing; its HTTP client resolves `.`
and `..` segments by the URL standard. `path` (decoded; the Rails adapter keeps some characters
percent-encoded, below) and `query` (decoded, one value per key) still travel for clients that predate the raw fields, and a client uses them when a server sends no
`raw_path`. The fallback: the Node and Rails adapters send neither raw field when an encoded service
name, or on Node dot segments, make the target disagree with the service it was routed to.

The client refuses a path whose `..` segments climb above `forward_to`'s path: it answers 400
(`{"error":"path climbs above the service root"}`) and forwards nothing. It reads the path as a local
service might: each segment percent-decoded once (so `..%2F`, `%2e%2e/` and `..%5c` count), `/` and
`\` both separators, tabs and line breaks dropped, anything after `;` ignored, empty segments not
counted. It then parses the URL it is about to send, as its HTTP client will (cut at `?` and `#`,
spaces trimmed, dot segments resolved), and refuses it unless its path is `forward_to`'s path or
below it, so a decoded `..#` or `..?x` can't climb either. Dot segments that stay inside (`a/../b`)
are forwarded, but the Rails adapter refuses them before they get here (below). Both checks apply to
`raw_path` and to `path` alike.

Rails hooks are chosen by matching the decoded path, so the Rails adapter makes sure the local
service gets the path the hooks matched, whatever the client's version:

- It answers 400 (`Invalid path`) before any hook runs when the path has a `.` or `..` segment (read as
  the client's check above reads them, and also when still percent-encoded once in the decoded path),
  or the raw path has a literal `\`, `#`, space or control character. Browsers and HTTP libraries
  resolve dot segments before sending.
- It percent-encodes `%`, `?`, `#`, `\`, spaces and control characters in the `path` it sends, because a
  client that uses `path` pastes it into the URL. `payload[:path]` itself is decoded, and a hook that
  rewrites it writes a decoded path.
- Patterns are matched with encoded slashes treated as Rails treats literal ones: repeats squeezed, none
  at either end. `api%2F/report` and `api/report%2F` match as `api/report`, which handlers get as
  `path:`; what is forwarded keeps them.
- On a URL with no path, the path is empty for the hooks, for the service and in the host app's
  `params[:service_path]`, whatever a `service_path` query or body parameter says.

A service that reads paths in ways of its own (letter case ignored, `;` parameters dropped, a second
decoding) needs hook patterns that allow for it. Some, such as Starlette and FastAPI, ignore a final line
break (`%0A`): end a pattern with `$`, which matches before one, not with `\z`.

The rule for headers: the tunnel does not lose or corrupt what either side sent. It is still a reverse
proxy, so the local service gets its own `Host`, hop-by-hop headers are dropped, and the host app may
add headers of its own.

Headers travel as [header pairs](glossary.md#header-pair)
([ADR 0006](decisions/0006-headers-as-ordered-pairs.md) (header pairs)): `header_pairs` lists every
header in order, repeated names kept, each as `[name, value]`, or `[name, base64 of the value,
"base64"]` when the value's bytes are not UTF-8. Adapters fill the request's pairs as their framework
gives them, the client forwards the ones it receives and returns the headers of the local service's
response the same way, and adapters write those back, repeats kept. `headers` (one value per name)
still travels both ways for peers that predate the pairs, and is used when a peer sends none. A pair
list is left out of the JSON only when there are none to send; an empty list is sent and means no
headers. A Rails hook that edits only `headers` (or only the decoded `path` and `query`) gets those
used: the controller then sends no pairs (or no raw URL fields), and likewise writes `headers` when
an `after_proxy` hook edits only them.

These are dropped or replaced on purpose:

- **Hop-by-hop headers**, which describe one connection, not the message: `Connection` and every
  header it names, `Keep-Alive`, `Proxy-Connection`, `Proxy-Authenticate`, `Proxy-Authorization`,
  `TE`, `Trailer`, `Transfer-Encoding` and `Upgrade` (compared without case). The core drops them,
  for every adapter, from the request's pairs and from the response's pairs and map (the client has
  already left them out of the pairs); with a `Transfer-Encoding`, `Content-Length` goes too. The Rack and Rails adapters drop the caller's
  `Connection` and the headers it names before the `before_proxy` hook runs, so a caller cannot have
  a header the hook adds removed. Bodies are buffered whole, so `Transfer-Encoding: chunked` could
  not be honoured anyway, and an `Upgrade` cannot pass through.
- **`Host`**, which is not a hop-by-hop header. The core drops the caller's and the client's HTTP
  library sends `forward_to`'s (`localhost:8080`), as reverse proxies commonly do, so a local service
  that checks or routes by host works as when called directly. There is no setting for it, and no
  `X-Forwarded-Host` or `Forwarded` is added: the service cannot tell which host the caller used
  ([Q10 (host header)](questions/closed/Q10-host-header.md)).
- **`Content-Length` that does not match the body.** On a request (a Rails `before_proxy` hook
  rewrote the body), the client leaves it out and its HTTP library sets the right one; the caller's
  own `Content-Length` goes through, `0` on an empty POST included. On a response, every adapter
  leaves out a wrong or repeated one, whatever the client sent (or a Rails `after_proxy` hook left),
  and the framework frames the body itself: axum with the right `Content-Length`, Node with
  `Transfer-Encoding: chunked`, on Rails the app server. A `HEAD`, and a 304 on axum and Node, has no
  body to match, so the local service's is kept if it is a single number (though hyper still leaves it out
  of a GET's 304, below). Without one, axum and Node send none; on Rails, Puma writes `Content-Length: 0` on a `HEAD` and on a 304 (it measures
  the empty body `Rack::Head` or Rails hands it), which the controller cannot prevent on a `HEAD`.
- **`Content-Type` and `Content-Length` on a 204 or 304, on Rails.** Rails removes both, and
  `Rack::ConditionalGet` does so on the 304s it makes. On axum over HTTP/1, hyper leaves their
  `Content-Length` out when the body is empty, except for a `HEAD`. Node keeps both.
- **Every header of a response that is not valid HTTP** (a status or header the framework rejects).
  On axum and Node the caller gets a 502 with none of them; headers the host app set before stay.

What each side can keep is what its framework or HTTP library gives:

| Side | Order | Repeats | Name case | Value bytes |
|---|---|---|---|---|
| axum adapter (hyper), and the client both ways | grouped by name, in the order each name first appears | kept | lowercase | kept |
| Node adapter (`req.rawHeaders`, `writeHead` with a list) | as received | kept | as received | kept |
| Rails adapter, request (Rack env) | the env's | joined by the app server into one value | `X-FOO` | kept |
| Rails adapter, response | grouped by name | kept (an array on Rack 3, newline-joined on Rack 2) | `X-Foo` (Rack 3: lowercase) | kept |

Rails would rewrite some of a response: the controller puts the local service's `Cache-Control`
back as sent after Rails normalises it, and keeps its `Content-Length` (so a `HEAD` gets the length a
`GET` would). When the local service sent no `Content-Type` (and no hook or `before_action` set one), the
response goes out without one: Rails would label the body `text/plain` or `text/html`, which may be
wrong. What the host app adds stays, as on its other responses: its default headers (`X-Frame-Options`
and others, where the local service did not set them), middleware such as `Rack::ETag` and
`Rack::ConditionalGet` (which can turn a 200 into a 304), session cookies
([Q12 (rails added headers)](questions/closed/Q12-rails-added-headers.md)). The servers on both ends add headers of their own hop, such as `Date`, and Node `Connection` and
`Keep-Alive`. The client's HTTP library adds `Accept: */*` when the caller sent no `Accept` (it cannot
be turned off; by HTTP a missing `Accept` means the same, so it stays:
[Q11 (default accept header)](questions/closed/Q11-default-accept-header.md)), and the client never
uses a proxy from the environment or the system to reach the local service. The status
code travels, not the reason phrase or HTTP version; 1xx responses and trailers do not travel.

Bodies are JSON strings. A request body that is valid UTF-8 is sent as text with no `body_encoding`;
any other request body is sent as base64 with `"body_encoding": "base64"`, and the client decodes it
before forwarding. The client sends the local service's response bodies as base64; its own error
responses (400, 502, 504) are JSON text built by a JSON encoder, `{"error": "..."}`. An invalid method
gets a 400 (`invalid method`) and is not forwarded. An adapter answers 502 when the client's
response has a status or header its framework refuses.

### Heartbeat

Handled at the WebSocket frame level (ping/pong). No application-level ping messages.

- The client pings every 30 s (`ping_interval`) and reconnects if it hears nothing from the server (a
  pong or any message) for 75 s (`idle_timeout`).
- The server answers pings and counts each ping or message from the client as a sign of life. A client
  silent for 90 s (`client_idle_timeout`) is unregistered and its in-flight requests fail with 502.
- Both sides therefore notice a half-open connection (a peer that vanished without closing the socket)
  within about a minute and a half, instead of when TCP gives up (about 15 minutes on Linux).

## Authentication Model

Layered:

1. **Tunnel client ↔ server** — outpunch authenticates tunnel clients via a shared secret during the WebSocket handshake. This is outpunch's responsibility.
2. **End user ↔ public app** — the host application authenticates end users before requests reach the tunnel endpoint. This is the host app's responsibility. Outpunch doesn't know about users.
3. **Forwarded headers** — outpunch passes through request headers (e.g., `Authorization`) so the local service behind the tunnel can perform its own validation if needed.

## Implementation

### Language

Rust. The core logic (protocol, connection management, request/response lifecycle, HTTP forwarding) is implemented once in Rust.

### Works With Any Web Framework

The core library has **zero web framework dependencies** and **zero WebSocket library dependencies**. It works entirely with its own plain types (strings, maps, integers) and communicates through message channels. This means outpunch is not tied to any specific HTTP server or WebSocket library — in any language.

To embed outpunch in a web app, you use a **server framework adapter** — a thin layer that translates between the framework's types and outpunch's types. The adapter handles:

1. **Tunnel endpoint** — translate the framework's HTTP request/response to/from outpunch types
2. **WebSocket upgrade** — use the framework's upgrade mechanism to establish a connection
3. **WebSocket bridge** — pipe messages between the WebSocket stream and the core's `Connection` (`push_message` in, an `on_message` callback out)

The core never touches a WebSocket type directly. The adapter bridges WebSocket I/O into the core's `Connection`, which owns its channels. This is what makes outpunch truly multi-language — any language's WebSocket library can feed messages into the same channel interface.

This applies at every level:

- **Rust**: adapter crates per framework (axum first, then actix-web, etc.)
- **Ruby**: adapter for Rack (covers Rails, Sinatra, etc.)
- **Python**: adapter for ASGI (covers Django, FastAPI) or WSGI (covers Flask)
- **Node.js**: adapter per framework (Express, Hono, Fastify)

Standalone mode (outpunch as its own process, host app reverse-proxies to it) is planned as a framework-agnostic fallback ([future.md](future.md#standalone-server-binary)). See [architecture.md](architecture.md) for implementation details.

### Bindings

Language bindings use per-language FFI tools — each is a thin wrapper around the Rust core, not a reimplementation.

- **Client bindings**: Python (PyO3), Ruby (Magnus) — shipped.
- **Ruby server adapter**: `outpunch-ruby-rack` / `outpunch-ruby-rails` — shipped. Ruby handles socket I/O and WebSocket framing; auth, routing and request state run in the Rust core via the Magnus binding.
- **Server adapters**: axum (Rust), Vite/http.Server (Node.js via Napi-RS) — shipped. Express, Fastify, Hono — planned.

## Open Questions

See [future.md](future.md) for deferred work and open tradeoffs, including:

- Binary body encoding (base64 vs binary WebSocket frames)
- Service authorization (scoped tokens beyond shared secret)
- Multiple clients per service (load balancing tradeoffs — tunnel vs load balancer responsibilities)
- TLS/mTLS (mutual TLS as alternative to shared secrets)
