//! Routes outpunch's log events to Ruby (docs/logging.md, Mechanism). Until `Outpunch.logger` is
//! set, events print to stderr. With a logger, they go onto a bounded queue that a Ruby thread
//! drains into the logger (Ruby can't be called from the runtime's threads).
//!
//! Fork: a forked child has only the thread that forked, so any lock another thread held at
//! that moment stays held. The queue never touches the tokio runtime, and the child replaces it
//! with a fresh one ([`reset_after_fork`], from the `Process._fork` hook). The core's level and
//! sink are atomics and its stderr writes take no lock. Not covered: `Process.daemon`, which
//! does not call `Process._fork` (the daemon keeps the old queue and has no drain thread).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use magnus::{Error, RArray, Ruby};
use outpunch_core::logging::{Level, LevelFilter, Record, Value, init_host, set_host_level};

use crate::gvl::call_without_gvl;

/// Records waiting beyond this are dropped and counted.
const CAPACITY: usize = 1024;

/// Ruby `Logger` severities.
const DEBUG: i64 = 0;
const INFO: i64 = 1;
const WARN: i64 = 2;
const ERROR: i64 = 3;

struct Queue {
    state: Mutex<State>,
    ready: Condvar,
}

#[derive(Default)]
struct State {
    records: VecDeque<Record>,
    dropped: u64,
    /// Set by the unblocking function: the waiting thread returns so Ruby can interrupt it.
    cancelled: bool,
}

