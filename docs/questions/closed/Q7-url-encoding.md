# Q7 (url encoding): which form of the URL travels through the tunnel

Status: answered by the user, 2026-12-21. Recorded as
[ADR 0005](../../decisions/0005-raw-request-target-on-the-wire.md) (raw request target).

## Problem

The protocol does not say whether a request's path and query travel percent-encoded or decoded, and
the adapters disagree:

- Node and Rails decode the query, and the client joins it back as `k=v&k=v` unencoded: `?q=a%26b`
  arrives as `q=a&b`, and a value holding `#`, `=` or `%` is corrupted.
- axum and Rails decode `%2F` and `%3F` in the path, so `..%2F` can climb out of a `forward_to` path
  prefix (`http://host/base`).
- axum drops `?flag` and all but one of a repeated key; Rails flattens `a[]=1&a[]=2`.
- No test uses an encoded path or query.

## Options

- **a. Raw target as the wire form, old fields as a fallback.** Every adapter passes the raw encoded
  path and raw query string in new fields; the client appends them to `forward_to` unchanged and
  refuses dot segments that climb above its prefix. The decoded `path` and `query` keep travelling
  for old clients, and new clients use them when an old server sends no raw fields.
- **b. Keep the decoded map, re-encode in the client.** Fix each adapter's decoding and have the
  client percent-encode the path and query map. The original encoding (which characters were
  encoded) and repeated keys stay lost.
- **c. Leave it as it is.** Services keep receiving corrupted queries, and `..%2F` can escape the
  prefix.

## Recommendation

a: it is the only option that delivers the URL as sent, and it stays compatible with both older
clients and older servers.

## Outcome

Answered by the user 2026-12-21: "Q7 (url encoding) a: the wire form is the raw encoded path and raw
query string. Every adapter passes the raw request target in a new field, and the client appends it
to forward_to unchanged and refuses dot segments that climb above the forward_to prefix. Old decoded
fields stay as a fallback both ways."
