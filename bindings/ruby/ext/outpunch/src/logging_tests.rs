use std::time::{Duration, Instant};

use super::*;

fn record(message: &str) -> Record {
    Record::new(Level::INFO, "outpunch::server", message, vec![])
}

#[test]
fn a_full_queue_drops_and_reports_how_many() {
    let queue = Queue::new();
    for i in 0..CAPACITY + 3 {
        queue.push(record(&format!("r{i}")));
    }
    assert_eq!(queue.wait(Instant::now()), Some(true));
    let batch = queue.take();
    assert_eq!(batch.len(), CAPACITY + 1);
    assert_eq!(batch[0].level, Level::WARN);
    assert_eq!(batch[0].text(), "log records dropped count=3");
    assert_eq!(batch[1].message, "r0");

    queue.push(record("after"));
    assert_eq!(queue.take().len(), 1, "the dropped count is reported once");
}

#[test]
fn an_empty_wait_returns_nothing_at_the_deadline() {
    let queue = Queue::new();
    let started = Instant::now();
    assert_eq!(queue.wait(started + Duration::from_millis(30)), Some(false));
    assert!(started.elapsed() >= Duration::from_millis(30));
}

#[test]
fn a_waiting_thread_wakes_for_a_record() {
    let queue = std::sync::Arc::new(Queue::new());
    let waiter = {
        let queue = queue.clone();
        std::thread::spawn(move || queue.wait(Instant::now() + Duration::from_secs(10)))
    };
    queue.push(record("hello"));
    assert_eq!(waiter.join().unwrap(), Some(true));
    assert_eq!(queue.take()[0].message, "hello");
}

#[test]
fn cancel_returns_none_once() {
    let queue = Queue::new();
    queue.cancel();
    assert_eq!(queue.wait(Instant::now() + Duration::from_secs(10)), None);
    assert_eq!(queue.wait(Instant::now()), Some(false));
}

#[test]
fn ruby_severities_map_to_levels() {
    assert_eq!(level_filter(0), LevelFilter::DEBUG);
    assert_eq!(level_filter(1), LevelFilter::INFO);
    assert_eq!(level_filter(2), LevelFilter::WARN);
    assert_eq!(level_filter(3), LevelFilter::ERROR);
    assert_eq!(level_filter(4), LevelFilter::OFF);
    assert_eq!(level_filter(5), LevelFilter::OFF);
    assert_eq!(severity(Level::TRACE), 0);
    assert_eq!(severity(Level::ERROR), 3);
}
