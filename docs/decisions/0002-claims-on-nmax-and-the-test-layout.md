# Claims on nmax, and one test layout per package

## Context and Problem Statement

outpunch's facts about outside systems are listed in `vendor-claims.toml` and checked by the legacy
`vending-machine check`, which only checks that a named test exists, not that it can fail. The 2026-12-06 claim
audit ([docs/research/2026-12-06-claim-audit.md](../research/2026-12-06-claim-audit.md)) found tests that pass for
the wrong reason. nmax 0.6.0, its successor, is public on crates.io, npm, PyPI and RubyGems, and checks each claim
against a wrong world per clause (nmax's `docs/migrating-from-vendor-claims.md`). Tests are spread across ad-hoc
locations, with real-tier tests under a `vendor` name. How do outpunch's claims move to nmax, and where do tests live?

## Considered Options

* Claims on nmax in each package's own `tests/claims/` (Ruby `spec/claims/`), one test layout per package, the
  network-dependent claims later
* Claims on nmax in a separate, unpublished Rust claims crate, other layouts unchanged
* Keep `vendor-claims.toml` and the legacy checker

## Decision Outcome

Chosen option: "Claims on nmax in each package's own `tests/claims/`", because it is the user's decision
(2026-12-13): claims sit beside the code that relies on them, and one layout serves every package.

* nmax is a Unix-only dev dependency from the public registries, kept off Windows in every language (the user,
  2026-12-10).
* Each package has one `tests/` (Ruby `spec/`) with `unit/`, `integration/`, `system/` where one exists, and
  `claims/`. "vendor" is retired as a name. Claim files keep the claim file-name patterns.
* Rust unit tests stay in `src/` (`*_tests.rs`); `tests/integration.rs` and `tests/claims.rs` are the entry files.
  Each published crate with claims declares the empty `real` feature, test-only metadata like its dev-dependencies.
* The claims that need no network move first. The network-dependent ones (badssl TLS, Heroku, ruby-builder,
  rb-sys-dock) stay in `vendor-claims.toml`, checked by the legacy checker, until they move; the manifest is then
  retired.
* The real tier runs locally, on demand, never in CI or the fast suite.

### Consequences

* Good, because every claim's wrong worlds are checked, so a test that passes for the wrong reason goes red.
* Good, because one layout makes each package's unit, integration and claim tests findable the same way.
* Bad, because the published Rust crates gain a `real` feature on crates.io that only the claim tests use.
* Bad, because two checkers run side by side until the network-dependent claims move.
