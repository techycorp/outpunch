# Open questions

## The network group's claims (open with the user)

What becomes of the [network group](glossary.md#network-group), which
[ADR 0003](decisions/0003-in-process-libraries-get-ordinary-tests.md) leaves in the
[legacy manifest](glossary.md#legacy-manifest). Raised by nmax-director (its Q131 to Q133) after the
[2026-12-13 claims reassessment](research/2026-12-13-claims-reassessment.md). C numbers are the
[2026-12-06 claim audit](research/2026-12-06-claim-audit.md)'s.

### Q4. The 8 TLS claims against badssl.com — open

Raised by nmax-director as its Q131; open with the user.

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

### Q5. The 2 ruby-builder claims — open

Raised by nmax-director as its Q132; open with the user.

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

### Q6. The rb-sys-dock claim — open

Raised by nmax-director as its Q133; open with the user.

Problem: `vendor-claims.toml` lists 1 claim under `rb-sys-dock` (C40): the platform gem's cross-build
image sets the target-specific `BINDGEN_EXTRA_CLANG_ARGS_x86_64_unknown_linux_gnu`, which bindgen
prefers, and its Ruby 3.2 defines `HAVE_STDBOOL_H`, so that build does not need the workaround. It is
recorded as observed (2026-12-04, image `rbsys/x86_64-linux:0.9.126`), with no test because checking
it means pulling the multi-GB image, and is to be rechecked when rb_sys is upgraded. The audit rated
it OK, but its raw output isn't in the repo.

- a) keep it as an observed assumption, with no test
- b) a test that pulls the image

Recommendation: a.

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

Decision: a. No binding guarantees this order: Python and Node also deliver native events
through a queue (a drain thread, a threadsafe function), while host-side events are written
directly.

### Q3. A stalled client is logged twice — resolved: a

Problem: the extension logs a stall when the outgoing queue is not drained, and Rack logs one when
the socket write times out. They are different detection points.

- a) keep both and document both in `docs/logging.md`
- b) drop one

Decision: a. Turning off the extension's check under Rack was tried and dropped: on Puma
terminating TLS itself, Rack's write timeout never fires, so a stalled client would queue requests
in memory without bound. See Limitations in `docs/logging.md`.
