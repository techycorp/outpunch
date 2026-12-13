//! Records log events in memory so tests can assert what was logged (docs/logging.md, Testing).
//! Test-only: compiled for this crate's tests and, with the `test-capture` feature, for the other
//! crates' tests.
//!
//! One global subscriber, installed by the first `start`, hands each event to the capture started
//! on the thread that logs it. `#[tokio::test]` runs on one thread, so tasks a test spawns log
//! into that test's capture. The subscriber is global, not a per-test `set_default`, because
//! tracing caches whether anyone listens at a call site the first time the site is hit: hit first
//! on a thread with no subscriber while only one per-test subscriber existed, a site was cached as
//! unheard and the capturing test lost its events.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, OnceLock};

use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};

#[derive(Debug, Clone)]
pub struct Event {
    pub level: tracing::Level,
    /// The module that logged it, e.g. `outpunch_client` or `outpunch::server`.
    pub target: String,
    pub fields: BTreeMap<String, String>,
}

impl Event {
    pub fn message(&self) -> &str {
        self.field("message").unwrap_or("")
    }

    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }
}

#[derive(Clone, Default)]
pub struct Captured(Arc<Mutex<Vec<Event>>>);

impl Captured {
    pub fn events(&self) -> Vec<Event> {
        self.0.lock().unwrap().clone()
    }

    /// The first event with this message; panics with everything captured if none.
    pub fn find(&self, message: &str) -> Event {
        self.find_from("", message)
    }

    /// The first event with this message from a target starting with `target`.
    pub fn find_from(&self, target: &str, message: &str) -> Event {
        let events = self.events();
        events
            .iter()
            .find(|e| e.message() == message && e.target.starts_with(target))
            .cloned()
            .unwrap_or_else(|| panic!("no {message:?} event from {target:?} in {events:#?}"))
    }
}

impl Captured {
    fn record(&self, event: &tracing::Event<'_>) {
        let recorded = crate::logging::Fields::of(event);
        let mut fields: BTreeMap<String, String> = recorded
            .fields
            .into_iter()
            .map(|(name, value)| (name, value.to_string()))
            .collect();
        fields.insert("message".to_string(), recorded.message);
        self.0.lock().unwrap().push(Event {
            level: *event.metadata().level(),
            target: event.metadata().target().to_string(),
            fields,
        });
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Captured>> = const { RefCell::new(None) };
}

/// Hands each event to the capture started on the logging thread, if any.
struct Router;

impl<S: tracing::Subscriber> Layer<S> for Router {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let _ = CURRENT.try_with(|current| {
            if let Some(captured) = current.borrow().as_ref() {
                captured.record(event);
            }
        });
    }
}

/// Stops recording on this thread when dropped, restoring the capture it replaced.
pub struct Guard {
    previous: Option<Captured>,
    _this_thread: PhantomData<*const ()>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        let _ = CURRENT.try_with(|current| *current.borrow_mut() = previous);
    }
}

/// Starts recording the events logged on this thread; recording stops when the guard is dropped.
/// Panics if something else already set the process's global subscriber.
pub fn start() -> (Captured, Guard) {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(Router))
            .expect("test_capture needs the global subscriber, and another one is set");
    });
    // A site another thread was registering, with no subscriber, while the global one was being
    // installed may still be cached as unheard; recompute every site's cache.
    tracing::callsite::rebuild_interest_cache();
    let captured = Captured::default();
    let previous = CURRENT.with(|current| current.replace(Some(captured.clone())));
    (
        captured,
        Guard {
            previous,
            _this_thread: PhantomData,
        },
    )
}

#[cfg(test)]
#[path = "test_capture_tests.rs"]
mod tests;
