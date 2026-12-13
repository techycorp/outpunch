//! Facts about tokio that the core, its TLA+ models (spec/Tunnel.tla, spec/AxumBridge.tla,
//! spec/RubyGvl.tla) and the bindings rely on, as nmax claims (docs/testing.md). Each claim's real
//! run observes real tokio on a fresh runtime built for that run. Its wrong worlds are canned
//! observations of a tokio for which the claim is false, since real tokio can't be set up to
//! misbehave. None tests our code.
//!
//! Fast tier: cargo test -p outpunch --test claims. Real tier: just real.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::Duration;

use nmax::{asserting, clause, stand_in};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

/// A tokio subject: real tokio running one experiment, a canned observation, or tokio
/// unreachable.
pub enum Tokio<O> {
    /// Runs the experiment on real tokio; each call builds its own runtime.
    Real(fn() -> O),
    /// What a tokio for which the claim is false would show.
    Canned(O),
    /// No runtime at all: every observation fails.
    Unreachable,
}

impl<O: Clone> Tokio<O> {
    /// The probe: runs the experiment, or answers the canned observation.
    fn observe(&self) -> O {
        match self {
            Tokio::Real(experiment) => experiment(),
            Tokio::Canned(seen) => seen.clone(),
            Tokio::Unreachable => panic!("tokio is unreachable: no runtime to run on"),
        }
    }
}

/// A fresh current_thread runtime with paused time, as `#[tokio::test(start_paused = true)]`
/// builds: timers fire in order, and the clock jumps to the next one when every task is idle.
fn paused_runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("a current_thread runtime")
}

struct SetOnDrop(Arc<AtomicBool>);
impl Drop for SetOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

// Assumptions the tokio claims below depend on ------------------------------------------------

nmax::assumption!(
    same_on_a_multi_thread_runtime,
    about = "cargo:tokio",
    statement = "tokio's timeout, mpsc send, oneshot, Mutex lock and task abort and panic handling behave on a multi_thread runtime, with the parties on different worker threads, as the claims observe on a current_thread runtime",
    context = "the claims' real runs use a current_thread runtime (C16 aside); production runs multi_thread ones (the client binary's #[tokio::main], the Ruby server binding's new_multi_thread runtime, axum servers, pyo3's runtime). Read, not run, 2026-12-13, tokio 1.50.0: the code the claims exercise is shared by both schedulers and synchronises through atomics (sync/oneshot.rs Sender::drop at 871 and complete at 1298; sync/batch_semaphore.rs Acquire::drop at 686; runtime/task/harness.rs cancel_task at 500 and poll_future at 521, each in catch_unwind; remote_abort at 118)"
);

nmax::assumption!(
    ruby_extension_tokio_1_51_behaves_as_1_50,
    about = "cargo:tokio",
    statement = "the tokio 1.51.0 the Ruby extension's own lock pins behaves as 1.50.0 does in the tokio claims of claim_tokio.rs",
    context = "bindings/ruby's Cargo.lock pins tokio 1.51.0 (the core and the binding are built with it); the claims run 1.50.0, this workspace's lock. Diffed the two releases' sources from the cargo registry, 2026-12-13: time/timeout.rs, sync/oneshot.rs, sync/mpsc/bounded.rs, sync/batch_semaphore.rs, sync/mutex.rs and runtime/task/{harness,abort,state,raw,core}.rs are identical; sync/notify.rs adds a check for notify_waiters calls in Notified's poll (the binding calls only notify_one); sync/mpsc/chan.rs turns three asserts into debug asserts (two is_idle checks, and buffer.is_empty() into a buffer-length check); the schedulers (runtime/scheduler/*) and the runtime builder differ and were not reviewed"
);

// C12 -----------------------------------------------------------------------------------------

/// `tokio::time::error::Elapsed`, which only tokio can construct.
#[derive(Clone, Debug, PartialEq)]
pub struct Elapsed;

fn timeout_at_the_deadline_instant() -> Result<&'static str, Elapsed> {
    paused_runtime().block_on(async {
        let inner = async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            "inner"
        };
        timeout(Duration::from_millis(10), inner)
            .await
            .map_err(|_| Elapsed)
    })
}

nmax::interface! {
    TIMEOUT: Tokio<Result<&'static str, Elapsed>>,
    about = "cargo:tokio",
    real = || Ok(Tokio::Real(timeout_at_the_deadline_instant)),
    unreachable = || Tokio::Unreachable,
}

