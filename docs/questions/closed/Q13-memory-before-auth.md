# Q13 (memory before auth): bounding what an unauthenticated peer can make the server buffer

Status: answered by main-director, 2026-12-21. Follows
[Q9 (response size limit)](Q9-response-size-limit.md).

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

## Outcome

Decided by main-director (not the user), 2026-12-21: a, leave it, documented, with an item in
[future.md](../../future.md#bound-memory-before-auth). No workaround for the libraries, and no issues
opened on their projects. So the 8 KiB check closes the connection, but only after the library has
read the message whole: before auth, memory is bounded only by the library's own limit
([architecture.md](../../architecture.md#outpunchservernewconfig)).

Basis, for this and the two questions decided with it ([Q10 (host header)](Q10-host-header.md) and
[Q12 (rails added headers)](Q12-rails-added-headers.md)): the user said agents take their words too
literally.
