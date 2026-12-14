# Claim audit, 2026-12-06

Every claim in `vendor-claims.toml`, checked against the test that backs it and the code or spec
that relies on it. Read-only: code and vendor source on disk only, no probes against real systems.
Audited at commit `8a9b862`; `vending-machine check` passed (15 fakes, 40 claims, 2 observed).

Prompted by a claim elsewhere whose statement ("runs without prompting") its test could not reach.

## Method

- C01-C40 are the `[[fake.claim]]` entries in file order (manifest line in the table).
- For each claim:
  - map each part of the statement to an assertion;
  - write ¬C as a concrete world and check the assertion fails there;
  - check positive controls for refusal claims;
  - compare the setup with real use by the consumer (settings, runtime, versions, OS);
  - check the consumer depends on exactly this behaviour;
  - check whether the test ever runs.
- Four auditor subagents drafted the rows, one per subject group. I re-read the code for every non-OK row and for some OK rows; the verdicts below are mine.
- A plan reviewer checked the method before the audit started.
- Blind check: see the end.

Verdicts:
- **OK:** the test asserts the statement, in a setup that reaches the case, matching real use.
- **MISMATCH:** the test asserts less or something else, can't reach the case, or its setup differs from real use in a way that matters.
- **AMBIGUOUS:** the statement is too vague to pin the case.
- **UNDECIDABLE:** code alone can't decide it.

## Summary

| Verdict | Count |
|---|---|
| OK | 25 |
| MISMATCH | 10 |
| AMBIGUOUS | 2 |
| UNDECIDABLE | 3 |

Worst five:
1. **C11, Puma writes nothing after a full hijack.** The test app closes the socket before returning. If Puma did write its response, the write would go to a closed socket, so the test passes either way.
2. **C25, Thread#raise during `rb_thread_call_without_gvl2`.** The probe can't tell whether the exception came from `rb_thread_check_ints` or from the call itself. The binding relies on the call returning normally: a longjmp through Rust frames would skip drops.
3. **C21, a cancelled Mutex waiter.** The waiter is cancelled while the lock is still held. The race RubyGvl.tla models, where the lock is handed to the waiter just before it is dropped, is never reached.
4. **C09, the smoke script's refusal text.** It is backed by a Rust test run by hand on macOS, against badssl. The consumer is the packaged gem on Linux, with a different verifier, an IP-address name and an empty-roots edge case.
5. **C23, a pending interrupt skips the function.** The only pending interrupt tested is a wakeup. The binding also needs the call to return, not raise, when an exception is pending.

## Claims