nmax::assumption!(
    timeout_polls_its_inner_future_first_in_real_time,
    about = "cargo:tokio",
    statement = "with real time, as with paused time, tokio's timeout polls its inner future before its deadline, so an inner future ready at the deadline wins",
    context = "C12's real run uses paused time, where both timers fire at one instant; production's request timeout runs on real time. Read, not run, 2026-12-13, tokio 1.50.0 src/time/timeout.rs, Timeout::poll (lines 196-206): \"First, try polling the future\", then poll_delay; nothing there reads the clock's mode"
);

/// A timeout that checks its deadline before polling the inner future.
#[stand_in(TIMEOUT)]
fn deadline_wins() -> Tokio<Result<&'static str, Elapsed>> {
    Tokio::Canned(Err(Elapsed))
}

/// Tunnel.tla's Timeout relies on this: a resolved response always beats the request timer.
// Claim:    when the inner future and the deadline become ready at the same instant, timeout returns the inner future's output
// Scope:    tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time, so both
//           timers fire at one instant; production uses real time, an assumption
//           (timeout_polls_its_inner_future_first_in_real_time)
// Relied on by: spec/Tunnel.tla (Timeout), server.rs's request timeout
// Fails if: timeout checked its deadline first; at the shared instant it would return Err(Elapsed)
//           (deadline_wins)
// Control:  none: a broken setup errors (the unreachable stand-in) rather than returning Ok("inner")
#[nmax::claim(TIMEOUT,
    statement = "when the inner future and the deadline become ready at the same instant, timeout returns the inner future's output",
    scope = "tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time, so both timers fire at one instant; production uses real time",
    version = ">=1.50, <2",
    depends_on = [timeout_polls_its_inner_future_first_in_real_time, same_on_a_multi_thread_runtime, ruby_extension_tokio_1_51_behaves_as_1_50],
    control = none,
    fails_if = [deadline_wins])]
fn tokio_timeout_must_prefer_a_ready_inner_future_over_an_elapsed_deadline(
    tokio: &Tokio<Result<&'static str, Elapsed>>,
) {
    let result = tokio.observe();
    asserting(|| assert_eq!(result, Ok("inner")));
}

// C13 -----------------------------------------------------------------------------------------

/// What a receive returned within its bound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Recv {
    Got(&'static str),
    /// `None`: every sender is gone and nothing is buffered.
    Closed,
    /// Still waiting when the bound elapsed.
    Pending,
}

#[derive(Clone, Debug)]
pub struct CancelledSend {
    /// The send was still waiting for capacity when its timer fired.
    waited: bool,
    /// The first receive: the message sent before the cancelled one.
    first: Recv,
    /// The receive after every sender is dropped.
    after_close: Recv,
}

async fn bounded_recv(rx: &mut mpsc::Receiver<&'static str>) -> Recv {
    match timeout(Duration::from_millis(10), rx.recv()).await {
        Ok(Some(message)) => Recv::Got(message),
        Ok(None) => Recv::Closed,
        Err(_) => Recv::Pending,
    }
}

fn send_cancelled_while_waiting_for_capacity() -> CancelledSend {
    paused_runtime().block_on(async {
        let (tx, mut rx) = mpsc::channel::<&str>(1);
        tx.send("fill").await.expect("the first send has capacity");
        let cancelled = timeout(Duration::from_millis(10), tx.send("cancelled")).await;
        let first = bounded_recv(&mut rx).await;
        drop(tx);
        CancelledSend {
            waited: cancelled.is_err(),
            first,
            after_close: bounded_recv(&mut rx).await,
        }
    })
}

nmax::interface! {
    MPSC_SEND: Tokio<CancelledSend>,
    about = "cargo:tokio",
    real = || Ok(Tokio::Real(send_cancelled_while_waiting_for_capacity)),
    unreachable = || Tokio::Unreachable,
}

/// A send that enqueues its message even though its future was dropped while waiting.
#[stand_in(MPSC_SEND)]
fn delivers_after_cancel() -> Tokio<CancelledSend> {
    Tokio::Canned(CancelledSend {
        waited: true,
        first: Recv::Got("fill"),
        after_close: Recv::Got("cancelled"),
    })
}

