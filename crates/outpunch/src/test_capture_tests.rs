use super::*;

fn probe() {
    tracing::info!("probe");
}

// tracing caches whether anyone listens at a log call site the first time the site is hit, on
// whichever thread hits it. A site first hit on a thread that captures nothing must still reach
// the capture on this one.
#[test]
fn an_event_first_logged_on_another_thread_is_captured_on_this_one() {
    let (logs, _guard) = start();
    std::thread::spawn(probe).join().unwrap();
    probe();
    let probes = logs
        .events()
        .iter()
        .filter(|e| e.message() == "probe")
        .count();
    assert_eq!(probes, 1, "{:#?}", logs.events());
}
