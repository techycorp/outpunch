# Q11 (default accept header): the client adds `Accept: */*`

Status: answered by main-director, 2026-12-21. Raised by the transparency audit of 2026-12-21, item R6.

## Problem

When a caller sends no `Accept`, the client's HTTP library (reqwest) adds `Accept: */*`, and it has no
way to turn that off. By the HTTP standard a missing `Accept` means the same as `*/*`, so only a
service that logs or signs raw headers could tell. It needs the user because the only fix replaces a
library.

## Options

- **a. Keep it, documented** (`docs/product.md`) → one known exception to the transparency rule.
- **b. Replace reqwest with hyper-util, the layer under it** → no added header. A medium rewrite of the
  client's forwarding code, with timeouts and TLS to the local service to set up again.

## Recommendation

a.

## Outcome

Decided by main-director (not the user), 2026-12-21: a, "keep it and document it, since a missing
Accept and */* mean the same by the HTTP standard".