/// Tunnel.tla and AxumBridge.tla rely on this: a timer firing during the send means nothing was
/// sent.
// Claim:    an mpsc Sender::send cancelled while waiting for capacity does not deliver its message
// Scope:    tokio 1.50.0 (this workspace's lock), a full channel of capacity 1, the send cancelled
//           by a timeout on a current_thread runtime with paused time
// Relied on by: spec/Tunnel.tla and spec/AxumBridge.tla (Timeout), spec/RubyGvl.tla (A4),
//           server.rs's timeout around outgoing_tx.send
// Fails if: the cancelled send still enqueued its message; the receive after the senders are
//           dropped would return it (delivers_after_cancel)
// Control:  in the body, outside the clause: the send was still waiting when its timer fired, and
//           the message sent before it is received first (the channel delivers)
#[nmax::claim(MPSC_SEND,
    statement = "an mpsc Sender::send cancelled while waiting for capacity does not deliver its message",
    scope = "tokio 1.50.0 (this workspace's lock), a full channel of capacity 1, the send cancelled by a timeout on a current_thread runtime with paused time",
    version = ">=1.50, <2",
    depends_on = [same_on_a_multi_thread_runtime, ruby_extension_tokio_1_51_behaves_as_1_50],
    control = none,
    fails_if = [delivers_after_cancel])]
fn tokio_mpsc_send_must_not_deliver_when_cancelled_while_waiting_for_capacity(
    tokio: &Tokio<CancelledSend>,
) {
    let seen = tokio.observe();
    assert!(
        seen.waited,
        "the send should still be waiting when the timer fires"
    );
    assert_eq!(seen.first, Recv::Got("fill"));
    asserting(|| {
        assert_eq!(
            seen.after_close,
            Recv::Closed,
            "the cancelled message was delivered"
        )
    });
}

// C15 (with C18, C22) ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Aborted {
    /// The task was seen running before the abort.
    started: bool,
    /// Its JoinHandle reported a cancellation.
    cancelled: bool,
    /// The value its future held was dropped.
    dropped: bool,
}

fn abort_a_running_task() -> Aborted {
    paused_runtime().block_on(async {
        let dropped = Arc::new(AtomicBool::new(false));
        let (started_tx, started_rx) = oneshot::channel();
        let task = tokio::spawn({
            let guard = SetOnDrop(dropped.clone());
            async move {
                let _guard = guard;
                let _ = started_tx.send(());
                std::future::pending::<()>().await;
            }
        });
        let started = matches!(
            timeout(Duration::from_millis(10), started_rx).await,
            Ok(Ok(()))
        );

        task.abort();
        let joined = timeout(Duration::from_millis(10), task).await;
        Aborted {
            started,
            cancelled: matches!(joined, Ok(Err(ref e)) if e.is_cancelled()),
            dropped: dropped.load(Ordering::SeqCst),
        }
    })
}

nmax::interface! {
    ABORT: Tokio<Aborted>,
    about = "cargo:tokio",
    real = || Ok(Tokio::Real(abort_a_running_task)),
    unreachable = || Tokio::Unreachable,
}

/// An abort that ends the task but leaks its future without dropping it.
#[stand_in(ABORT)]
fn leaks_the_future() -> Tokio<Aborted> {
    Tokio::Canned(Aborted {
        started: true,
        cancelled: true,
        dropped: false,
    })
}

/// PendingGuard (F1 fix) relies on this when a binding aborts a request task; AxumBridge.tla
/// (handle_ws aborts its read and write tasks) and RubyGvl.tla (handle_request aborts its task)
/// too.
// Claim:    aborting a task runs the destructors of the values its future holds
// Scope:    tokio 1.50.0 (this workspace's lock; the Ruby extension's own lock has 1.51.0, whose
//           task files are the same), a current_thread runtime with paused time
// Relied on by: PendingGuard (server.rs), spec/Tunnel.tla (Cancel, GuardDrop),
//           spec/AxumBridge.tla (the F6 abort), spec/RubyGvl.tla (handle_request's abort)
// Fails if: abort leaked the future without dropping it; the flag would stay false
//           (leaks_the_future)
// Control:  in the body, outside the clause: the task is first seen running, and its JoinHandle
//           reports the cancellation
#[nmax::claim(ABORT,
    statement = "aborting a task runs the destructors of the values its future holds",
    scope = "tokio 1.50.0 (this workspace's lock; the Ruby extension's lock has 1.51.0), a current_thread runtime with paused time",
    version = ">=1.50, <2",
    depends_on = [same_on_a_multi_thread_runtime, ruby_extension_tokio_1_51_behaves_as_1_50],
    control = none,
    fails_if = [leaks_the_future])]
