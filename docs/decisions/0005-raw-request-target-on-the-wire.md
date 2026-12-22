# The raw request target is the wire form of the URL

## Context and Problem Statement

The protocol did not say in which form a request's path and query travel, and each adapter chose
its own ([Q7 (url encoding)](../questions/closed/Q7-url-encoding.md) gives the details). The Node and
Rails adapters decoded the query and the client joined it back as `k=v&k=v` unencoded, so
`?q=a%26b` reached the local service as `q=a&b`, and `#`, `=` or `%` in a value corrupted it. axum
and Rails decoded `%2F` and `%3F` in the path, so `..%2F` could climb out of a `forward_to` path
prefix such as `http://host/base`. axum dropped `?flag` and repeated keys; Rails flattened
`a[]=1&a[]=2`. No test used an encoded URL. Which form should travel, and how does the client keep a
path inside `forward_to`?

## Considered Options

* The raw request target as the wire form, the old decoded fields as a fallback
* Keep the decoded map, and re-encode it in the client
* Leave it as it is

## Decision Outcome

Chosen option: "The raw request target as the wire form, the old decoded fields as a fallback",
because it is the user's decision (2026-12-21, Q7 (url encoding) a).

* Every adapter passes the raw request target in two new `request` fields: `raw_path`, the path after
  the tunnel prefix and service (`/tunnel/<service>/`, or the Rails `route_prefix`) as sent, percent-encoding intact, and `raw_query`, the query string after `?`
  as sent, absent when empty. Both are optional and left out of the JSON when absent.
* The client appends them to `forward_to` unchanged: no decoding, no re-encoding.
* The client refuses, with a 400 and without forwarding, a path whose dot segments climb above the
  `forward_to` prefix, reading each segment as a local service might (decoded once, `/` and `\` both
  separators), and refuses too when the URL about to be sent, parsed as its HTTP client parses it,
  has a path outside `forward_to`'s. Both checks apply to the decoded `path` from an older server too.
* `path` and `query` keep being sent, for clients that predate the raw fields; a client uses them
  when a server sends no `raw_path`.

### Consequences

* Good, because the local service receives the URL the caller sent, byte for byte, whatever it
  contains: encoded separators, repeated keys, flags, bracket keys.
* Good, because one rule, in the client, keeps every path inside `forward_to`, whichever adapter or
  server version sent it.
* Good, because servers and clients of either version work together: an old client reads the
  decoded fields as before, and a new client falls back to them from an old server.
* Bad, because an old client behind a new server still gets the decoded fields, with their
  corruption and no climb check, until it is upgraded.
* Bad, because a request carries its path and query twice.
* Bad, because a Rails `before_proxy` hook that rewrites `payload[:path]` or `payload[:query]` no
  longer changes what a new client forwards; it must rewrite `payload[:raw_path]` and
  `payload[:raw_query]` instead.
* Bad, because the client's HTTP library resolves `.` and `..` segments that stay inside the prefix
  (`a/../b` is sent as `b`), so those reach the service resolved, not as sent.
* Bad, because the climb check guesses how a local service reads a path: a service that decodes
  twice, or treats other characters as separators, is not covered.
