# Q13 (memory before auth): bounding what an unauthenticated peer can make the server buffer

Status: open, for the user. Follows
[Q9 (response size limit)](../closed/Q9-response-size-limit.md).

## Problem

Q9 (response size limit) asked for a small cap on messages before auth. The adapters now close the
connection on a message over 8 KiB, but only after the WebSocket library has read it whole: up to
64 MiB on axum and 100 MiB on Node, per connection. Neither library has a supported way to raise its
limit once the peer has authenticated. It needs the user because a real bound costs a dependency or
relies on a private field.

## Options

- **a. Leave it, documented** → an oversized message can't authenticate or linger, but many
  connections at once can still make the server buffer that much each.
- **b. Bound it now** → the library refuses an oversized message from its first bytes. axum: do the
  WebSocket handshake ourselves, with a new direct dependency (tokio-tungstenite, already in the
  build through axum) that must move in step with axum. Node: write a private field of `ws`, which a
  minor release could rename.
- **c. Ask both libraries for a setting, and leave it until they have one** → no fragile code; no date.

## Recommendation

c. The same peer can already make the server buffer a request body of up to `max_body_size` (10 MB by default) per connection without authenticating, so a cap here lowers the worst case by about 6 to 10 times but closes nothing.
