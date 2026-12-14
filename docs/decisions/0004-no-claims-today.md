# No claims today: ordinary tests in CI, assumptions in FINDINGS

## Context and Problem Statement

[ADR 0003](0003-in-process-libraries-get-ordinary-tests.md) made in-process libraries ordinary tests,
for the reasons it gives and on the evidence of the
[2026-12-13 claims reassessment](../research/2026-12-13-claims-reassessment.md). It left the network
group (TLS against badssl.com, Heroku's router, ruby-builder, rb-sys-dock) as claims in the legacy
manifest, `vendor-claims.toml`, pending Q4 to Q6 in [docs/open-questions.md](../open-questions.md),
and kept nmax from [ADR 0002](0002-claims-on-nmax-and-the-test-layout.md) for whatever stays a claim.
Is any of the network group worth keeping as a claim, and what do we do with facts about outside
systems that we can't or won't test?

This ADR supersedes ADR 0002's "nmax for whatever stays a claim" and ADR 0003's decision to keep the
network group in the legacy manifest.

## Considered Options

* Keep the network group as claims
* No claims today: ordinary tests in CI, assumptions in FINDINGS
* Keep a manual real tier

## Decision Outcome

Chosen option: "No claims today: ordinary tests in CI, assumptions in FINDINGS", because it is the
user's decision (2026-12-13).

* Claims, and nmax, are for remote or third-party systems the product relies on that our tests can't
  run and that are worth testing, such as a payments API. Outpunch has none worth testing today:
  Heroku's router is the only candidate, and the user leans towards leaving its facts as assumptions.
  A future integration of that kind reopens this decision.
* A fact about an outside system earns a test only if it protects real product code, and then as an
  ordinary unit, integration or system test that runs in CI, with no third-party site.
* A fact a simple test can settle is not a claim.
* Facts we can't or won't test are plain assumptions in `spec/FINDINGS.md`, with what was observed,
  when, and the evidence.
* A library fact worth recording is a comment citing the doc URL at the code that relies on it.
* So `vendor-claims.toml`, `vending-machine check` and the real tier go. How each network-group fact
  was settled is in Q4 to Q6 of [docs/open-questions.md](../open-questions.md).

### Consequences

* Good, because every test that remains runs in CI on every change it affects, on the OSes CI covers,
  instead of by hand.
* Good, because no test depends on a third-party site being up or unchanged.
* Good, because one fewer tool and one fewer checker: a fresh checkout needs no `vending-machine`.
* Good, because what we rely on but don't test is written down in one place, beside the findings
  that rely on it.
* Bad, because the client trusting the system's roots is tested only on Linux
  (`tls_system_roots.rs`, through `SSL_CERT_FILE`); on macOS and Windows the platform verifier reads
  the OS trust store, which a test can't change without adding a CA to it.
* Bad, because Heroku's router facts (a ping reaches the dyno, the pong comes back) are untested,
  resting on one production observation and one run of a since-deleted test.
* Bad, because expiry and host-name checks are left to rustls and the platform verifier with no test
  of ours, so no test of ours would notice if either stopped making them.
* Bad, because a doc-URL comment and an assumption are checked by nothing, so they can go stale
  when the library or service changes.