impl Queue {
    fn new() -> Self {
        Self {
            state: Mutex::new(State::default()),
            ready: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, record: Record) {
        let mut state = self.lock();
        if state.records.len() >= CAPACITY {
            state.dropped += 1;
            return;
        }
        state.records.push_back(record);
        drop(state);
        self.ready.notify_one();
    }

    /// Waits until a record is queued (true), `deadline` passes (false) or the wait is cancelled
    /// (`None`). Takes nothing.
    fn wait(&self, deadline: Instant) -> Option<bool> {
        let mut state = self.lock();
        loop {
            if state.cancelled {
                state.cancelled = false;
                return None;
            }
            if !state.records.is_empty() || state.dropped > 0 {
                return Some(true);
            }
            let now = Instant::now();
            if now >= deadline {
                return Some(false);
            }
            state = self
                .ready
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn take(&self) -> Vec<Record> {
        take(&mut self.lock())
    }

    fn cancel(&self) {
        self.lock().cancelled = true;
        self.ready.notify_all();
    }
}

/// Everything queued, preceded by a `log records dropped` record when any were.
fn take(state: &mut State) -> Vec<Record> {
    let mut batch = Vec::with_capacity(state.records.len() + 1);
    if state.dropped > 0 {
        batch.push(Record::new(
            Level::WARN,
            "outpunch_ruby",
            "log records dropped",
            vec![("count".into(), Value::UInt(state.dropped))],
        ));
        state.dropped = 0;
    }
    batch.extend(state.records.drain(..));
    batch
}

/// Leaked on purpose: a replaced queue may still be referenced by a thread that loaded it just
/// before the swap.
static QUEUE: AtomicPtr<Queue> = AtomicPtr::new(std::ptr::null_mut());
static TO_QUEUE: AtomicBool = AtomicBool::new(false);

fn queue() -> &'static Queue {
    let current = QUEUE.load(Ordering::Acquire);
    if !current.is_null() {
        // SAFETY: queues are leaked, never freed.
        return unsafe { &*current };
    }
    let fresh = Box::into_raw(Box::new(Queue::new()));
    match QUEUE.compare_exchange(
        std::ptr::null_mut(),
        fresh,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => unsafe { &*fresh },
        Err(existing) => {
            // SAFETY: `fresh` was never shared.
            drop(unsafe { Box::from_raw(fresh) });
            unsafe { &*existing }
        }
    }
}

fn sink(record: Record) {
    if TO_QUEUE.load(Ordering::Acquire) {
        queue().push(record);
    } else {
        outpunch_core::logging::stderr_sink(record);
    }
}

/// Installed once at load: stderr at info. Switching to the queue later only flips a flag, so
/// the global subscriber is never reinstalled.
pub fn install() {
    init_host(LevelFilter::INFO, sink);
}

fn level_filter(severity: i64) -> LevelFilter {
    match severity {
        i64::MIN..=DEBUG => LevelFilter::DEBUG,
        INFO => LevelFilter::INFO,
        WARN => LevelFilter::WARN,
        ERROR => LevelFilter::ERROR,
        _ => LevelFilter::OFF,
    }
}

fn severity(level: Level) -> i64 {
    match level {
        Level::ERROR => ERROR,
        Level::WARN => WARN,
        Level::INFO => INFO,
        _ => DEBUG,
    }
}

/// `Outpunch._log_to_queue(bool)`: true sends events to the queue, false to stderr.
fn log_to_queue(to_queue: bool) {
    TO_QUEUE.store(to_queue, Ordering::Release);
}

/// `Outpunch._log_level = severity`: the lowest Ruby `Logger` severity outpunch emits
/// (`Logger::FATAL` and above turn it off).
fn set_log_level(severity: i64) {
    set_host_level(level_filter(severity));
}

/// `Outpunch._wait_for_log_records(timeout_s)`: waits up to `timeout_s` without the GVL for a
/// record to be queued; true if one is. Ruby can interrupt the wait.
fn wait_for_log_records(ruby: &Ruby, timeout_s: f64) -> Result<bool, Error> {
    let queue = queue();
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_s.max(0.0));
    let unblock = || queue.cancel();
    loop {
        if let Some(Some(ready)) = call_without_gvl(|| queue.wait(deadline), &unblock) {
            return Ok(ready);
        }
        ruby.thread_check_ints()?;
        if Instant::now() >= deadline {
            return Ok(false);
        }
    }
}

/// `Outpunch._take_log_records`: everything queued, as `[[severity, "target: text"], ...]`.
fn take_log_records(ruby: &Ruby) -> Result<RArray, Error> {
    let batch = queue().take();
    let out = ruby.ary_new_capa(batch.len());
    for record in batch {
        out.push((
            severity(record.level),
            format!("{}: {}", record.target, record.text()),
        ))?;
    }
    Ok(out)
}

/// `Outpunch._queue_log(severity, target, text)`: a Ruby-side event, queued behind the native
/// ones so the logger sees them in order.
fn queue_log(severity: i64, target: String, text: String) {
    let level = match severity {
        i64::MIN..=DEBUG => Level::DEBUG,
        INFO => Level::INFO,
        WARN => Level::WARN,
        _ => Level::ERROR,
    };
    queue().push(Record::new(level, &target, &text, vec![]));
}

/// `Outpunch._reset_log_queue`: called in a forked child before anything else logs.
fn reset_after_fork() {
    QUEUE.store(Box::into_raw(Box::new(Queue::new())), Ordering::Release);
}

pub fn init(ruby: &Ruby, module: &magnus::RModule) -> Result<(), Error> {
    let _ = ruby;
    module.define_module_function("_log_to_queue", magnus::function!(log_to_queue, 1))?;
    module.define_module_function("_log_level=", magnus::function!(set_log_level, 1))?;
    module.define_module_function(
        "_wait_for_log_records",
        magnus::function!(wait_for_log_records, 1),
    )?;
    module.define_module_function("_take_log_records", magnus::function!(take_log_records, 0))?;
    module.define_module_function("_queue_log", magnus::function!(queue_log, 3))?;
    module.define_module_function("_reset_log_queue", magnus::function!(reset_after_fork, 0))?;
    Ok(())
}

#[cfg(test)]
#[path = "logging_tests.rs"]
mod tests;
