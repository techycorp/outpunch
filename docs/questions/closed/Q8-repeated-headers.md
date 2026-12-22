# Q8 (repeated headers): how repeated and non-ASCII headers travel through the tunnel

Status: answered by the user, 2026-12-21. Recorded as
[ADR 0006](../../decisions/0006-headers-as-ordered-pairs.md) (header pairs).

## Problem

Headers travel as a JSON object, one value per name (`headers: {"name": "value"}`), so:

- A response with two `Set-Cookie` lines reaches the caller with only the last one; repeated
  `Link`, `WWW-Authenticate`, `Vary` and `Cache-Control` lines lose values the same way.
- Repeated request headers collapse differently per adapter: axum keeps the last, Node joins most
  with `, ` and keeps only the first of some, Puma joins them for Rails.
- Values that are not ASCII are dropped (axum, the client's responses), garbled (Node) or fail the
  request (Rails).

## Options

- **a. A `set_cookies` field only.** Add a list for `Set-Cookie` on responses, the one header that
  cannot be joined; leave every other header in the map.
- **b. Ordered pairs for every header, replacing the map.** Requests and responses carry headers as
  an ordered list of name/value pairs. Breaking: older peers read only the map.
- **c. Comma-join repeats into the map.** Keeps the format; wrong for `Set-Cookie`, whose values
  contain commas.

## Recommendation

a: it fixes the header that breaks sessions today with the smallest change and no compatibility
cost.

## Outcome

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
([Q10 (host header)](Q10-host-header.md), [Q12 (rails added headers)](Q12-rails-added-headers.md)). Header
pairs stay as decided.