fn tokio_abort_must_run_destructors_of_the_tasks_locals(tokio: &Tokio<Aborted>) {
    let seen = tokio.observe();
    assert!(seen.started, "the task was never seen running");
    assert!(seen.cancelled, "the join did not report a cancellation");
    asserting(|| assert!(seen.dropped, "the aborted task's locals were not dropped"));
}

// C16 -----------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ShutDown {
    /// The task was seen running before the shutdown.
    started: bool,
    /// The value its future held was already dropped before the shutdown.
    dropped_before: bool,
    /// It was dropped once the runtime was.
    dropped_after: bool,
}

fn shut_down_under_an_unfinished_task() -> ShutDown {
    let dropped = Arc::new(AtomicBool::new(false));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .expect("a multi_thread runtime");
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let guard = SetOnDrop(dropped.clone());
    runtime.spawn(async move {
        let _guard = guard;
        let _ = started_tx.send(());
        std::future::pending::<()>().await;
    });
    // A hang guard only: the worker picks the task up at once.
    let started = started_rx.recv_timeout(Duration::from_secs(10)).is_ok();
    let dropped_before = dropped.load(Ordering::SeqCst);

    drop(runtime);
    ShutDown {
        started,
        dropped_before,
        dropped_after: dropped.load(Ordering::SeqCst),
    }
}

nmax::interface! {
    SHUTDOWN: Tokio<ShutDown>,
    about = "cargo:tokio",
    real = || Ok(Tokio::Real(shut_down_under_an_unfinished_task)),
    unreachable = || Tokio::Unreachable,
}

/// A shutdown that stops the workers but leaks unfinished tasks without dropping them.
#[stand_in(SHUTDOWN)]
fn leaks_unfinished_tasks() -> Tokio<ShutDown> {
    Tokio::Canned(ShutDown {
        started: true,
        dropped_before: false,
        dropped_after: false,
    })
}

/// The F3 fix (run()'s cleanup guard) relies on this when a runtime shuts down under a running
/// connection.
// Claim:    shutting down a runtime drops the futures of its unfinished tasks, running their destructors
// Scope:    tokio 1.50.0 (this workspace's lock), a multi_thread runtime with one worker, shut down
//           by dropping it (the only shutdown the modeled server sees)
// Relied on by: CleanupGuard (server.rs), spec/Tunnel.tla (RunDropped)
// Fails if: shutdown leaked unfinished tasks without dropping them; the flag would stay false
//           (leaks_unfinished_tasks)
// Control:  in the body, outside the clause: the task is first seen running, and its locals are
//           not yet dropped, so it is unfinished at shutdown
#[nmax::claim(SHUTDOWN,
    statement = "shutting down a runtime drops the futures of its unfinished tasks, running their destructors",
    scope = "tokio 1.50.0 (this workspace's lock), a multi_thread runtime with one worker, shut down by dropping it",
    version = ">=1.50, <2",
    depends_on = [ruby_extension_tokio_1_51_behaves_as_1_50],
    control = none,
    fails_if = [leaks_unfinished_tasks])]
fn tokio_runtime_shutdown_must_run_destructors_of_unfinished_tasks(tokio: &Tokio<ShutDown>) {
    let seen = tokio.observe();
    assert!(seen.started, "the task was never seen running");
    assert!(
        !seen.dropped_before,
        "the task's locals were dropped before the shutdown"
    );
    asserting(|| assert!(seen.dropped_after, "shutdown leaked the unfinished task"));
}

// C14 -----------------------------------------------------------------------------------------

/// What a oneshot receiver resolved to within its bound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resolved {
    Value,
    /// `Err(RecvError)`: the sender is gone.
    Closed,
    /// Still waiting when the bound elapsed.
    Pending,
}

fn resolved(
    r: Result<Result<(), oneshot::error::RecvError>, tokio::time::error::Elapsed>,
) -> Resolved {
    match r {
        Ok(Ok(())) => Resolved::Value,
        Ok(Err(_)) => Resolved::Closed,
        Err(_) => Resolved::Pending,
    }
}

#[derive(Clone, Debug)]
pub struct DroppedSender {
    /// A send then a receive, in the same setup: the channel delivers.
    control: Resolved,
    /// The receiver's first poll, in the waiting task, found nothing: it is parked.
    parked: bool,
    /// What the parked receiver resolved to after its sender was dropped.
    after_drop: Resolved,
}

