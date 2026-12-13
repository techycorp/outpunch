//! Facts about tokio that the core, its TLA+ models (spec/Tunnel.tla, spec/AxumBridge.tla,
//! spec/RubyGvl.tla) and the bindings rely on, as nmax claims (docs/testing.md). Each claim's real
//! run observes real tokio on a fresh runtime built for that run. Its wrong worlds are canned
//! observations of a tokio for which the claim is false, since real tokio can't be set up to
//! misbehave. None tests our code.
//!
//! Fast tier: cargo test -p outpunch --test claims. Real tier: just real.
//! The tests still marked #[ignore] are old-format and await their port.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nmax::{asserting, stand_in};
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

/// A timeout that checks its deadline before polling the inner future.
#[stand_in(TIMEOUT)]
fn deadline_wins() -> Tokio<Result<&'static str, Elapsed>> {
    Tokio::Canned(Err(Elapsed))
}

/// Tunnel.tla's Timeout relies on this: a resolved response always beats the request timer.
// Claim:    when the inner future and the deadline become ready at the same instant, timeout returns the inner future's output
// Scope:    tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time, so both
//           timers fire at one instant; production uses real time, where the same poll order
//           applies (timeout.rs polls the inner future first)
// Relied on by: spec/Tunnel.tla (Timeout), server.rs's request timeout
// Fails if: timeout checked its deadline first; at the shared instant it would return Err(Elapsed)
//           (deadline_wins)
// Control:  none: a broken setup errors (the unreachable stand-in) rather than returning Ok("inner")
#[nmax::claim(TIMEOUT,
    statement = "when the inner future and the deadline become ready at the same instant, timeout returns the inner future's output",
    scope = "tokio 1.50.0 (this workspace's lock), a current_thread runtime with paused time, so both timers fire at one instant; production uses real time",
    version = ">=1.50, <2",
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
// Relied on by: spec/Tunnel.tla and spec/AxumBridge.tla (Timeout), server.rs's timeout around
//           outgoing_tx.send
// Fails if: the cancelled send still enqueued its message; the receive after the senders are
//           dropped would return it (delivers_after_cancel)
// Control:  in the body, outside the clause: the send was still waiting when its timer fired, and
//           the message sent before it is received first (the channel delivers)
#[nmax::claim(MPSC_SEND,
    statement = "an mpsc Sender::send cancelled while waiting for capacity does not deliver its message",
    scope = "tokio 1.50.0 (this workspace's lock), a full channel of capacity 1, the send cancelled by a timeout on a current_thread runtime with paused time",
    version = ">=1.50, <2",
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

/// Tunnel.tla relies on this: cleanup_connection dropping a pending entry fails the waiting request (502).
// Claim:    dropping a oneshot Sender makes its receiver resolve to an error
// Status:   not evidence: downgraded to an assumption in the 2026-12-07 claim triage (vendor-claims.toml)
// Fails if: the receiver kept waiting after the sender was dropped; the await would never return
#[tokio::test]
#[ignore = "old-format claim, awaiting its nmax port (just real)"]
async fn tokio_oneshot_receiver_must_fail_when_its_sender_is_dropped() {
    let (tx, rx) = oneshot::channel::<()>();
    drop(tx);
    assert!(rx.await.is_err());
}

/// RubyGvl.tla relies on this: the binding's unblocking function calls notify_one before the
/// waiting select! may be listening; the permit must survive until it is (finding F2).
// Claim:    notify_one with no task waiting stores a permit that the next notified() consumes at once
// Fails if: notify_one with no waiter were lost; the notified() below would wait until the timeout
// Control:  a second notified() with no permit left does wait (times out)
#[tokio::test(start_paused = true)]
#[ignore = "old-format claim, awaiting its nmax port (just real)"]
async fn tokio_notify_must_keep_a_permit_for_a_later_waiter() {
    let notify = tokio::sync::Notify::new();
    notify.notify_one();
    let first = tokio::time::timeout(Duration::from_millis(10), notify.notified()).await;
    assert!(
        first.is_ok(),
        "the stored permit should complete notified() at once"
    );
    let second = tokio::time::timeout(Duration::from_millis(10), notify.notified()).await;
    assert!(
        second.is_err(),
        "no permit is left, so notified() should wait"
    );
}

/// The F4 fix (the drain task closes its connection when it ends) relies on this when the
/// on_message callback panics.
// Claim:    a panic in a spawned task ends only that task, runs the destructors of its locals, and its JoinHandle reports the panic
// Fails if: the panic leaked the task's locals (flag stays false), was reported as a normal end or a cancellation, or took down the runtime (the later task would not run)
// Control:  a task spawned after the panic still runs to completion
#[tokio::test]
#[ignore = "old-format claim, awaiting its nmax port (just real)"]
async fn tokio_panicking_task_must_run_destructors_and_leave_the_runtime_running() {
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = SetOnDrop(dropped.clone());
    let task = tokio::spawn(async move {
        let _guard = guard;
        panic!("callback panicked");
    });
    assert!(task.await.unwrap_err().is_panic());
    assert!(dropped.load(Ordering::SeqCst));

    assert_eq!(tokio::spawn(async { 7 }).await.unwrap(), 7);
}

/// The F2 fix (the Ruby binding waits for the receiver lock inside its cancellable select!) relies
/// on this.
// Claim:    dropping a tokio Mutex lock() future that is still waiting neither acquires the lock nor blocks later lockers
// Status:   not evidence: downgraded to an assumption in the 2026-12-07 claim triage (vendor-claims.toml)
// Fails if: a cancelled waiter kept its place or took the lock when it was released; the later lock() would wait until the timeout
// Control:  the cancelled lock() was really waiting (it timed out while the lock was held)
#[tokio::test(start_paused = true)]
#[ignore = "old-format claim, awaiting its nmax port (just real)"]
async fn tokio_mutex_lock_cancelled_while_waiting_must_not_block_later_lockers() {
    let mutex = tokio::sync::Mutex::new(());
    let held = mutex.lock().await;

    let cancelled = tokio::time::timeout(Duration::from_millis(10), mutex.lock()).await;
    assert!(
        cancelled.is_err(),
        "lock() should still be waiting when the timer fires"
    );

    drop(held);
    let later = tokio::time::timeout(Duration::from_millis(10), mutex.lock()).await;
    assert!(later.is_ok(), "the cancelled waiter blocked a later lock()");
}
