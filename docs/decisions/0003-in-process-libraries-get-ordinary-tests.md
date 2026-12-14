# In-process libraries get ordinary tests, not claims

## Context and Problem Statement

[ADR 0002](0002-claims-on-nmax-and-the-test-layout.md) moved every [claim](../glossary.md#claim) that
needs no network onto [nmax](../glossary.md#nmax), each checked against a wrong world per clause, with its
real code run only in the local [real tier](../glossary.md#real-tier). The 2026-12-13 reassessment of
those 38 claims ([docs/research/2026-12-13-claims-reassessment.md](../research/2026-12-13-claims-reassessment.md))
found most of them weak or bad as claims, and names the patterns behind that ("Patterns"). Most of
them are about libraries that run inside our own process. Which facts about outside systems should
stay claims, and how are the rest checked?

This ADR supersedes ADR 0002's decision that every claim that needs no network moves onto nmax.

## Considered Options

* Keep all claims on nmax
* In-process facts as ordinary tests
* Drop the in-process checks entirely

## Decision Outcome

Chosen option: "In-process facts as ordinary tests", because it is the user's decision (2026-12-13),
on the evidence of the reassessment.

* A fact about an outside system is a claim only when our tests replace that system with a
  [stand-in](../glossary.md#stand-in), or when our code reaches it across a process or network boundary.
* In-process libraries get ordinary tests (unit, integration or system, by need) that run in CI:
  tokio, axum, tokio-tungstenite, ws, PyO3, pyo3-async-runtimes, CPython, the Ruby VM and C API,
  Ruby IO and fork, Puma, websocket-driver, Node's runtime.
* OS behaviour our ordinary CI tests already exercise (such as kernel TCP back-pressure) needs no claim.
* A good source claim becomes a one-line comment at the code that relies on it, citing the doc URL.
* The [network group](../glossary.md#network-group) (TLS against badssl, Heroku, ruby-builder,
  rb-sys-dock) stays in the [legacy manifest](../glossary.md#legacy-manifest), pending the open
  questions Q4 to Q6 in [docs/open-questions.md](../open-questions.md).
* What still holds of ADR 0002: the per-package test layout, "vendor" retired as a name, and nmax for
  whatever stays a claim.

### Consequences

* Good, because the checks of in-process libraries run in CI on every change, on the OSes and
  language versions CI covers, instead of only in the local real tier.
* Good, because facts a product test already covers on the real library are no longer checked twice.
* Good, because a documented fact sits next to the code that relies on it, with its source.
* Bad, because those facts lose nmax's per-clause wrong-world discipline: nothing shows that an
  ordinary test goes red in the world where the fact is false, so it can pass for the wrong reason.
* Bad, because a dependency upgrade that changes one of those facts shows up only as an ordinary test
  failure, not as a named claim failing.
* Bad, because a source comment is checked by nothing; it can go stale when the library changes.
* Bad, because two checkers still run side by side until the network group is settled.