fn drop_the_sender_under_a_parked_receiver() -> DroppedSender {
    paused_runtime().block_on(async {
        let (tx, rx) = oneshot::channel::<()>();
        tx.send(()).expect("the receiver is alive");
        let control = resolved(timeout(Duration::from_millis(10), rx).await);

        let (tx, mut rx) = oneshot::channel::<()>();
        let (parked_tx, parked_rx) = oneshot::channel();
        let waiter = tokio::spawn(async move {
            let first_poll =
                std::future::poll_fn(|cx| Poll::Ready(Pin::new(&mut rx).poll(cx))).await;
            let _ = parked_tx.send(first_poll.is_pending());
            match first_poll {
                Poll::Pending => rx.await,
                Poll::Ready(early) => early,
            }
        });
        let parked = matches!(
            timeout(Duration::from_millis(10), parked_rx).await,
            Ok(Ok(true))
        );

        drop(tx);
        let after_drop = match timeout(Duration::from_millis(10), waiter).await {
            Ok(joined) => resolved(Ok(joined.expect("the waiting task did not panic"))),
            Err(elapsed) => resolved(Err(elapsed)),
        };
        DroppedSender {
            control,
            parked,
            after_drop,
        }
    })
}

nmax::interface! {
    ONESHOT: Tokio<DroppedSender>,
    about = "cargo:tokio",
    real = || Ok(Tokio::Real(drop_the_sender_under_a_parked_receiver)),
    unreachable = || Tokio::Unreachable,
}

/// A oneshot that fails a receiver polled after the drop, but never wakes one already parked.
#[stand_in(ONESHOT)]
fn parked_receiver_never_woken() -> Tokio<DroppedSender> {
    Tokio::Canned(DroppedSender {
        control: Resolved::Value,
        parked: true,
        after_drop: Resolved::Pending,
    })
}

/// Tunnel.tla relies on this: cleanup_connection dropping a pending entry fails the waiting
/// request (502), whose dispatch is already parked in `resp_rx.await`.
// Claim:    dropping a oneshot Sender makes its receiver, already parked in a task's await, resolve to an error
// Scope:    tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time; the
//           sender is dropped from the runtime's main task, where server.rs drops it from another
//           task (cleanup_connection), possibly on another worker thread
// Relied on by: spec/Tunnel.tla (Remove, GuardDrop: DropSender), server.rs's dispatch
//           (resp_rx.await) and cleanup_connection
// Fails if: the drop doesn't wake a parked receiver; it would still be pending when the 10 ms
//           paused bound elapses (parked_receiver_never_woken)
// Control:  in the body, outside the clause: a send then a receive in the same setup gives the
//           value, and the receiver's first poll was pending (it was parked before the drop)
#[nmax::claim(ONESHOT,
    statement = "dropping a oneshot Sender makes its receiver, already parked in a task's await, resolve to an error",
    scope = "tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time; the sender is dropped from the runtime's main task, where server.rs drops it from another task",
    version = ">=1.50, <2",
    depends_on = [same_on_a_multi_thread_runtime, ruby_extension_tokio_1_51_behaves_as_1_50],
    control = none,
    fails_if = [parked_receiver_never_woken])]
fn tokio_oneshot_receiver_must_fail_when_its_sender_is_dropped(tokio: &Tokio<DroppedSender>) {
    let seen = tokio.observe();
    assert_eq!(
        seen.control,
        Resolved::Value,
        "a sent value was not received"
    );
    assert!(seen.parked, "the receiver was not parked before the drop");
    asserting(|| {
        assert_eq!(
            seen.after_drop,
            Resolved::Closed,
            "the parked receiver did not resolve to an error"
        )
    });
}

// C20 -----------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Notified {
    /// The first notified() after notify_one completed within its bound.
    first: bool,
    /// A second notified() completed within its bound too.
    second: bool,
}

fn notify_with_no_waiter() -> Notified {
    paused_runtime().block_on(async {
        let notify = tokio::sync::Notify::new();
        notify.notify_one();
        let first = timeout(Duration::from_millis(10), notify.notified())
            .await
            .is_ok();
        let second = timeout(Duration::from_millis(10), notify.notified())
            .await
            .is_ok();
        Notified { first, second }
    })
}

nmax::interface! {
    NOTIFY: Tokio<Notified>,
    about = "cargo:tokio",
    real = || Ok(Tokio::Real(notify_with_no_waiter)),
    unreachable = || Tokio::Unreachable,
}

