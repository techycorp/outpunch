use super::*;

#[test]
fn to_rust_converts_durations() {
    let config = ClientConfig::new(
        "ws://localhost:3000/ws".to_string(),
        "secret".to_string(),
        "svc".to_string(),
        "http://localhost:8080".to_string(),
        2.5,
        10.0,
        12.0,
        40.0,
    );
    let rust = config.to_rust();
    assert_eq!(rust.reconnect_delay, Duration::from_millis(2500));
    assert_eq!(rust.ping_interval, Duration::from_secs(12));
    assert_eq!(rust.idle_timeout, Duration::from_secs(40));
    assert_eq!(rust.request_timeout, Duration::from_secs(10));
}

#[test]
fn to_rust_copies_all_fields() {
    let config = ClientConfig::new(
        "wss://example.com/ws".to_string(),
        "my-secret".to_string(),
        "my-app".to_string(),
        "http://localhost:9000".to_string(),
        5.0,
        25.0,
        30.0,
        75.0,
    );
    let rust = config.to_rust();
    assert_eq!(rust.server_url, "wss://example.com/ws");
    assert_eq!(rust.secret, "my-secret");
    assert_eq!(rust.service, "my-app");
    assert_eq!(rust.forward_to, "http://localhost:9000");
}

#[test]
fn repr_includes_key_fields() {
    let config = ClientConfig::new(
        "ws://x".to_string(),
        "s".to_string(),
        "svc".to_string(),
        "http://localhost:8080".to_string(),
        5.0,
        25.0,
        30.0,
        75.0,
    );
    let r = config.__repr__();
    assert!(r.contains("ws://x"));
    assert!(r.contains("svc"));
    assert!(r.contains("http://localhost:8080"));
}

/// A bound on waits that end at once when the code is right.
const BOUND: Duration = Duration::from_secs(10);

/// Sets its flag when dropped: shows a task's future was dropped.
struct DropFlag(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[tokio::test]
async fn until_signalled_returns_the_check_failure_once_the_task_is_dropped() {
    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = DropFlag(dropped.clone());
    let task = tokio::spawn(async move {
        let _flag = flag;
        std::future::pending::<()>().await;
    });
    let mut checks = 0;
    let waiting = until_signalled(task, Duration::from_millis(1), || {
        checks += 1;
        if checks == 3 {
            Err("signalled")
        } else {
            Ok(())
        }
    });
    let result = tokio::time::timeout(BOUND, waiting).await;
    assert_eq!(result, Ok(Err("signalled")));
    assert_eq!(checks, 3);
    assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn until_signalled_returns_ok_when_the_task_ends() {
    let (finish, finished) = tokio::sync::oneshot::channel::<()>();
    let mut finish = Some(finish);
    let task = tokio::spawn(async move {
        let _ = finished.await;
    });
    let mut checks = 0;
    let waiting = until_signalled(task, Duration::from_millis(1), || {
        checks += 1;
        if checks == 2 {
            let _ = finish.take().map(|f| f.send(()));
        }
        Ok::<(), &str>(())
    });
    let result = tokio::time::timeout(BOUND, waiting).await;
    assert_eq!(result, Ok(Ok(())));
    assert!(checks >= 2);
}

#[tokio::test]
async fn until_signalled_makes_its_first_check_one_interval_in() {
    let (finish, finished) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let _ = finished.await;
    });
    let checks = std::sync::atomic::AtomicUsize::new(0);
    let mut waiting = std::pin::pin!(until_signalled(task, Duration::from_secs(3600), || {
        checks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok::<(), &str>(())
    }));
    // A timer due at once fires before this 10 ms one, and Timeout polls its future first, so an
    // immediate first check would be counted; the right one is an hour away.
    let early = tokio::time::timeout(Duration::from_millis(10), waiting.as_mut()).await;
    assert!(early.is_err(), "returned before its task ended");
    finish.send(()).expect("the task is waiting");
    assert_eq!(tokio::time::timeout(BOUND, waiting).await, Ok(Ok(())));
    assert_eq!(checks.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn signal_check_interval_must_check_on_the_main_thread_only() {
    assert_eq!(signal_check_interval(true), Some(SIGNAL_CHECK_INTERVAL));
    assert_eq!(signal_check_interval(false), None);
}
