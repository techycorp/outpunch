# Headers travel as ordered name/value pairs

## Context and Problem Statement

Request and response headers travelled as a JSON object with one value per name, so repeated
headers lost values (two `Set-Cookie` lines reached the caller as one), each adapter collapsed
repeated request headers its own way, and values that are not ASCII were dropped or garbled
([Q8 (repeated headers)](../questions/closed/Q8-repeated-headers.md) gives the details; the
transparency audit of 2026-12-21, items S1, R4, R5 and S2, found them). How should headers travel?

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
  "base64"]` when the value's bytes are not UTF-8. Left out of the JSON when empty.
* Each adapter fills the request's pairs exactly as its framework gives them: repeats, order and name
  case. The core drops the hop-by-hop headers (`Connection` and the headers it names, `Keep-Alive`,
  `Proxy-Authenticate`, `Proxy-Authorization`, `TE`, `Trailer`, `Transfer-Encoding`, `Upgrade`),
  `Content-Length` beside a `Transfer-Encoding`, and `Host` (pending the choice about `Host`).
* The client forwards the pairs, each value's bytes as they are, and fills the response's pairs with
  every header the local service sent, less the hop-by-hop ones. Adapters write the response pairs
  back, repeats kept.
* `headers` keeps being sent both ways and is read when a peer sends no pairs.

### Consequences

* Good, because repeated headers, header values that are not ASCII, and the caller's
  `Content-Length` (an empty POST's `0`) reach the other side.
* Good, because servers and clients of either version work together: an older peer reads the map as
  before, and a newer one falls back to it.
* Bad, because an older peer still gets one value per name until it is upgraded.
* Bad, because every message carries its headers twice.
* Bad, because a Rails `before_proxy` hook that edits `payload[:headers]` no longer changes what a
  new client forwards; it must edit `payload[:header_pairs]`.
* Bad, because order and case are only what each framework and HTTP library keep: hyper (axum, the
  client) lowercases names and groups repeats by name, Rack joins repeated request headers into one
  value and names them `X-FOO`, and Rails on Rack 3 lowercases response names.
