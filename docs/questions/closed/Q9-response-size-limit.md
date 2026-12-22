# Q9 (response size limit): how large a WebSocket message the server accepts, and from whom

Status: answered by the user, 2026-12-21.

## Problem

The server adapters accept WebSocket messages up to their library's default limit (axum: 64 MiB
per message; Node's `ws`: 100 MiB), from any peer that completed the upgrade, authenticated or not.
An unauthenticated peer can send one huge message and hold the connection up to the auth timeout
(10 s); the core then takes it as the auth message, so a valid auth padded with an extra field even
registers. The auth message itself is tiny (`{"type":"auth","token":…,"service":…}`). Responses
from authenticated clients carry whole HTTP bodies, so their limit must stay large.

## Options

- **a. Leave it as it is.** Record it in the backlog.
- **b. A small frame-size cap before auth only.** Until the client has authenticated, a message
  over a small cap closes the connection; afterwards today's limits apply.
- **c. A separate `max_response_size` setting** used as the WebSocket message cap for the whole
  connection.

## Recommendation

b: it closes the unauthenticated case without limiting the responses of authenticated clients.

## Outcome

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
30 s close timeout), but before auth memory is still bounded only by the library's own limit. See [architecture.md](../../architecture.md#outpunchservernewconfig).
