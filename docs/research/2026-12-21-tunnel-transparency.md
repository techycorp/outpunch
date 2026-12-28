# What the tunnel changes in HTTP, and how much it buffers: the options studied, 2026-12-21

Questions of 2026-12-21, most of them from that day's transparency audit, as they were written, with their options and outcomes. The
URL's encoding, Q7, is in [ADR 0005](../decisions/0005-raw-request-target-on-the-wire.md) (raw request target). What the tunnel does today
is in [product.md](../product.md).

## Q8 (repeated headers): how repeated and non-ASCII headers travel through the tunnel

Status: answered by the user, 2026-12-21. Recorded as
[ADR 0006](../decisions/0006-headers-as-ordered-pairs.md) (header pairs).

### Problem

Headers travel as a JSON object, one value per name (`headers: {"name": "value"}`), so:

- A response with two `Set-Cookie` lines reaches the caller with only the last one; repeated
  `Link`, `WWW-Authenticate`, `Vary` and `Cache-Control` lines lose values the same way.
- Repeated request headers collapse differently per adapter: axum keeps the last, Node joins most
  with `, ` and keeps only the first of some, Puma joins them for Rails.
- Values that are not ASCII are dropped (axum, the client's responses), garbled (Node) or fail the
  request (Rails).

### Options

- **a. A `set_cookies` field only.** Add a list for `Set-Cookie` on responses, the one header that
  cannot be joined; leave every other header in the map.
- **b. Ordered pairs for every header, replacing the map.** Requests and responses carry headers as
  an ordered list of name/value pairs. Breaking: older peers read only the map.
- **c. Comma-join repeats into the map.** Keeps the format; wrong for `Set-Cookie`, whose values
  contain commas.

### Recommendation

a: it fixes the header that breaks sessions today with the smallest change and no compatibility
cost.

### Outcome

The user chose differently, 2026-12-21: "send headers verbatim. Request and response headers travel
as an ordered list of name/value pairs in a new field, exactly as received (repeats, order, case as
the framework gives it). The old map stays as a fallback for older peers, the same pattern as Q7."
Standing rule, same day: "the tunnel must be transparent, never normalise or rewrite HTTP", except
the hop-by-hop headers a proxy must drop (`Connection`, `Keep-Alive`, `Proxy-Authenticate`,
`Proxy-Authorization`, `TE`, `Trailer`, `Transfer-Encoding`, `Upgrade`, and headers named in
`Connection`), which are dropped on purpose.

Clarified 2026-12-21 (recorded by main-director): the user said agents take their words too literally,
and that this was about not losing or corrupting data, not about removing normal proxy behaviour. The
local service's own `Host`, dropped hop-by-hop headers and headers the host app adds are normal
([Q10 (host header)](#q10-host-header-which-host-the-local-service-sees), [Q12 (rails added headers)](#q12-rails-added-headers-what-a-rails-host-adds-to-a-tunnelled-response)). Header
pairs stay as decided.

## Q9 (response size limit): how large a WebSocket message the server accepts, and from whom

Status: answered by the user, 2026-12-21.

### Problem

The server adapters accept WebSocket messages up to their library's default limit (axum: 64 MiB
per message; Node's `ws`: 100 MiB), from any peer that completed the upgrade, authenticated or not.
An unauthenticated peer can send one huge message and hold the connection up to the auth timeout
(10 s); the core then takes it as the auth message, so a valid auth padded with an extra field even
registers. The auth message itself is tiny (`{"type":"auth","token":…,"service":…}`). Responses
from authenticated clients carry whole HTTP bodies, so their limit must stay large.

### Options

- **a. Leave it as it is.** Record it in the backlog.
- **b. A small frame-size cap before auth only.** Until the client has authenticated, a message
  over a small cap closes the connection; afterwards today's limits apply.
- **c. A separate `max_response_size` setting** used as the WebSocket message cap for the whole
  connection.

### Recommendation

b: it closes the unauthenticated case without limiting the responses of authenticated clients.

### Outcome

Answered by the user 2026-12-21: "a small frame-size cap on WebSocket messages until auth succeeds,
then today's limits (axum: a size check on pre-auth frames; Node: ws maxPayload for the pre-auth
phase). Test-first: an oversized pre-auth frame closes the connection, and a large post-auth
response still goes through."

Built: the cap is `outpunch::protocol::MAX_AUTH_MESSAGE_SIZE`, 8 KiB, checked by the axum and Node
adapters on each message before the auth message. Neither library can change its limit once the
socket is up (axum's `WebSocket` hides the tungstenite stream, and tokio-tungstenite has no
`set_config`; `ws` sets `maxPayload` per server, and changing it per socket means writing the private
`_receiver._maxPayload`), so the check runs once the message has arrived: an oversized message never
reaches the core and the connection ends at once with no close handshake (axum drops the socket;
Node terminates it, since after `ws.close()` ws would keep reading the peer's messages for up to its
30 s close timeout), but before auth memory is still bounded only by the library's own limit. See [architecture.md](../architecture.md#outpunchservernewconfig).

## Q10 (host header): which `Host` the local service sees

Status: answered by main-director, 2026-12-21. Raised by the transparency audit of 2026-12-21, item R1.

### Problem

The tunnel drops the caller's `Host` and the client sends `forward_to`'s, so a caller of
`app.example.com` reaches the local service as `localhost:8080`. Nothing tells the service the
original host (no `X-Forwarded-Host`), so absolute URLs, cookie domains and routing by host come out
wrong. `Host` is not a hop-by-hop header, so this breaks the rule that the tunnel never rewrites HTTP.
It needs the user because sending it verbatim changes what every local service receives.

### Options

- **a. Keep rewriting it** → local services keep working as they are; the caller's host stays lost.
- **b. Send the caller's `Host` verbatim** → transparent. A local service that checks or routes by host
  rejects public names until it allows them (Vite and Rails dev servers do, by default), and an
  `https://` `forward_to` on shared hosting may route to the wrong site.
- **c. Send it verbatim, with a client setting that rewrites it to `forward_to`'s** → transparent by
  default, and those services have a way out; one more setting in the CLI and the Python and Ruby
  clients.

### Recommendation

c. StormSnap's API, today's one deployed local service, neither checks nor routes by `Host`.

### Outcome

Decided by main-director (not the user), 2026-12-21: a, keep sending `forward_to`'s `Host`, as reverse
proxies commonly do, with no setting, and document it
([product.md](../product.md#requestresponse)).

Basis: the user said agents take their words too literally. "Send headers verbatim" was about not
losing or corrupting data, not about removing normal proxy behaviour. So the rule is that the tunnel
does not lose or corrupt what either side sent; the local service's own `Host`, dropped hop-by-hop
headers and headers the host app adds are normal proxy behaviour.

## Q11 (default accept header): the client adds `Accept: */*`

Status: answered by main-director, 2026-12-21. Raised by the transparency audit of 2026-12-21, item R6.

### Problem

When a caller sends no `Accept`, the client's HTTP library (reqwest) adds `Accept: */*`, and it has no
way to turn that off. By the HTTP standard a missing `Accept` means the same as `*/*`, so only a
service that logs or signs raw headers could tell. It needs the user because the only fix replaces a
library.

### Options

- **a. Keep it, documented** (`docs/product.md`) → one known exception to the transparency rule.
- **b. Replace reqwest with hyper-util, the layer under it** → no added header. A medium rewrite of the
  client's forwarding code, with timeouts and TLS to the local service to set up again.

### Recommendation

a.

### Outcome

Decided by main-director (not the user), 2026-12-21: a, "keep it and document it, since a missing
Accept and */* mean the same by the HTTP standard".

## Q12 (rails added headers): what a Rails host adds to a tunnelled response

Status: answered by main-director, 2026-12-21. Raised by the transparency audit of 2026-12-21, item S7.

### Problem

On a Rails host, a tunnelled response passes through a Rails controller and the app's middleware, and
both add to it:

- The controller layer adds the app's default headers (`X-Frame-Options`, `X-Content-Type-Options`,
  `Referrer-Policy` and others) when the local service did not set them, and
  `Content-Type: text/html` when it sent none.
- The middleware adds an `ETag`, can answer 304 instead of the service's 200, and adds
  `X-Request-Id`, `X-Runtime` and session cookies.

It needs the user because removing them trades the host app's protections for transparency.

### Options

- **a. Keep all of it** → tunnelled responses get the host app's security headers and caching; they
  are not what the local service sent.
- **b. Remove what the controller layer adds, keep the middleware** → headers are the local service's
  plus the middleware's; the app's login, hooks and service checks keep working. A tunnelled page no
  longer gets `X-Frame-Options` unless the local service sends it.
- **c. Mount the tunnel ahead of the app's middleware** → fully transparent, but the app's sessions and
  controller checks no longer apply to the tunnel, so mordor's access checks would need rebuilding.

### Recommendation

b.

### Outcome

Decided by main-director (not the user), 2026-12-21: a, keep what the Rails app and its middleware
add; it is the host app's normal behaviour. One exception: when the local service sent no
`Content-Type`, Rails must not invent one, because that mislabels the body.

Basis: the user said agents take their words too literally. "Send headers verbatim" was about not
losing or corrupting data, not about removing normal proxy behaviour. So the rule is that the tunnel
does not lose or corrupt what either side sent; the local service's own `Host`, dropped hop-by-hop
headers and headers the host app adds are normal proxy behaviour.

Built: the controller takes the invented type out after Rails commits the response. It is
`text/plain` when the base controller is `ActionController::API` (the default) and `text/html` when it
renders views. See [product.md](../product.md#requestresponse).

## Q13 (memory before auth): bounding what an unauthenticated peer can make the server buffer

Status: answered by main-director, 2026-12-21. Follows
[Q9 (response size limit)](#q9-response-size-limit-how-large-a-websocket-message-the-server-accepts-and-from-whom).

### Problem

Q9 (response size limit) asked for a small cap on messages before auth. The adapters now close the
connection on a message over 8 KiB, but only after the WebSocket library has read it whole: up to
64 MiB on axum and 100 MiB on Node, per connection. Neither library has a supported way to raise its
limit once the peer has authenticated. It needs the user because a real bound costs a dependency or
relies on a private field.

### Options

- **a. Leave it, documented** → an oversized message can't authenticate or linger, but many
  connections at once can still make the server buffer that much each.
- **b. Bound it now** → the library refuses an oversized message from its first bytes. axum: do the
  WebSocket handshake ourselves, with a new direct dependency (tokio-tungstenite, already in the
  build through axum) that must move in step with axum. Node: write a private field of `ws`, which a
  minor release could rename.
- **c. Ask both libraries for a setting, and leave it until they have one** → no fragile code; no date.

### Recommendation

c. The same peer can already make the server buffer a request body of up to `max_body_size` (10 MB by default) per connection without authenticating, so a cap here lowers the worst case by about 6 to 10 times but closes nothing.

### Outcome

Decided by main-director (not the user), 2026-12-21: a, leave it, documented, with an item in
[future.md](../future.md#bound-memory-before-auth). No workaround for the libraries, and no issues
opened on their projects. So the 8 KiB check closes the connection, but only after the library has
read the message whole: before auth, memory is bounded only by the library's own limit
([architecture.md](../architecture.md#outpunchservernewconfig)).

Basis, for this and the two questions decided with it ([Q10 (host header)](#q10-host-header-which-host-the-local-service-sees) and
[Q12 (rails added headers)](#q12-rails-added-headers-what-a-rails-host-adds-to-a-tunnelled-response)): the user said agents take their words too
literally.
