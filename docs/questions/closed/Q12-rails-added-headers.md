# Q12 (rails added headers): what a Rails host adds to a tunnelled response

Status: answered by main-director, 2026-12-21. Raised by the transparency audit of 2026-12-21, item S7.

## Problem

On a Rails host, a tunnelled response passes through a Rails controller and the app's middleware, and
both add to it:

- The controller layer adds the app's default headers (`X-Frame-Options`, `X-Content-Type-Options`,
  `Referrer-Policy` and others) when the local service did not set them, and
  `Content-Type: text/html` when it sent none.
- The middleware adds an `ETag`, can answer 304 instead of the service's 200, and adds
  `X-Request-Id`, `X-Runtime` and session cookies.

It needs the user because removing them trades the host app's protections for transparency.

## Options

- **a. Keep all of it** → tunnelled responses get the host app's security headers and caching; they
  are not what the local service sent.
- **b. Remove what the controller layer adds, keep the middleware** → headers are the local service's
  plus the middleware's; the app's login, hooks and service checks keep working. A tunnelled page no
  longer gets `X-Frame-Options` unless the local service sends it.
- **c. Mount the tunnel ahead of the app's middleware** → fully transparent, but the app's sessions and
  controller checks no longer apply to the tunnel, so mordor's access checks would need rebuilding.

## Recommendation

b.

## Outcome

Decided by main-director (not the user), 2026-12-21: a, keep what the Rails app and its middleware
add; it is the host app's normal behaviour. One exception: when the local service sent no
`Content-Type`, Rails must not invent one, because that mislabels the body.

Basis: the user said agents take their words too literally. "Send headers verbatim" was about not
losing or corrupting data, not about removing normal proxy behaviour. So the rule is that the tunnel
does not lose or corrupt what either side sent; the local service's own `Host`, dropped hop-by-hop
headers and headers the host app adds are normal proxy behaviour.

Built: the controller takes the invented type out after Rails commits the response. It is
`text/plain` when the base controller is `ActionController::API` (the default) and `text/html` when it
renders views. See [product.md](../../product.md#requestresponse).