| C# | manifest line | claim | test | verdict | reason | for OK |
|---|---|---|---|---|---|---|
| C01 | 8 | an untrusted root fails as an invalid peer certificate | vendor_rustls.rs::rustls_must_reject_an_untrusted_root | UNDECIDABLE | The test asserts only the error category, "invalid peer certificate" (vendor_rustls.rs:31). It is sound only if untrusted-root.badssl.com's sole defect is its root; the platform verifier maps every Apple trust failure to one error (rustls-platform-verifier apple.rs:213-235). | Check badssl's certificate once (dates, name), or assert the cause (`UnknownIssuer`, or the Apple trust code). |
| C02 | 12 | a self-signed certificate fails as an invalid peer certificate | vendor_rustls.rs::rustls_must_reject_a_self_signed_certificate | UNDECIDABLE | Same category-only assertion as C01. It is also filed under tls_server.rs, which never serves a self-signed leaf (tls_server.rs:22-32); the doc comment at vendor_rustls.rs:98 says it does. | Assert the cause; move the claim to its real consumers (connect-check.rb, the client). |
| C03 | 16 | an expired certificate fails as an invalid peer certificate | ...::rustls_must_reject_an_expired_certificate | OK | A verifier that ignored expiry would complete TLS and fail with "HTTP error". The test uses the production connector (src/tls.rs:13-16). | - |
| C04 | 20 | a certificate for another host fails as an invalid peer certificate | ...::rustls_must_reject_a_certificate_for_another_host | OK | wrong.host.badssl.com is not covered by the `*.badssl.com` wildcard, so a verifier that skipped name checks would get "HTTP error". The test uses the production `run_connection`. | - |
| C05 | 24 | a public CA chain validates through system roots | ...::rustls_must_accept_a_public_ca_chain_through_system_roots | OK | "HTTP error" appears only after a completed handshake. There are no bundled roots outside wasm and dev builds (rustls-platform-verifier Cargo.toml:27,55), so acceptance can only come from system roots. | - |
| C06 | 28 | a TLS 1.2 only server is accepted | ...::rustls_must_accept_a_tls_1_2_only_server | MISMATCH | "Only" is never checked. If badssl's port 1012 also spoke TLS 1.3, the test would pass even with rustls's `tls12` feature dropped. | Add a TLS-1.3-only control against the same port expecting a ProtocolVersion alert, or assert the negotiated version. |
| C07 | 32 | a TLS 1.0 only server ends the handshake with a TLS alert | ...::rustls_must_refuse_a_tls_1_0_only_server | AMBIGUOUS | "A TLS alert" doesn't say whose. The test asserts "received fatal alert" (vendor_rustls.rs:38), i.e. the server's alert. If the server answered with a TLS 1.0 ServerHello instead, rustls would send its own alert and report "peer is incompatible" (rustls client/hs.rs:705-710). The test would fail although "TLS 1.0 is unsupported", the only thing relied on (AGENTS.md), still holds. That is a false failure, not a false pass: acceptance would give "HTTP error" and an unreachable host an IO error. The Fails-if world is impossible because rustls has no TLS 1.0. | Say "the connection fails during the handshake with a TLS alert from either side", and accept both "received fatal alert" and "peer is incompatible"; or name the server's alert and assert its type. |
| C08 | 36 | a TLS 1.1 only server ends the handshake with a TLS alert | ...::rustls_must_refuse_a_tls_1_1_only_server | AMBIGUOUS | Same as C07, on port 1011. | As C07. |
| C09 | 46 | (connect-check.rb) a self-signed certificate fails as an invalid peer certificate | ...::rustls_must_reject_a_self_signed_certificate | MISMATCH | The consumer is the packaged gem on Linux (heroku-24) and macOS, refusing an IP-address self-signed leaf at wss://127.0.0.1 (connect-check.rb:100-121). The test runs the Rust crate by hand, in practice on macOS, against a DNS-named badssl certificate, so the Linux webpki path is never exercised. On Linux the error text depends on system roots being present (others.rs:106-109). | Back it with a test of the consumer's shape (self-signed IP leaf, cause asserted) run on Linux and macOS, or treat the smoke script's own CI run as the evidence and say so. |
| C10 | 54 | a full hijack returns the client's socket | puma_hijack_spec.rb::returns the client's socket from a full hijack | MISMATCH | The test only shows that writes reach the client (spec:54-64). connection.rb also reads with `readpartial` (:40) and needs a real socket with `write_nonblock`/`wait_writable` (:58,92,95); a write-only stream would pass. There is no Claim header. | Echo client bytes through the hijacked IO and assert it is a socket (`write_nonblock`), or narrow the statement; add the header. |
| C11 | 58 | after a full hijack the server writes nothing of its own | puma_hijack_spec.rb::writes nothing of its own to a fully hijacked socket, whatever the app returns | MISMATCH | The app closes the socket before returning (spec:52-57). If Puma wrote its response, the write would hit a closed IO, so `eq(HIJACKED_BYTES)` passes either way. Production leaves the socket open (middleware.rb:18-20). Puma 8.0.2 does skip the write (response.rb:87), but this test doesn't show it. | Keep the socket open until Puma is done, e.g. close it from `rack.response_finished`; add the header. |
| C12 | 66 | timeout prefers a ready inner future at the same instant | vendor_tokio.rs::tokio_timeout_must_prefer_a_ready_inner_future_over_an_elapsed_deadline | OK | Both are ready at the same paused instant, and the test asserts `Ok("inner")`. The poll order Tunnel.tla:326-334 relies on is the same with real time (tokio timeout.rs polls inner first). | - |
| C13 | 70 | a cancelled send waiting for capacity does not deliver (Tunnel.tla) | ...::tokio_mpsc_send_must_not_deliver_when_cancelled_while_waiting_for_capacity | OK | A full capacity-1 channel, a send cancelled by timeout, then "fill" and `None` received. A delivering send would yield `Some`. This matches Tunnel.tla:136 and 326-334. | - |
| C14 | 74 | dropping a oneshot Sender makes its receiver resolve to an error | ...::tokio_oneshot_receiver_must_fail_when_its_sender_is_dropped | MISMATCH | The sender is dropped before the receiver is first polled (vendor_tokio.rs:54-56). The consumer is a receiver already parked in `resp_rx.await` (server.rs:216) and woken from another task. If ¬C, the test hangs rather than fails. | Park the receiver in a spawned task, then drop the sender; bound the wait with a paused `timeout`. |
| C15 | 78 | aborting a task runs its future's destructors (Tunnel.tla) | ...::tokio_abort_must_run_destructors_of_the_tasks_locals | OK | The task is seen running, then aborted; the test asserts `is_cancelled` and the flag. This matches PendingGuard (server.rs:296-313) and Cancel/GuardDrop in Tunnel.tla. | - |
| C16 | 82 | runtime shutdown drops unfinished tasks' futures | ...::tokio_runtime_shutdown_must_run_destructors_of_unfinished_tasks | OK | `drop(runtime)` on multi_thread sets the flag. This backs CleanupGuard (server.rs:316-345) and RunDropped. Only `drop(Runtime)` is covered, and nothing in the modeled server uses another shutdown. | - |
| C17 | 86 | a panic ends only that task, runs destructors, JoinHandle reports it | ...::tokio_panicking_task_must_run_destructors_and_leave_the_runtime_running | OK | All three parts are asserted: `is_panic`, the flag, and a later task returning 7. This backs DrainDeath (CloseOnDrop, server.rs:347-365). | - |
| C18 | 94 | aborting a task runs its future's destructors (AxumBridge.tla) | ...::tokio_abort_must_run_destructors_of_the_tasks_locals | OK | `handle_ws` aborts its read and write tasks (outpunch-axum lib.rs:181-187). The socket closes because their futures are dropped, which is exactly the tested behaviour. | - |
| C19 | 98 | a cancelled send waiting for capacity does not deliver (AxumBridge.tla) | ...::tokio_mpsc_send_must_not_deliver_when_cancelled_while_waiting_for_capacity | OK | AxumBridge.tla:117-122 Timeout during "sending" ends without appending to `outq`. This matches `timeout` around `outgoing_tx.send` (server.rs:211-223). | - |
| C20 | 106 | notify_one with no waiter stores a permit the next notified() takes | ...::tokio_notify_must_keep_a_permit_for_a_later_waiter | OK | The first `notified()` completes, and a second times out as the control. This matches gvl.rs's ubf (`notify_one` from another thread) before a later `notified()`. | - |
| C21 | 110 | a cancelled, still-waiting Mutex lock() neither acquires nor blocks later lockers | ...::tokio_mutex_lock_cancelled_while_waiting_must_not_block_later_lockers | MISMATCH | The waiter is dropped while the lock is held (vendor_tokio.rs:166-178), so it is never handed the permit. RubyGvl.tla's LockCancel also covers the release/cancel race, where the permit is assigned to the waiter before its future is dropped. There, only `Acquire::drop` returning assigned permits (batch_semaphore.rs:704-706) keeps later lockers unblocked. | Poll `lock()` once to queue it, release the lock, drop the waiter without polling again, then assert a fresh `lock()` succeeds under a paused timeout. |
| C22 | 114 | aborting a task runs its future's destructors (RubyGvl.tla) | ...::tokio_abort_must_run_destructors_of_the_tasks_locals | OK | The Ruby `handle_request` aborts its task on `Err` (ruby server.rs:161), and PendingGuard's drop removes the entry. The binding locks tokio 1.51.0 against the test's 1.50.0; the task files are identical. | - |
| C23 | 122 | without_gvl2 returns without calling its function when an interrupt is pending | ruby_gvl_spec.rb::skips the function of rb_thread_call_without_gvl2 when an interrupt is pending | MISMATCH | The only pending interrupt is `rb_thread_wakeup` (gvl_probe.c:21), which queues no exception. gvl.rs:69 and RubyGvl.tla A1 also need the call to return, not longjmp, when an exception is pending. That half is unasserted. | Add a case with a `Thread#raise` pending at entry, recording that the call returned before `rb_thread_check_ints`. |
| C24 | 126 | the VM timer leaves an interrupt pending on a GVL holder while another waits | ruby_gvl_spec.rb::leaves a timer interrupt pending ... | OK | The no-rival control gives `true`; with a busy rival over 300 ms it gives `false`. The model only needs the path to be reachable. | - |
| C25 | 130 | Thread#raise: ubf called, function returns, exception raised by rb_thread_check_ints | ruby_gvl_spec.rb::calls the unblocking function on Thread#raise ... | MISMATCH | `[true, true, false]` is also the result if `rb_thread_call_without_gvl2` itself raised (`after_check` stays 0; gvl_probe.c:50-52). "Raised by rb_thread_check_ints", i.e. the call returns normally, is unasserted, and gvl.rs relies on it. | Record a `gvl2_returned` flag between the call and `rb_thread_check_ints`, and assert it in the raise case. |
| C26 | 134 | Thread#wakeup: ubf called, rb_thread_check_ints raises nothing | ruby_gvl_spec.rb::calls the unblocking function on Thread#wakeup and raises nothing | OK | The full tuple and the thread value are asserted against a no-interrupt control. This matches gvl.rs:64-66 and the model's Wakeup. | - |
| C27 | 144 | Kernel#fork calls Process._fork (0 in child, pid in parent) | ruby_fork_spec.rb::calls Process._fork from Kernel#fork in both parent and child | OK | The hook is prepended exactly as in logging.rb:28; the child sees `[0]` and the parent a positive value. logging.rb only tests `pid.zero?`. | - |
| C28 | 148 | Process.fork calls Process._fork the same way | ruby_fork_spec.rb::calls Process._fork from Process.fork ... | OK | Same harness, the second entry point. | - |
| C29 | 157 | ws.send's callback waits until the frame is written | ws.test.ts::ws send callback must wait while the peer is not reading | OK | If the callback fired on queueing, all 50 would fire and `whilePaused < 25` would fail. The setup matches server.ts (ws 8.20.0, no deflate). Nit: the header wording differs from the manifest. | - |
| C30 | 161 | a ws server emits 'ping' and answers with a same-payload pong | ws.test.ts::ws server must emit ping events and answer pings with pongs | OK | Both payloads are asserted, and the default `autoPong` matches server.ts:28,134. | - |
| C31 | 170 | write_nonblock(exception: false) returns :wait_writable once buffers fill | ruby_io_spec.rb::returns :wait_writable ... | OK | A control write, then `:wait_writable`, exactly as connection.rb:92-93 branches. Ruby 3.3.5 and plain TCP match mordor. | - |
| C32 | 174 | wait_writable(timeout) returns nil after about that long | ruby_io_spec.rb::returns nil from wait_writable after its timeout ... | OK | Returns nil in 0.25-1.0 s for 0.3 s, against an immediately-writable control; the consumer uses only truthiness (connection.rb:95). Nit: if the timeout were ignored the test would hang, not fail. | - |
| C33 | 178 | server-side websocket-driver emits :ping and writes a same-payload pong | websocket_driver_spec.rb::emits :ping for a client ping and answers it with a pong | OK | Built as in production (`Driver.rack` + `start`); the exact pong bytes `8A 01 70` are asserted. 0.8.0 in the test vs 0.8.2 in mordor share the ping path. | - |
| C34 | 187 | axum delivers a client ping as Message::Ping | vendor_axum.rs::axum_must_deliver_client_ping_frames_to_the_handler | OK | Asserts `Ping("p")` then `Text("after")`; axum 0.8.8 in both test and production. | - |
| C35 | 195 | a client ping to a reading axum handler yields Message::Pong in tokio-tungstenite | vendor_axum.rs::axum_must_answer_a_client_ping_with_a_pong_the_client_sees | OK | The handler keeps reading, as production does, and `Pong("p")` is asserted. The client's `last_heard` refresh relies on it (client lib.rs:167-172). | - |
| C36 | 203 | a ping through Heroku's router is answered with its pong | vendor_heroku.rs::heroku_must_answer_a_websocket_ping_with_its_pong | MISMATCH | The test itself is sound. But its named consumer, Tunnel.tla, models no pongs (README: R31 "client code, not modeled"); the real consumer is the client's idle check (client lib.rs:150-209). Without `OUTPUNCH_HEROKU_WS_URL` the test returns early and reports a pass (vendor_heroku.rs:37-40). | File the claim under crates/outpunch-client/src/lib.rs; make a missing URL a visible skip, not a pass. |
| C37 | 207 | Heroku's router forwards a client's ping to the dyno | observed | UNDECIDABLE | The reasoning discriminates (a router answering pings itself would leave the dyno silent and get the client evicted at 90 s), but the raw logs aren't in the repo; only prose in the manifest and FINDINGS.md. It also doesn't rule out the router keeping the dyno alive by other means. | Commit the raw server and client log excerpts, ideally a server-side record of each received ping. |
| C38 | 216 | ruby-builder 3.2.11 (ubuntu-26.04) has HAVE__BOOL but not HAVE_STDBOOL_H | ruby_builder_spec.rb::defines HAVE__BOOL but not HAVE_STDBOOL_H in the ubuntu-26.04 build | OK | Positive control (24.04 has it); HAVE__BOOL is asserted before the negative match. CI's ruby-test 3.2 runs on ubuntu-26.04 with 3.2.11. | - |
| C39 | 220 | gnu17 clang fails on the headers without stdbool.h and parses them with it | ruby_builder_spec.rb::fails to parse in gnu17 without stdbool.h, and parses with it | MISMATCH | Only `special_consts.h` is parsed, on the host's clang (Apple, Darwin target, under `just test-vendor`). The consumer, extconf.rb, needs rb-sys's full wrapper to parse under bindgen's libclang on Linux; only CI's 3.2 job shows that. | Narrow the claim to special_consts.h and cite the CI 3.2 build for the rest, or parse `ruby.h` with `--target=x86_64-linux-gnu`. |
| C40 | 228 | rb-sys-dock sets the target-specific BINDGEN var (preferred) and its 3.2 has HAVE_STDBOOL_H | observed | OK | The evidence discriminates (printenv and config.h would differ), the image tag matches rb_sys 0.9.126, and bindgen's preference is confirmed in source (bindgen-0.72.1 lib.rs:1230-1247). Flag: the raw output isn't in the repo. | - |

