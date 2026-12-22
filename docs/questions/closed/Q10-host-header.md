# Q10 (host header): which `Host` the local service sees

Status: answered by main-director, 2026-12-21. Raised by the transparency audit of 2026-12-21, item R1.

## Problem

The tunnel drops the caller's `Host` and the client sends `forward_to`'s, so a caller of
`app.example.com` reaches the local service as `localhost:8080`. Nothing tells the service the
original host (no `X-Forwarded-Host`), so absolute URLs, cookie domains and routing by host come out
wrong. `Host` is not a hop-by-hop header, so this breaks the rule that the tunnel never rewrites HTTP.
It needs the user because sending it verbatim changes what every local service receives.

## Options

- **a. Keep rewriting it** → local services keep working as they are; the caller's host stays lost.
- **b. Send the caller's `Host` verbatim** → transparent. A local service that checks or routes by host
  rejects public names until it allows them (Vite and Rails dev servers do, by default), and an
  `https://` `forward_to` on shared hosting may route to the wrong site.
- **c. Send it verbatim, with a client setting that rewrites it to `forward_to`'s** → transparent by
  default, and those services have a way out; one more setting in the CLI and the Python and Ruby
  clients.

## Recommendation

c. StormSnap's API, today's one deployed local service, neither checks nor routes by `Host`.

## Outcome

Decided by main-director (not the user), 2026-12-21: a, keep sending `forward_to`'s `Host`, as reverse
proxies commonly do, with no setting, and document it
([product.md](../../product.md#requestresponse)).

Basis: the user said agents take their words too literally. "Send headers verbatim" was about not
losing or corrupting data, not about removing normal proxy behaviour. So the rule is that the tunnel
does not lose or corrupt what either side sent; the local service's own `Host`, dropped hop-by-hop
headers and headers the host app adds are normal proxy behaviour.
