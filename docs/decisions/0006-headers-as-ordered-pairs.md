# Headers travel as ordered name/value pairs

## Context and Problem Statement

Request and response headers travelled as a JSON object with one value per name, so repeated
headers lost values (two `Set-Cookie` lines reached the caller as one), each adapter collapsed
repeated request headers its own way, and values that are not ASCII were dropped or garbled
([Q8 (repeated headers)](../questions/closed/Q8-repeated-headers.md) gives the details; the
transparency audit of 2026-12-21, items S1, R4, R5 and S2, found them). How should headers travel?
This ADR also corrects how Rails hooks meet the raw URL fields of
[ADR 0005 (raw request target)](0005-raw-request-target-on-the-wire.md), whose consequences say a
hook that rewrites `payload[:path]` or `payload[:query]` no longer changes what a new client
forwards: that is no longer so (below).

## Considered Options

* Ordered name/value pairs in a new field, the old map as a fallback
* A `set_cookies` field for responses only
* Ordered pairs replacing the map
* Comma-joined repeats in the map

## Decision Outcome

Chosen option: "Ordered name/value pairs in a new field, the old map as a fallback", because it is
the user's decision (2026-12-21, Q8 (repeated headers)), with the standing rule that the tunnel never
normalises or rewrites HTTP beyond the hop-by-hop headers a proxy must drop.

* `request` and `response` messages carry `header_pairs`, a list of
  [header pairs](../glossary.md#header-pair): `[name, value]`, or `[name, base64 of the value,
  "base64"]` when the value's bytes are not UTF-8. Left out of the JSON only when there are none to
  send (an older peer, an error response, a Rails hook that edited only the map); an empty list is
  sent and means no headers.
* Each adapter fills the request's pairs exactly as its framework gives them: repeats, order and name
  case. The core drops the hop-by-hop headers (`Connection` and the headers it names, `Keep-Alive`,
  `Proxy-Connection`, `Proxy-Authenticate`, `Proxy-Authorization`, `TE`, `Trailer`,
  `Transfer-Encoding`, `Upgrade`), `Content-Length` beside a `Transfer-Encoding`, and `Host` (pending
  [Q10 (host header)](../questions/open/Q10-host-header.md)). The Rack and Rails adapters drop the
  caller's `Connection` and the headers it names themselves, before the `before_proxy` hook runs, so
  the core's pass cannot remove a header the hook added.
* The client forwards the pairs, each value's bytes as they are, and fills the response's pairs with
  every header the local service sent, less the hop-by-hop ones. Adapters write the response pairs
  back, repeats kept.
* `headers` keeps being sent both ways and is read when a peer sends no pairs.
* Rails hooks: with a client that reads the newer fields, a field a hook edits is never silently
  ignored. When `before_proxy` changes only `payload[:headers]`, the controller sends no pairs; when
  it changes only `payload[:path]` or `payload[:query]`, no raw fields; so the client uses the edited
  ones. When `after_proxy` changes only `result[:headers]`, the controller writes the map instead of
  the pairs. A hook that edits the newer fields gets those used. An older client reads only the older
  fields, so while any is in use a hook must make its edit in both.

### Consequences

* Good, because repeated headers, header values that are not ASCII, and the caller's
  `Content-Length` (an empty POST's `0`) reach the other side.
* Good, because servers and clients of either version work together: an older peer reads the map as
  before, and a newer one falls back to it.
* Bad, because an older peer still gets one value per name until it is upgraded.
* Bad, because every message carries its headers twice.
* Good, because Rails hooks written for the map or the decoded URL (`before_proxy` editing
  `payload[:headers]`, `payload[:path]` or `payload[:query]`, `after_proxy` editing
  `result[:headers]`) keep working, a header they strip or override included.
* Bad, because such a hook gives up the newer fields for that request: the caller's headers then
  travel one value per name, and the URL decoded, as with an older peer.
* Bad, because order and case are only what each framework and HTTP library keep: hyper (axum, the
  client) lowercases names and groups repeats by name, Rack joins repeated request headers into one
  value and names them `X-FOO`, and Rails on Rack 3 lowercases response names.