## Flags

**Reachability.**
- No vendor test runs in CI. They are `#[ignore]` (Rust) or excluded `:vendor` specs (Ruby), run only by hand through `just test-vendor`.
- That means the Rust ones run on the developer's macOS (Apple verifier), and the Ruby ones only on Ruby 3.3.5, while CI covers 3.1-3.3 and the gem ships for 3.1-4.0.
- vendor_heroku.rs reports a pass when its URL is unset.

**Misfiled claims (consumer is not the [[fake]] path).**
- C02-C08 sit under tls_server.rs, which encodes only C01-like behaviour (a valid localhost leaf from a private CA). Their consumer is the production client and the TLS policy in AGENTS.md.
- C36 sits under Tunnel.tla, which has no pongs.

**Beliefs relied on that no claim states.**
- *TLS:*
  - on Linux the verifier trusts `SSL_CERT_FILE` (tls_system_roots.rs and connect-check `--trusted-tls` observe it, but it isn't in the manifest);
  - macOS and Windows ignore `SSL_CERT_FILE` (connect-check.rb:165);
  - on Linux the refusal text needs system roots present.
- *tokio, assumed by RubyGvl.tla A4:*
  - a cancelled recv receives nothing;
  - `&mut JoinHandle` in `select!` is cancel-safe;
  - `notify_one` wakes an already-registered waiter;
  - cancelled send/lock return granted capacity;
  - unbounded send fails after the receiver drops;
  - `recv()` returns None only when all senders are gone.
- *Ruby C API, assumed by RubyGvl.tla:*
  - the entry check and ubf registration are atomic;
  - the VM timer never calls the ubf;
  - `rb_thread_check_ints` clears the flag;
  - Thread#kill, Timeout and signals behave like Thread#raise;
  - magnus `thread_check_ints` returns `Err` rather than longjmp.
- *Puma:* on an `ssl://` bind, hijack returns `MiniSSL::Socket`, whose `write_nonblock` blocks, so F7's write timeout is lost. This is already a known limitation in docs/logging.md. Heroku is plain TCP.
- *rb-sys on macOS:* oxidize-rb sets `BINDGEN_EXTRA_CLANG_ARGS_aarch64-apple-darwin`, so the stdbool workaround is ignored on macOS 3.2 builds; no claim records that macOS 3.2 has `HAVE_STDBOOL_H`.

**Fakes encoding unclaimed behaviour.**
- rack_hijack.rb sets no `rack.hijack_io`, while Puma 8 does. Its `StringIO` default has no `write_nonblock`, so specs using it exercise only connection.rb's blocking-write branch. Harmless (the middleware reads neither key), but unclaimed.

**Headers.**
- puma_hijack_spec.rb has no Claim/Fails if/Control headers.
- The control test in ws.test.ts has no header or claim.
- C14's "Fails if" describes a hang.
- ws.test.ts and websocket_driver_spec.rb headers differ slightly from the manifest wording.

**Observed evidence.** C37 and C40 keep no raw output in the repo, as the vendor-tests rule requires.

**Fakes outside the manifest's `fake_globs`** (from the 2026-12-05 inventory).
- *Our own code:* `fake_handle` (server_tests.rs), the RSpec doubles of the native connection, the Rails controller stubs, `HandOffLogger`, and the stand-in outpunch servers in gvl_spec.rb and lib_tests.rs. None imitates a vendor.
- *Vendor-supplied:* `Rack::MockRequest`.

## Systemic

1. **Tests are judged against the vendor, not against our use of it.** About half the MISMATCHes test a simpler case than the one the consumer hits. A receiver not yet parked (C14), a waiter never handed the lock (C21), only one kind of pending interrupt (C23), one header instead of the whole wrapper (C39), a closed socket instead of an open one (C11). The ¬C check was done for the statement, not for the consumer's case.
2. **Compound statements lose a part.** C10, C23, C25 and C39 each assert one part of a two-part statement.
3. **The `[[fake]]` path doubles as "consumer", and it is often wrong.** Seven TLS claims and C36 point at code that doesn't rely on them. Most of the manifest's "fakes" are consumers, not fakes.
4. **Vendor tests run on one developer machine**, never in CI and never on the OS or Ruby versions we ship. Several claims (C09, C39, the Ruby GVL facts) are OS- or version-sensitive.
5. **Error-category assertions** ("invalid peer certificate") make refusal tests depend on the external endpoint having exactly one defect (C01, C02).

## Blind check

A fresh reviewer got 10 claims with their manifest entries and test names. It got neither my verdicts nor the code paths, so it found the consumers itself.

- **Sample:** stratified, one claim I judged OK and one I judged not OK from each of the four subject groups, plus two at random, drawn with `random.Random(20261206)`: C01, C04, C08, C10, C11, C17, C21, C25, C32, C38.
- **Agreement before resolution: 6 of 10 (60%).**
  - Claims I judged OK: 4 of 5 agreed.
  - Claims I judged not OK: 2 of 5 agreed.
  - Pre-resolution, C07 and C08 were OK.

| C# | mine | blind | final | who moved | why |
|---|---|---|---|---|---|
| C01 | UNDECIDABLE | OK | UNDECIDABLE | nobody | The blind OK assumes untrusted-root.badssl.com's only defect is its root. The control (sha256.badssl.com) shows a different host is valid, not this one. The assertion is category-only, so code can't settle it. |
| C04 | OK | OK | OK | - | The blind reviewer notes no fake or code path relies on it beyond the TLS policy (the fake is localhost). That is the misfiling flag above. |
| C08 | OK | AMBIGUOUS | AMBIGUOUS (and C07) | me | The blind reviewer found the "whose alert" gap that group A had noted only as a nit. The statement is vague, and the test can fail where the relied-on policy still holds. |
| C10 | MISMATCH | OK | MISMATCH | nobody | The blind reviewer checked only that writes reach the client. connection.rb also reads from the hijacked IO (`readpartial`, :40) and needs socket calls (`write_nonblock`/`wait_writable`, :58,92,95), so a write-only stream would pass the test. |
| C11 | MISMATCH | MISMATCH | MISMATCH | - | Same reason, found independently (the socket is closed before the response). |
| C17 | OK | OK | OK | - | |
| C21 | MISMATCH | OK | MISMATCH | nobody | The blind reviewer judged the drop-through-`select!` path only. RubyGvl.tla's `LockCancel` (line 198) has no guard on `lockOwner`, so the model includes cancelling a waiter just as the lock is released. There tokio hands the permit to the waiter first, and only `Acquire::drop` returns it (batch_semaphore.rs:704-706). The test never reaches that path. |
| C25 | MISMATCH | MISMATCH | MISMATCH | - | Same reason, found independently. |
| C32 | OK | OK | OK | - | Blind caveat: observed on Ruby 3.3.5 only (the reachability flag). |
| C38 | OK | OK | OK | - | Blind caveat: CI asks for a floating "3.2", so a later ruby-builder build could change config.h. CI logs currently show 3.2.11 on ubuntu-26.04. |

**What the disagreements say.**
- Where the blind reviewer was more lenient (C10, C21), it judged the claim against the simplest consumer path; that is systemic issue 1.
- Where it was stricter (C08), it caught an ambiguity two auditors had seen but downgraded.
- So the main risk in this audit is under-calling vague statements, not over-calling mismatches.

## Triage, 2026-12-07

A decision for each of the 15 non-OK findings, plus C38 (found after the audit). This is triage only: no test was rewritten. Rewrites wait for nmax's per-clause milestone (Rust) and its Ruby wrappers (the Ruby wrapper was deferred indefinitely on 2026-12-08; see What happens next).

The four actions:
1. **Delete:** the claim and its test, when nothing relies on it.
2. **Narrow:** cut the statement to what the test asserts. This needs a red run for each clause.
3. **Downgrade:** the claim becomes an assumption: `unverified` in `vendor-claims.toml`, with how the belief was formed. Its test stays, marked `Status: not evidence`.
4. **Keep for rewrite:** downgraded meanwhile, and marked "rewrite pending". Only when the fix needs nmax features: nmax's audit response lists C06, C10, C11 and C25 as its targets.

| C# | action | reason |
|---|---|---|
| C01 | downgrade | Relied on by the client's TLS policy, so deleting it isn't allowed. Its test checks only the error category, against a host whose other defects it can't rule out. tests/tls.rs sees a related case in CI (a leaf from a CA outside the trust store), also category only. |
| C02 | delete (entry only) | Filed under tls_server.rs, which never serves a self-signed leaf; nothing there relies on it. The client TLS policy's reliance on self-signed refusal is recorded once, in C09's assumption, which names it. The badssl self-signed test stays, cited there as how the belief was formed. |
| C06 | keep for rewrite | By instruction: nmax's pilot replays it ("only" has no red run). Test kept. |
| C07 | downgrade | Statement doesn't say whose alert. The case where rustls refuses first can't be produced cheaply, so it can't be narrowed. |
| C08 | downgrade | Same as C07, on port 1011. |
| C09 | downgrade | Relied on by connect-check.rb's refusal check. The direct evidence is connect-check.rb itself in CI (installed gem, Linux and macOS), category only, with no TLS positive control on macOS. The Rust test checks a different shape. |
| C10 | keep for rewrite | connection.rb needs a readable socket with `write_nonblock`/`wait_writable`; the spec shows only that writes reach the client. Needs nmax's Ruby wrappers. |
| C11 | keep for rewrite | Vacuous: the socket is closed before the app returns. Needs nmax's Ruby wrappers. |
| C14 | downgrade | The test never reaches a receiver that is already waiting, and hangs rather than fails. The fix is a plain test edit, no nmax feature, so it isn't kept for rewrite. |
| C21 | downgrade | Relied on by the Ruby binding's `next_outgoing` (bindings/ruby/ext/outpunch/src/server.rs) and RubyGvl.tla's `LockCancel`. The test never reaches the release/cancel race. Plain test edit. |
| C23 | downgrade | Only a wakeup interrupt is tested. Plain spec edit. |
| C25 | keep for rewrite | The probe can't tell whether the call or `rb_thread_check_ints` raised. Needs nmax's Ruby wrappers. |
| C36 | downgrade, refiled | Moved from spec/Tunnel.tla (no pongs modelled) to its consumer, crates/outpunch-client/src/lib.rs (the idle check). The test passes when its URL is unset, and no passing run was seen. Plain test edit. |
| C37 | no change | Already an honest `observed` assumption; nmax's synthesis marks it n/a. |
| C39 | downgrade | Narrowing was planned but dropped. Its spec skips when curl, tar or clang is missing, which a tested claim may not do; the "unknown type name 'bool'" clause would need its own red run; and the spec asserts "no diagnostics" without the statement saying so. It was green on 2026-12-07 (Apple clang 17.0.0, Ruby 3.3.5). C38's spec in the same file skips the same way (below). |
| C38 (found after the audit) | downgrade | The audit rated it OK, but its spec skips instead of failing when curl or tar is missing (claims rule 6), the same flaw as C39. It is the reason for extconf.rb's workaround, so not deleted; narrowing wouldn't remove the skip; the fix is a plain spec edit, so not kept for rewrite. Green on 2026-12-07 (macOS, Ruby 3.3.5). |

**Counts:**

| Action | Count |
|---|---|
| Delete | 1 |
| Narrow | 0 |
| Downgrade | 10 (9 audit findings, plus C38 found after the audit) |
| Keep for rewrite | 4 (C06, C10, C11, C25) |
| No change | 1 |

Manifest after triage: 16 entries (C36 refiled under its own), 39 claims, 2 observed, 14 unverified.

**What code now rests on assumptions.** The code stays as it is; these are its assumptions now:
- **The client's TLS policy (src/tls.rs, AGENTS.md).**
  - The platform verifier refuses a leaf from an untrusted root (C01).
  - It refuses a self-signed leaf (C09).
  - TLS 1.0 and 1.1 endpoints fail (C07, C08). rustls 0.23.37 also lists "SSL1, SSL2, SSL3, TLS1 or TLS1.1" among what it "does not and will not support" (`rustls/src/manual/features.rs`, commit 4b455b819962978b4b6e009def15107ac5f4c5e8). That is a source for the policy itself, not for the alert.
  - TLS-1.2-only servers are accepted (C06).
- **The Rack adapter (connection.rb, middleware.rb).** Puma's full hijack returns the client socket, and Puma writes nothing afterwards (C10, C11).
- **Tunnel.tla and server.rs.** A dropped oneshot sender wakes a receiver that is already waiting (C14).
- **RubyGvl.tla, and gvl.rs in the Ruby binding.**
  - A cancelled `Mutex::lock` blocks no later locker, even in the release/cancel race (C21); the lock is in the binding's server.rs.
  - With an interrupt pending, `rb_thread_call_without_gvl2` skips its function and returns (C23).
  - After `Thread#raise`, it returns normally and `rb_thread_check_ints` raises (C25).
- **The client's idle check behind Heroku.** A ping through the router gets its pong back (C36).
- **extconf.rb.** ruby-builder's Ruby 3.2.11 for ubuntu-26.04 lacks `HAVE_STDBOOL_H` (C38), and the `-include stdbool.h` workaround is enough for rb-sys's full wrapper under bindgen on Linux (C39). CI's ruby-test 3.2 job builds with it on ubuntu-26.04 (run 47670069478).

**Also changed.** Docs that called these claims verified now say "assumed":
- spec/README.md, spec/HOW-IT-WORKS.md and spec/FINDINGS.md;
- the rack_hijack fake's header;
- a comment in ruby_builder_spec.rb;
- the self-signed test's docstring, which named tls_server.rs;
- docs/future.md (Thread#raise is assumed) and the puma_hijack_spec.rb header.

### What happens next

The plan for the claim cleanup. The phases and their order are the user's (2026-12-07); the placements the writer proposed were decided by the director the same day. Other docs link here instead of repeating it. The phases match nmax's roadmap (vending-machine `README.md`, "Roadmap"): the Rust phase is its phase 4. nmax's Ruby wrapper (its phase 7) is deferred indefinitely (the user, 2026-12-08).

1. **Triage:** done (dad7283, 3af05ba).
2. **Rust phase.**
   - Starts when nmax's clause milestone lands. The milestone covers per-clause wrong worlds, perturbations, `scope` and async test bodies (vending-machine `docs/plans/2026-12-07-clauses-milestone.md`). Async bodies matter here: every Rust test below is `async`.
   - The Rust claim tests are rewritten then, plain fixes included, and move onto nmax in the same step (the director, as for crate-app).
   - The plain spec fixes for Ruby (C23, C38, C39) are done in the same phase, on the old manifest, since they need no nmax feature.
3. **No Ruby wrapper phase.** nmax's Ruby wrapper is deferred indefinitely (the user, 2026-12-08). C10, C11 and C25 stay assumptions, with no rewrite scheduled. Their rows below still say what would make each one tested.

Every claim below stays an assumption on master until its own rewrite lands and has a red run per clause.

nmax's pilot replays C06 on an outpunch branch that is never merged. That shows nmax catches the flaw; it doesn't fix outpunch's test.

| C# | phase | waits on | the rewrite (from the audit's "for OK" column unless noted) |
|---|---|---|---|
| C06 | Rust (first) | clause milestone | Assert the negotiated version: a client offering TLS 1.2 and 1.3 ends on TLS 1.2. The statement then needs a "speaks 1.2" clause too. Don't use the alert fix (see the replay notes below). |
| C01 | Rust | clause milestone | The audit's fix: check badssl's certificate once (dates, name), or assert the cause. Or a route found in the triage review, Linux only: back the claim with tests/tls.rs, where tls_system_roots.rs is a positive control showing the private-CA leaf has no other defect. On macOS and Windows the claim would stay an assumption under that route. |
| C14 | Rust | clause milestone (a plain fix, rewritten with the other Rust tests) | Park the receiver in a spawned task, then drop the sender; bound the wait with a paused `timeout`. nmax has no timeout, so a hanging world would hang `cargo test`. |
| C21 | Rust | clause milestone (as C14) | Poll `lock()` once to queue it, release the lock, drop the waiter without polling again, then assert a fresh `lock()` succeeds under a paused timeout. |
| C36 | Rust | clause milestone (as C14) | Fail, not pass, when `OUTPUNCH_HEROKU_WS_URL` is unset; then see a passing run. |
| C23 | Rust phase (Ruby spec, plain fix) | nothing in nmax | Add a case with an exception pending at entry, and record that the call returned before `rb_thread_check_ints`. C25 needs the same probe change but is one of nmax's row-1 targets, and was left for the Ruby wrapper, now deferred. |
| C38 | Rust phase (Ruby spec, plain fix) | nothing in nmax | Fail instead of skip when curl or tar is missing. |
| C39 | Rust phase (Ruby spec, plain fix) | nothing in nmax | Same as C38 for clang. Then narrow to the one header, add the "no diagnostics" assertion to the statement, and give each clause a red run. |
| C10 | none: stays an assumption | nmax's Ruby wrapper, deferred indefinitely | Echo client bytes through the hijacked IO and assert it is a socket (`write_nonblock`), or narrow the statement; add the claim header. |
| C11 | none: stays an assumption | nmax's Ruby wrapper, deferred indefinitely | Keep the socket open until Puma is done (close it from `rack.response_finished`); add the claim header. |
| C25 | none: stays an assumption | nmax's Ruby wrapper, deferred indefinitely | Record a `gvl2_returned` flag between the call and `rb_thread_check_ints`, and assert it in the raise case. |
| C07, C08 | Rust, alongside C06 and C01 | clause milestone | Production's TLS policy rests on them. First check which side sends the alert (see the replay notes below). Then name it and assert its type, with a red run per clause (the TLS 1.2 port is a reachable wrong world). Accepting a refusal from either side would need an nmax perturbation to make the client-side world go red. rustls's non-features list (above) is a source for the policy meanwhile. |
| C09 | Rust, alongside C06 and C01 | clause milestone | Back it with a test of the consumer's shape: a self-signed leaf for an IP address, cause asserted, run on Linux and macOS. Or treat connect-check.rb's CI run as the evidence and say so, with its limits: it shows the error category only, and on macOS it has no TLS positive control. |

**nmax's C06 replay (2026-12-07).** nmax replayed C06 in its own local clone of 67f291d; nothing was pushed to outpunch. Recorded in nmax's replay-pilot doc: vending-machine `docs/research/2026-12-07-replay-pilot.md`, section "outpunch C06 (F8)", commit 9fe4db8 (a private repo). The replay's commits are in `2026-12-07-replay-pilot-outpunch.patch` beside it. Versions: rustls 0.23.37, tokio-rustls 0.26.6, OpenSSL 4.1.1. The rows above already act on these results, so they are assumptions now: nmax's runs, not reproduced in outpunch.
- badssl's port 1012 speaks TLS 1.2 only. `openssl s_client -tls1_3` gets alert 40 (handshake_failure); without that flag the handshake ends on TLSv1.2.
- The audit's alert fix for C06 is false with rustls. To rustls's TLS-1.3-only client (the replay's copy of the client config), the server answers with a TLS 1.2 ServerHello instead of an alert, and rustls aborts the handshake itself: `peer is incompatible: ServerTlsVersionIsDisabledByOurConfig`.
- The negotiated-version fix holds and is green in the real tier.
- The replay had to copy the client's rustls config, because `connector()` in crates/outpunch-client/src/tls.rs is crate-private. Whether the copy matches production rests only on reading the code.

**The client's real rustls config goes to the claim tests (the director, 2026-12-07; done in the Rust phase).** A copy breaks claims rule 2: the setup wouldn't be how our code uses rustls, and the match would rest on reading code.
- How: split `connector()` into a function that builds the `rustls::ClientConfig` and the connector that wraps it. Export the config builder from the crate root as a `#[doc(hidden)] pub fn` named `rustls_client_config_for_claim_tests`. The crate root already exports `ClientConfig` (the client's own settings), so the long name keeps the two apart. Production keeps calling `connector()`, so both paths share one builder.
- Why `#[doc(hidden)]` and not a test-only cargo feature (writer's call, which the director allowed):
  - The claim tests are integration tests (`tests/claim_*.rs`), which see only the public API.
  - A feature gated with `required-features` makes plain `cargo test` skip those targets silently. The opt-in run (`--ignored`) would still fail loudly, but CI would stop compiling the tests, so they could rot unnoticed.
  - A feature turned on through a dev-dependency on the crate itself avoids the skip. It costs extra Cargo setup and a feature anyone can see and enable.
  - `#[doc(hidden)]` needs neither: one attribute, and CI keeps compiling the tests.
- Cost: the function can be called from outside the crate and returns a type from rustls. By convention, `#[doc(hidden)]` items are outside the semver promise. Its doc comment says it is for claim tests only.
- Only claim tests that need to see inside the TLS handshake use it: C06's negotiated version, and C07/C08 if they check which side sends the alert. They build their own connection on it, for example with tokio-rustls. The other TLS claims keep going through `run_connection`, the production path.

## Status (2026-12-13)

Added after the record above, which stays as written. [ADR 0002](../decisions/0002-claims-on-nmax-and-the-test-layout.md)
moved every claim that needs no network onto nmax 0.6.0, Ruby included (techycorp-nmax), so the
schedule in "What happens next" no longer holds for those claims.

**Moved to nmax**, each with a red run per wrong world (in the commit messages):
- Rust ([#12](https://github.com/techycorp/outpunch/pull/12)): tokio C12, C13 (C19 merged into
  it), C14, C15 (C18 and C22 merged into it), C16, C17, C20, C21, in
  `crates/outpunch/tests/claims/claim_tokio.rs`; axum C34 and tokio-tungstenite C35, in
  `crates/outpunch-axum/tests/claims/claim_axum.rs`.
- TypeScript ([#11](https://github.com/techycorp/outpunch/pull/11)): ws C29 and C30, in
  `bindings/node/tests/claims/`.
- Ruby ([#13](https://github.com/techycorp/outpunch/pull/13)): Puma C10 and C11, socket IO C31
  and C32, websocket-driver C33, in `adapters/ruby/rack/spec/claims/`; the GVL C API C23 to C26 and
  fork C27 and C28, in `bindings/ruby/spec/claims/`, with `run_connection_claim_spec.rb`, the
  loopback counterpart of PY12.
- Python ([#10](https://github.com/techycorp/outpunch/pull/10)): PY12 (`127.0.0.1:1` refused), in
  `bindings/python/tests/claims/test_claim_run_connection.py`. The binding's GIL, signal and
  `future_into_py` claims are new since the audit
  ([#14](https://github.com/techycorp/outpunch/pull/14),
  [#16](https://github.com/techycorp/outpunch/pull/16)).

**Flawed tests fixed:**
- C14: the receiver is parked in a task's await before the sender drops (#12).
- C21: both cases, the waiter dropped while the lock is held and the release/cancel race (#12).
- C23: a case with an exception pending at entry (#13).
- C25: the probe records that the call returned before `rb_thread_check_ints` raised (#13).
- C10: READ and SOCKET clauses, so a socket that only takes writes fails (#13).
- C11: the app keeps the socket open until `rack.response_finished`, so a Puma write would be seen
  (#13).

**Redesigned:**
- C29 runs on a Duplex the test controls, through ws's `handleUpgrade`; its TCP half is a source
  claim (Node's `net` docs) plus an assumption that the kernel stops taking writes from a peer that
  doesn't read (#11).
- C32 runs on a UNIX socket pair, where a refused write stays unwritable; its TCP use is an
  assumption it depends on (#13).

**What remains:** the network group, still in `vendor-claims.toml` under `vending-machine check`:
rustls against badssl.com (C01, C03 to C09; C03, C04 and C05 tested, the rest assumptions),
Heroku (C36 an assumption, C37 observed), ruby-builder (C38, C39, assumptions) and rb-sys-dock
(C40, observed). Their rewrites in "What happens next" are still to do, now as part of moving the
group onto nmax ([docs/future.md](../future.md#claim-cleanup)).

**Later the same day:** per [ADR 0003](../decisions/0003-in-process-libraries-get-ordinary-tests.md),
[#22](https://github.com/techycorp/outpunch/pull/22) turned the in-process claims into ordinary tests that run in CI, or deleted them where an
existing CI test covers the fact or nothing relies on it, and removed nmax from every package. The
ordinary tests, each seen red against a mutant (in the commit messages); those marked † were
deleted in the last pass (below):
- Rust: C12† and C13† as two `server_tests.rs` tests; C20's stored permit† and C21† in a
  `crates/outpunch/tests/integration/` file; C34† and C35† in an `outpunch-axum` integration file.
- TypeScript: C29† in a `bindings/node/tests/integration/` file; C30's pong as `server.test.ts`'s
  "server must answer a client's ping with a pong".
- Ruby: C23† and C25† in a `bindings/ruby/spec/integration/` spec with a C probe; C27 and C28 as
  `logging_spec.rb`'s fork spec, run for both `Kernel#fork` and `Process.fork`†; C33 as
  `connection_spec.rb`'s "a client ping" spec.
- Python: `test_cancelling_the_task_awaiting_run_connection_must_close_its_connection`, an off-loop
  test† and `test_run_must_let_other_python_threads_run_while_it_blocks`.

The library facts that were source claims are one-line comments citing the docs at the code that
relies on them. The network group stays as above, pending Q4 to Q6 in
[docs/open-questions.md](../open-questions.md).

**Last pass:** the user's rule (2026-12-13, relayed by nmax-director) keeps only what proves real
value to real product code, as an ordinary test that runs in CI, with no claims; it resolves Q4 to
Q6. The network group's TLS, ruby-builder and rb-sys-dock entries and their tests are deleted:
C01 is covered by `crates/outpunch-client/tests/integration/tls.rs`'s
`rustls_rejects_a_certificate_outside_the_trust_store` (an accept-all verifier in `src/tls.rs`
lets the connection complete and fails it); C06 is now `tls.rs`'s
`client_agrees_on_tls_1_2_with_a_server_that_speaks_nothing_newer`, against a local
TLS-1.2-only server (red with the client limited to TLS 1.3); C07 and C08 are a comment at
`src/tls.rs` citing rustls's docs; C09's evidence is `connect-check.rb` in CI's gem smoke tests;
C03, C04 and C05, rustls's and the platform verifier's own behaviour, are gone; C38 to C40's
evidence is CI's builds, named in `extconf.rb`. Heroku's C36 and C37 moved to
[spec/FINDINGS.md](../../spec/FINDINGS.md) as assumptions, under F8, and their test was deleted;
`vendor-claims.toml`, `vending-machine check` and the real tier are gone
([ADR 0004](../decisions/0004-no-claims-today.md)).

The same rule re-audited the 14 tests #22 kept (above), each verdict backed by a product mutant (in
the commit messages):
- Kept: the Python cancel test; `test_run_gil.py`; the Rack C33 example, trimmed to the pong; the
  Node pong test.
- Deleted, no product value: C12, C13 and C21. C21 is now an assumption in
  [spec/FINDINGS.md](../../spec/FINDINGS.md) (F2) and the TLA+ models.
- Deleted, replaced by a doc comment: C20 (`gvl.rs` cites tokio 1.51.0's `notify_one` docs).
- Deleted, covered: C34 by `pinging_client_stays_registered`; C35 by
  `heartbeat_continues_while_a_slow_request_is_in_flight`; the Python off-loop test by the cancel
  test; the Ruby C API spec and its probe (C25 by `interrupt_spec.rb`'s F2 spec and the server
  spec's `Timeout` test; C23's skip by `interrupt_spec.rb`; C23's "returns rather than raises" is
  now a `ruby/thread.h` citation in `gvl.rs`); the `Process.fork` example, a duplicate; the Node
  send-callback test, by the F7 test.