nmax::assumption!(
    notify_one_from_a_thread_outside_the_runtime,
    about = "cargo:tokio",
    statement = "notify_one called from a thread outside the runtime, with no task waiting, stores the permit as it does when called on the runtime's thread",
    context = "C20's real run calls notify_one on the runtime's own thread; the Ruby binding's ubf (gvl.rs, unblock) calls it from the Ruby thread that interrupts, outside the runtime. Read, not run, 2026-12-13, tokio 1.50.0 src/sync/notify.rs: Notify is Sync and notify_one (line 660) updates its state with atomic compare-exchange, taking the waiters lock only when a task waits"
);

/// A notify_one with no task waiting that is lost.
#[stand_in(NOTIFY)]
fn drops_the_unawaited_wakeup() -> Tokio<Notified> {
    Tokio::Canned(Notified {
        first: false,
        second: false,
    })
}

/// A permit that notified() doesn't consume: every later notified() completes too.
#[stand_in(NOTIFY)]
fn keeps_the_permit() -> Tokio<Notified> {
    Tokio::Canned(Notified {
        first: true,
        second: true,
    })
}

/// RubyGvl.tla relies on this: the binding's unblocking function calls notify_one before the
/// waiting select! may be listening; the permit must survive until it is (finding F2), and wake
/// that one wait only.
// Claim:    notify_one with no task waiting stores a permit that the next notified() takes at once, and taking it consumes it: the notified() after that waits
// Scope:    tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time, one
//           thread; the binding's ubf calls notify_one from a Ruby thread
// Relied on by: spec/RubyGvl.tla (A4: the Notify permit), the Ruby binding's gvl.rs (ubf)
// Fails if: STORES: notify_one with no waiter were lost; the first notified() would still wait at
//           the 10 ms paused bound (drops_the_unawaited_wakeup). ONCE: the permit weren't consumed;
//           the second notified() would complete too (keeps_the_permit)
// Control:  none: STORES is ONCE's allowed case in the same run, and a broken setup errors (the
//           unreachable stand-in)
#[nmax::claim(NOTIFY,
    clauses = [STORES = "notify_one with no task waiting stores a permit that the next notified() takes at once",
               ONCE = "and taking it consumes it: the notified() after that waits"],
    scope = "tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time, one thread; the binding's ubf calls notify_one from a Ruby thread",
    version = ">=1.50, <2",
    depends_on = [notify_one_from_a_thread_outside_the_runtime, ruby_extension_tokio_1_51_behaves_as_1_50],
    control = none,
    fails_if = [STORES: [drops_the_unawaited_wakeup], ONCE: [keeps_the_permit]])]
fn tokio_notify_must_keep_a_permit_for_a_later_waiter(tokio: &Tokio<Notified>) {
    let seen = tokio.observe();
    clause(STORES, || {
        assert!(
            seen.first,
            "the stored permit should complete notified() at once"
        )
    });
    clause(ONCE, || {
        assert!(!seen.second, "no permit is left, so notified() should wait")
    });
}

// C17 -----------------------------------------------------------------------------------------

/// What a JoinHandle reported.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Joined {
    Returned,
    Panicked,
    Cancelled,
    /// Not finished when the bound elapsed.
    Pending,
}

#[derive(Clone, Debug)]
pub struct Panicked {
    /// What the panicking task's JoinHandle reported.
    join: Joined,
    /// The panicking task's locals were dropped.
    dropped: bool,
    /// A task spawned after the panic, if it completed within its bound.
    later: Option<i32>,
}

fn panic_in_a_task() -> Panicked {
    paused_runtime().block_on(async {
        let dropped = Arc::new(AtomicBool::new(false));
        let guard = SetOnDrop(dropped.clone());
        let task = tokio::spawn(async move {
            let _guard = guard;
            panic!("callback panicked");
        });
        let join = match timeout(Duration::from_millis(10), task).await {
            Ok(Ok(())) => Joined::Returned,
            Ok(Err(e)) if e.is_panic() => Joined::Panicked,
            Ok(Err(_)) => Joined::Cancelled,
            Err(_) => Joined::Pending,
        };
        let dropped = dropped.load(Ordering::SeqCst);
        let later = timeout(Duration::from_millis(10), tokio::spawn(async { 7 }))
            .await
            .ok()
            .and_then(Result::ok);
        Panicked {
            join,
            dropped,
            later,
        }
    })
}

