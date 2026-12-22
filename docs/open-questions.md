# Open questions

Q7 onward are one file each in [questions/](questions/): `open/` while waiting, `closed/` once
answered, such as [Q7 (url encoding)](questions/closed/Q7-url-encoding.md).

## The network group's claims (all resolved)

What becomes of the network group, the claims that needed the internet to test, which
[ADR 0003](decisions/0003-in-process-libraries-get-ordinary-tests.md) left in the legacy manifest,
`vendor-claims.toml`. Raised by nmax-director (its Q131 to Q133) after the
[2026-12-13 claims reassessment](research/2026-12-13-claims-reassessment.md). C numbers are the
[2026-12-06 claim audit](research/2026-12-06-claim-audit.md)'s.

### Q4. The 8 TLS claims against badssl.com — resolved: none of a to c; deleted, one rewritten

Raised by nmax-director as its Q131.

Problem: `vendor-claims.toml` lists 8 claims under `public-tls-endpoints`: seven under the
`tls_server.rs` fake (untrusted root C01, expired C03, wrong host C04, public CA chain through system
roots C05, TLS 1.2 only C06, TLS 1.0 only C07, TLS 1.1 only C08) and the self-signed refusal under
`connect-check.rb` (C09). Their tests in `crates/outpunch-client/tests/claims/claim_rustls.rs` run by
hand against badssl.com, never in CI. Only C03, C04 and C05 are tested; the other five are
assumptions. The audit found C01 checks only the error category, against a host whose other defects
it can't rule out; C06 never checks "only"; C07 and C08 don't say whose alert, and their wrong world
can't happen since rustls implements neither version; C09's test is the Rust crate on macOS against
a badssl leaf, while its consumer is the packaged gem on Linux and macOS refusing a self-signed IP
leaf.

- a) slim down: the version facts as source claims from the rustls docs (no TLS 1.0 or 1.1; the
  safe defaults are 1.2 and 1.3), one local self-signed rejection test, one real test that a public
  host validates through system roots, and expired and wrong-host as source claims
- b) fix all 8 against badssl.com
- c) make all 8 assumptions

Recommendation: a. rustls's docs already state the version policy (its "does not and will not
support" list, quoted in the audit's triage), and a local self-signed test needs no outside host.
Option a names no route for the untrusted-root claim (C01).

Decision (the user, 2026-12-13, relayed by nmax-director): keep only what proves real value to real
product code, as an ordinary test that runs in CI; no claims. All 8 claims and their tests are
deleted. C01 is covered by `crates/outpunch-client/tests/integration/tls.rs`'s
`rustls_rejects_a_certificate_outside_the_trust_store`. C06 is now
`client_agrees_on_tls_1_2_with_a_server_that_speaks_nothing_newer`, against a local TLS-1.2-only
server. C07 and C08 are a comment at `src/tls.rs` citing rustls's docs. C09's evidence is
`connect-check.rb` itself, run in CI by the gem smoke tests. C03, C04 and C05 are rustls's and the
platform verifier's own behaviour; our part, choosing that verifier, is covered by `tls.rs` and, on
Linux, `tls_system_roots.rs`.

### Q5. The 2 ruby-builder claims — resolved: deleted

Raised by nmax-director as its Q132.

Problem: `vendor-claims.toml` lists 2 claims under `ruby-builder`, both assumptions and the reason for
`extconf.rb`'s `BINDGEN_EXTRA_CLANG_ARGS` workaround: ruby-builder's Ruby 3.2.11 for ubuntu-26.04
defines `HAVE__BOOL` but not `HAVE_STDBOOL_H` (C38), and clang in gnu17 mode fails on those headers
without `stdbool.h` and parses them with it (C39). Their spec,
`bindings/ruby/spec/claims/ruby_builder_claim_spec.rb`, skips instead of failing when curl, tar or
clang is missing, and C39's parses only `special_consts.h` with the host's clang. CI's ruby-test 3.2
job builds the extension with the workaround on ubuntu-26.04.

- a) drop the real test and record both as observed, with CI's build as the evidence that matters
- b) fix the test and keep it

Recommendation: a.

Decision (the user, 2026-12-13, relayed by nmax-director): as Q4's rule. The spec and both manifest
entries are deleted, with nothing recorded in their place: CI's ruby-test 3.2 job, which builds the
extension, is the evidence, and `extconf.rb`'s comment names it.

### Q6. The rb-sys-dock claim — resolved: deleted

Raised by nmax-director as its Q133.

Problem: `vendor-claims.toml` lists 1 claim under `rb-sys-dock` (C40): the platform gem's cross-build
image sets the target-specific `BINDGEN_EXTRA_CLANG_ARGS_x86_64_unknown_linux_gnu`, which bindgen
prefers, and its Ruby 3.2 defines `HAVE_STDBOOL_H`, so that build does not need the workaround. It is
recorded as observed (2026-12-04, image `rbsys/x86_64-linux:0.9.126`), with no test because checking
it means pulling the multi-GB image, and is to be rechecked when rb_sys is upgraded. The audit rated
it OK, but its raw output isn't in the repo.

- a) keep it as an observed assumption, with no test
- b) a test that pulls the image

Recommendation: a.

Decision (the user, 2026-12-13, relayed by nmax-director): as Q4's rule. The manifest entry is
deleted; `extconf.rb`'s comment states the fact, and the weekly workflow's ruby-platform-gem job, which builds the
platform gem in that image, is the evidence.

## Host logging, Ruby step (merged to master; all resolved)

### Q1. `Process.daemon` and the Ruby log queue — resolved: a

Problem: `Process.daemon` forks without calling `Process._fork`, so a daemonized process keeps the
old log queue with no drain thread; once a logger is set, native events are dropped.

- a) accept it; it is noted in the extension's module comment
- b) hook `Process.daemon` and reset the queue after it returns

Decision: a. Self-daemonizing Ruby servers are legacy (Puma 5+ removed daemonize); deployments use
a process supervisor or a container.

### Q2. Order of Ruby-side events relative to native events — resolved: a

Problem: the Rails error and Rack stall events are written on the request thread, so they keep
Rails' request-id tag; their order relative to the core's events (written by the drain thread) is
not guaranteed.

- a) accept: keep the request-id tag, lose strict ordering
- b) queue them with native events: keep ordering, lose the request-id tag

Decision: a. No binding guarantees this order: only Ruby routes native events to the host's
logging (Python prints them to stderr, Node does not print them; docs/logging.md), while
host-side events are written directly.

### Q3. A stalled client is logged twice — resolved: a

Problem: the extension logs a stall when the outgoing queue is not drained, and Rack logs one when
the socket write times out. They are different detection points.

- a) keep both and document both in `docs/logging.md`
- b) drop one

Decision: a. Turning off the extension's check under Rack was tried and dropped: on Puma
terminating TLS itself, Rack's write timeout never fires, so a stalled client would queue requests
in memory without bound. See Limitations in `docs/logging.md`.
