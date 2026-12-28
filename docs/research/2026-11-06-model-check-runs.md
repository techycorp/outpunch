# The model checking runs, with numbers, 2026-11-06

A dated record of what TLC did on the models in [spec/](../../spec/README.md), as it was written; `RunDrop.cfg` and
`RunDropOther.cfg` were run again after the fixes of F3 and F4. The counts of checks, planted bugs and
traces are those of 2026-11-08, when F8's were added. What the columns mean is in
[HOW-IT-WORKS.md](../../spec/HOW-IT-WORKS.md), the findings in [FINDINGS.md](../../spec/FINDINGS.md).

| Config | Instance | Distinct states | Generated | Depth | Time | Result |
|---|---|---|---|---|---|---|
| `EmptySecret.cfg` | 2 conns, 1 service, 2 requests, secret empty | 15,876 | 70,309 | 15 | 1 s | pass |
| `Tunnel.cfg` | 2 conns, 1 service, 2 requests | 1,630,132 | 7,441,309 | 31 | 187 s | pass (safety and liveness) |
| `LargeMsgs.cfg` | as above, 3 messages per connection | 6,687,823 | 33,683,434 | 35 | 59 s | pass (safety, symmetry) |
| `Large3Conns.cfg` | 3 conns, 2 services, 1 request | 16,029,038 | 94,382,384 | 38 | 204 s | pass (safety, symmetry) |
| 3 conns, 1 service, 2 requests | (attempted) | over 17,500,000 and growing, 7.1M queued at depth 20 | | | stopped | did not finish |
| `LargeSim.cfg` | 3 conns, 2 services, 3 requests, 3 messages | not exhaustive: 200,000 random behaviors of up to 80 steps | | | ~70 s | no violation found |
| `Flapping.cfg` | 2 eager clients, reconnecting | 1,834 | 4,611 | | 1 s | `Settles` violated (expected) |
| `RunDrop.cfg` | `run()` may be dropped | 4,771,268 | 21,770,605 | | minutes | pass (F3 fixed; before the fix it stopped at 9,912 states, violated) |
| `RunDropOther.cfg` | `run()` drops and drain deaths, safety and liveness | 21,495,796 | 120,107,301 | 33 | 2 h 53 min | pass |
| `AxumBridge.cfg` | 1 connection, 2 requests, axum path | 2,166 | 8,570 | 19 | 1 s | pass |
| `AxumStale.cfg` | same | 199 when it stopped | 456 | 7 | 1 s | violated (F7) |
| `RubyGvl.cfg` | 2 Ruby threads (push, request) | 31,034 | 101,407 | 22 | 3 s | pass |

The full manifest (`just tla-all`, 55 checks across 4 models) took 48 minutes before the F3/F4 fixes. Since
then the configs that used to stop at their first violation explore everything: `RunDropOther.cfg` alone
takes about 3 hours, and the whole manifest about 5. The checks that fail keep TLC's output in
`target/tlc/logs/`.

`just tla-mutants` planted 19 known bugs, 15 in `Tunnel.tla`, 3 in `AxumBridge.tla` and 1 in `RubyGvl.tla`: all 19 were
caught. One that accepts any token used to survive, until the check of the auth property was fixed. All 19 traces of the core's unit tests, of 1 to 25 events, were accepted by the core model.
