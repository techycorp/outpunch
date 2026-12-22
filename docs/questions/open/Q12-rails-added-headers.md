# Q12 (rails added headers): what a Rails host adds to a tunnelled response

Status: open, for the user. Raised by the transparency audit of 2026-12-21, item S7.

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