nmax::interface! {
    PANIC: Tokio<Panicked>,
    about = "cargo:tokio",
    real = || Ok(Tokio::Real(panic_in_a_task)),
    unreachable = || Tokio::Unreachable,
}

/// A task panic that takes the runtime down: nothing spawned afterwards runs.
#[stand_in(PANIC)]
fn runtime_goes_down() -> Tokio<Panicked> {
    Tokio::Canned(Panicked {
        join: Joined::Panicked,
        dropped: true,
        later: None,
    })
}

/// A panicking task whose locals are leaked, not dropped, as it unwinds.
#[stand_in(PANIC)]
fn leaks_the_locals() -> Tokio<Panicked> {
    Tokio::Canned(Panicked {
        join: Joined::Panicked,
        dropped: false,
        later: Some(7),
    })
}

/// A JoinHandle that reports the panic as a normal end.
#[stand_in(PANIC)]
fn reports_a_return() -> Tokio<Panicked> {
    Tokio::Canned(Panicked {
        join: Joined::Returned,
        dropped: true,
        later: Some(7),
    })
}

/// A JoinHandle that reports the panic as a cancellation.
#[stand_in(PANIC)]
fn reports_a_cancellation() -> Tokio<Panicked> {
    Tokio::Canned(Panicked {
        join: Joined::Cancelled,
        dropped: true,
        later: Some(7),
    })
}

/// The F4 fix (the drain task closes its connection when it ends) relies on this when the
/// on_message callback panics.
// Claim:    a panic in a spawned task ends only that task: a task spawned after it still runs, it runs the destructors of the task's locals, and its JoinHandle reports the panic
// Scope:    tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time and
//           the default unhandled-panic behaviour; the core's callers run multi_thread runtimes
// Relied on by: CloseOnDrop (server.rs), spec/Tunnel.tla (DrainDeath, DrainClose)
// Fails if: ONLY_TASK: the panic took the runtime down; the later task would not complete
//           (runtime_goes_down). DROPS: the locals leaked; the flag would stay false
//           (leaks_the_locals). REPORTS: the join reported a normal end or a cancellation
//           (reports_a_return, reports_a_cancellation)
// Control:  none: a broken setup errors (the unreachable stand-in)
#[nmax::claim(PANIC,
    clauses = [ONLY_TASK = "a panic in a spawned task ends only that task: a task spawned after it still runs",
               DROPS = "it runs the destructors of the task's locals",
               REPORTS = "and its JoinHandle reports the panic"],
    scope = "tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time and the default unhandled-panic behaviour; the core's callers run multi_thread runtimes",
    version = ">=1.50, <2",
    depends_on = [same_on_a_multi_thread_runtime, ruby_extension_tokio_1_51_behaves_as_1_50],
    control = none,
    fails_if = [ONLY_TASK: [runtime_goes_down], DROPS: [leaks_the_locals],
                REPORTS: [reports_a_return, reports_a_cancellation]])]
fn tokio_panicking_task_must_run_destructors_and_leave_the_runtime_running(
    tokio: &Tokio<Panicked>,
) {
    let seen = tokio.observe();
    clause(REPORTS, || assert_eq!(seen.join, Joined::Panicked));
    clause(DROPS, || assert!(seen.dropped));
    clause(ONLY_TASK, || assert_eq!(seen.later, Some(7)));
}

// C21 -----------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct CancelledLock {
    /// Held lock: the cancelled lock() was still waiting when its timer fired.
    held_waited: bool,
    /// Held lock: after the holder released it, a fresh lock() got it within its bound.
    held_later: bool,
    /// Released lock: the waiter's first poll found the lock held, so it queued.
    race_queued: bool,
    /// Released lock: after the release, before the waiter was dropped, try_lock() failed: the
    /// lock had been handed to the queued waiter.
    race_assigned: bool,
    /// Released lock: after the unpolled waiter was dropped, a fresh lock() got it within its
    /// bound.
    race_later: bool,
}

