//! tokio sync behaviour the Ruby binding's GVL release relies on (bindings/ruby/ext/outpunch/src:
//! gvl.rs's unblocking function, server.rs's next_outgoing), on the tokio this workspace locks.
//! The binding's own Cargo.lock may pin a newer tokio.

use std::future::Future;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use tokio::sync::{Mutex, Notify};
use tokio::time::timeout;

/// With paused time this elapses at once when nothing else can run, so a wait that would block
/// fails the test instead of hanging it.
const BOUND: Duration = Duration::from_millis(10);

// next_outgoing waits for the receiver lock inside a select! that an interrupt cancels (F2 in
// spec/FINDINGS.md; spec/RubyGvl.tla's LockCancel).
#[tokio::test(start_paused = true)]
async fn a_lock_waiter_dropped_while_the_lock_is_held_does_not_block_later_lockers() {
    let mutex = Mutex::new(());
    let held = mutex.lock().await;
    assert!(
        timeout(BOUND, mutex.lock()).await.is_err(),
        "lock() should wait while the lock is held"
    );

    drop(held);

    assert!(
        timeout(BOUND, mutex.lock()).await.is_ok(),
        "a waiter dropped while the lock was held blocked a later lock()"
    );
}

// The release/cancel race RubyGvl.tla's LockCancel allows: the release hands the lock to the
// waiter just before the select! drops it.
#[tokio::test(start_paused = true)]
async fn a_lock_waiter_dropped_after_the_release_handed_it_the_lock_does_not_block_later_lockers() {
    let mutex = Mutex::new(());
    let held = mutex.lock().await;
    let mut waiter = Box::pin(mutex.lock());
    let queued =
        std::future::poll_fn(|cx| Poll::Ready(waiter.as_mut().poll(cx).is_pending())).await;
    assert!(queued, "the waiter's first poll got the lock");

    drop(held);
    assert!(
        mutex.try_lock().is_err(),
        "the release did not hand the lock to the queued waiter"
    );
    drop(waiter);

    assert!(
        timeout(BOUND, mutex.lock()).await.is_ok(),
        "a waiter dropped after the release handed it the lock blocked a later lock()"
    );
}

// gvl.rs's unblocking function calls notify_one from the Ruby thread that interrupts, possibly
// before next_outgoing's select! is listening; the wakeup must wait for it (F2;
// spec/RubyGvl.tla's A4).
#[tokio::test(start_paused = true)]
async fn notify_one_from_another_thread_before_anyone_waits_wakes_the_next_waiter() {
    let notify = Arc::new(Notify::new());
    assert!(
        timeout(BOUND, notify.notified()).await.is_err(),
        "notified() should wait when nothing was notified"
    );

    let ubf = notify.clone();
    std::thread::spawn(move || ubf.notify_one())
        .join()
        .expect("the notifying thread");

    assert!(
        timeout(BOUND, notify.notified()).await.is_ok(),
        "the wakeup sent before anyone waited was lost"
    );
}
