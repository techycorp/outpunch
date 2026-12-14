# Claims reassessment, 2026-12-13

Whether each claim moved to nmax is worth keeping as a claim. Three independent reviewers did the
reassessment; nmax-director relayed their verdicts. Read-only, at commit `f15e189`: both tiers were
run and green, and no mutants were made.

Scope: the 38 claims migrated to nmax in [#10](https://github.com/techycorp/outpunch/pull/10) to
[#14](https://github.com/techycorp/outpunch/pull/14) and
[#16](https://github.com/techycorp/outpunch/pull/16) (the Status section of the
[2026-12-06 claim audit](2026-12-06-claim-audit.md#status-2026-12-13) lists them). The
[network group](../glossary.md#network-group), still in the
[legacy manifest](../glossary.md#legacy-manifest), is out of scope; its open questions are Q4 to Q6
in [docs/open-questions.md](../open-questions.md).

[ADR 0003](../decisions/0003-in-process-libraries-get-ordinary-tests.md) rests on this record.

## Summary

| Verdict | Count |
|---|---|
| Good | 12 |
| Weak | 16 |
| Bad | 10 |

These are the totals as relayed. The lines below count 13 good and 15 weak: the Rust group's heading
says 2 good and 6 weak, while its lines give 3 good (C21, C34, C35) and 5 weak. The verdicts are kept
as relayed; the discrepancy is not resolved here.

C numbers are the claim audit's.

## Rust (2 good, 6 weak, 2 bad)

- C12 timeout tie: BAD. It changes only an invisible edge case and exists to keep a TLA+ invariant honest; the real-time case is an assumption anyway.
- C13 mpsc cancelled send: WEAK. tokio documents it verbatim (cancel safety), and the adapters drop non-pending messages anyway.
- C15 abort runs destructors: WEAK. Documented, and server_tests.rs:838/:862 prove it via PendingGuard on real tokio.
- C16 runtime shutdown: BAD. No shipped setup drops its runtime (the Ruby runtime is a static OnceLock; Python and Node use the library's global runtime).
- C14 oneshot sender dropped: WEAK. Basic documented behaviour, covered end to end by product tests; if false, a 502 becomes a 504.
- C20 Notify permit: WEAK. Documented verbatim; the ONCE clause is relied on by nothing (without_gvl makes a fresh Notify each pass).
- C17 panic isolation: WEAK. Default documented behaviour; dead_callback_unregisters_service proves more (the drop happens during unwinding).
- C21 Mutex cancelled lock: GOOD. An undocumented handoff-then-drop race; if false, Ruby next_outgoing hangs; no product test covers it.
- C34 axum delivers pings: GOOD. A cross-library interop fact the docs don't state; the heartbeat depends on it.
- C35 axum answers pings: GOOD. The held-back-pong wrong world is reachable, and the client idle check needs the pong. Scope gap: unsplit socket, while the adapter splits it.

## Python (6 good, 5 weak, 1 bad)

- run_releases_the_gil: WEAK. It's PyO3's documented purpose; what can break is our detach placement; the real check runs only in the local tier.
- run_connection_future: WEAK. RAISES duplicates the CI test in tests/integration/test_run.py and BOUND is the API contract; only OFF_LOOP adds value.
- cancel_drops_the_connection: GOOD. It's how users stop a tunnel; positive EOF evidence; open-before preconditions.
- run_connection_is_refused (port 1): BAD. Nothing relies on it; test-setup trivia; its stand-in is the real subject.
- pyo3_check_signals (source): GOOD. The Ctrl-C fix rests on it.
- pyo3_attach_inside_detach (source): WEAK. It quotes PyO3's test suite, not a promise; a breakage would be loud.
- tokio_block_on_current_thread (source): GOOD. If false, Ctrl-C breaks silently.
- tokio_abort_then_await (source): GOOD. "Closes before raising" rests on it.
- async_runtimes_multi_thread (source): GOOD. Real reliance, though it understates why.
- tokio_join_set_drop_aborts (source): GOOD. "In-flight requests are aborted" rests on it.
- main_thread_is_the_signal_thread (12 quotes): WEAK. Python's signal docs say it in one line; pinned to 3.13 only.
- main_thread_before_3_13 (assumption): WEAK. It exists only because of the route above, and it's misnamed (it covers 3.14 too).

## TypeScript (1 good, 3 weak)

- ws ping echo: WEAK. server.ts ignores the payload, so the ECHOES wrong world breaks nothing; "no pong" isn't modelled; EMITS is covered by server.test.ts.
- ws send callback: GOOD. The crux of flush() and its stall timer (F5/F7).
- net socket.write (source): WEAK. Little information.
- kernel back-pressure (assumption): WEAK. Textbook TCP, and the F7 test exercises it in CI.

## Ruby (3 good, 2 weak, 7 bad)

- full_hijack_returns_the_client_socket: BAD. It's the Rack 3 definition, proven in spec/integration/connection_spec.rb from :67.
- full_hijack_server_writes_nothing_of_its_own: WEAK. CI covers it, and Puma's response.rb:87/:123 states it.
- write_nonblock wait_writable: BAD. Documented verbatim; connection_spec.rb:100 covers it.
- wait_writable nil: BAD. It runs on a UNIX socket the product never uses; NOT_EARLY isn't relied on.
- websocket-driver ping/pong: GOOD. Real gem, both clauses load-bearing, and no Ruby test checks the pong.
- kernel_fork / process_fork: BAD. Documented; logging_spec.rb:215 covers it; nothing uses Process.fork.
- without_gvl2 skips on pending interrupt: GOOD. If it raised instead, that's UB through Rust frames.
- VM timer: BAD. Nothing relies on it, and it's timing-based.
- Thread#raise unblocks: GOOD. Every clause load-bearing.
- Thread#wakeup unblocks: WEAK. The UBF clause isn't relied on; the rest is covered by gvl_spec.rb:239 and interrupt_spec.rb.
- run_connection_is_refused: BAD. Test trivia; partly tests our own error text.

## Patterns

- Most restate a library's docs or duplicate a product test already on the real library in CI.
- In-process stand-ins are canned answers nothing else uses, so the fast tier checks only the assertion lines and the real code runs only in the local tier.
- Wrong worlds were picked to fit the assertion, not what breaks the product. "Relied on by" headers overstate.
- Source claims are pinned and never compared with the lockfile.
- Gap: under Puma's own TLS, the F7 write timeout doesn't apply.

The gap is recorded in [docs/testing-holes.md](../testing-holes.md#f7-write-timeout-under-pumas-own-tls).