fn cancel_waiting_lockers() -> CancelledLock {
    paused_runtime().block_on(async {
        let mutex = tokio::sync::Mutex::new(());
        let held = mutex.lock().await;
        let held_waited = timeout(Duration::from_millis(10), mutex.lock())
            .await
            .is_err();
        drop(held);
        let held_later = timeout(Duration::from_millis(10), mutex.lock())
            .await
            .is_ok();

        let mutex = tokio::sync::Mutex::new(());
        let held = mutex.lock().await;
        let mut waiter = Box::pin(mutex.lock());
        let race_queued =
            std::future::poll_fn(|cx| Poll::Ready(waiter.as_mut().poll(cx).is_pending())).await;
        drop(held);
        let race_assigned = mutex.try_lock().is_err();
        drop(waiter);
        let race_later = timeout(Duration::from_millis(10), mutex.lock())
            .await
            .is_ok();

        CancelledLock {
            held_waited,
            held_later,
            race_queued,
            race_assigned,
            race_later,
        }
    })
}

nmax::interface! {
    MUTEX: Tokio<CancelledLock>,
    about = "cargo:tokio",
    real = || Ok(Tokio::Real(cancel_waiting_lockers)),
    unreachable = || Tokio::Unreachable,
}

/// A queued waiter that keeps its place when dropped: the release hands the lock to it.
#[stand_in(MUTEX)]
fn dropped_waiter_keeps_its_place() -> Tokio<CancelledLock> {
    Tokio::Canned(CancelledLock {
        held_waited: true,
        held_later: false,
        race_queued: true,
        race_assigned: true,
        race_later: true,
    })
}

/// A waiter dropped after the release handed it the lock keeps it: its assigned permit is never
/// returned.
#[stand_in(MUTEX)]
fn assigned_lock_lost() -> Tokio<CancelledLock> {
    Tokio::Canned(CancelledLock {
        held_waited: true,
        held_later: true,
        race_queued: true,
        race_assigned: true,
        race_later: false,
    })
}

/// The F2 fix (the Ruby binding waits for the receiver lock inside its cancellable select!) relies
/// on this, including the release/cancel race RubyGvl.tla's LockCancel allows: the release hands
/// the lock to the waiter just before the select! drops it.
// Claim:    dropping a tokio Mutex lock() future that is still waiting doesn't block later lockers, whether the lock is still held at the drop or the release has already handed it to the waiter
// Scope:    tokio 1.50.0 (this workspace's lock; the Ruby extension's own lock has 1.51.0), a
//           current_thread runtime with paused time, one task; the waiter is dropped by a timeout
//           (held case) or directly (released case), where the binding's select! drops it
// Relied on by: the Ruby binding's next_outgoing (bindings/ruby/ext/outpunch/src/server.rs),
//           spec/RubyGvl.tla (LockCancel)
// Fails if: a dropped waiter kept its queue place, so the release went to it
//           (dropped_waiter_keeps_its_place: the held case's fresh lock() waits out its bound); or
//           a waiter handed the lock kept it when dropped (assigned_lock_lost: the released case's
//           fresh lock() waits out its bound). Considered, not modelled: a release that skips a
//           dropped waiter for the next one; with one waiter it looks the same as the claim, so no
//           stand-in can tell it apart
// Control:  in the body, outside the clause: the held case's waiter was still waiting when its
//           timer fired; the released case's waiter queued, and try_lock() failed after the
//           release, so the lock had been handed to it before the drop
#[nmax::claim(MUTEX,
    clauses = [NOT_BLOCKING = "dropping a tokio Mutex lock() future that is still waiting doesn't block later lockers, whether the lock is still held at the drop or the release has already handed it to the waiter"],
    scope = "tokio 1.50.0 (this workspace's lock; the Ruby extension's lock has 1.51.0), a current_thread runtime with paused time, one task; the waiter is dropped by a timeout or directly, where the binding's select! drops it",
    version = ">=1.50, <2",
    depends_on = [same_on_a_multi_thread_runtime, ruby_extension_tokio_1_51_behaves_as_1_50],
    control = none,
    fails_if = [NOT_BLOCKING: [dropped_waiter_keeps_its_place, assigned_lock_lost]])]
fn tokio_mutex_lock_cancelled_while_waiting_must_not_block_later_lockers(
    tokio: &Tokio<CancelledLock>,
) {
    let seen = tokio.observe();
    assert!(
        seen.held_waited,
        "lock() should still be waiting when the timer fires"
    );
    assert!(seen.race_queued, "the waiter's first poll got the lock");
    assert!(
        seen.race_assigned,
        "the release did not hand the lock to the queued waiter"
    );
    clause(NOT_BLOCKING, || {
        assert!(
            seen.held_later,
            "a waiter dropped while the lock was held blocked a later lock()"
        );
        assert!(
            seen.race_later,
            "a waiter dropped after the release handed it the lock blocked a later lock()"
        );
    });
}
