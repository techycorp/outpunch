use std::collections::HashMap;

use axum::Router;
use axum::routing::get;
use outpunch::protocol::TunnelRequest;
use tokio::net::TcpListener;

use super::*;

use outpunch::test_capture as capture;

// --- forward_url ---

#[test]
fn forward_url_simple_path() {
    let req = make_request("api/test", HashMap::new());
    assert_eq!(
        forward_url("http://localhost:8080", &req),
        "http://localhost:8080/api/test"
    );
}

#[test]
fn forward_url_strips_trailing_slash() {
    let req = make_request("api/test", HashMap::new());
    assert_eq!(
        forward_url("http://localhost:8080/", &req),
        "http://localhost:8080/api/test"
    );
}

#[test]
fn forward_url_with_query_params() {
    let query = HashMap::from([("foo".to_string(), "bar".to_string())]);
    let req = make_request("search", query);
    let url = forward_url("http://localhost:8080", &req);
    assert!(url.starts_with("http://localhost:8080/search?"));
    assert!(url.contains("foo=bar"));
}

#[test]
fn forward_url_with_multiple_query_params() {
    let query = HashMap::from([
        ("a".to_string(), "1".to_string()),
        ("b".to_string(), "2".to_string()),
    ]);
    let req = make_request("path", query);
    let url = forward_url("http://localhost:8080", &req);
    assert!(url.contains("a=1"));
    assert!(url.contains("b=2"));
    assert!(url.contains("&"));
}

#[test]
fn forward_url_empty_path() {
    let req = make_request("", HashMap::new());
    assert_eq!(
        forward_url("http://localhost:8080", &req),
        "http://localhost:8080/"
    );
}

fn raw_request(raw_path: &str, raw_query: Option<&str>) -> TunnelRequest {
    TunnelRequest {
        raw_path: Some(raw_path.to_string()),
        raw_query: raw_query.map(str::to_string),
        // The decoded fallback differs, so a test can tell which one was used.
        ..make_request(
            "decoded/fallback",
            HashMap::from([("decoded".to_string(), "1".to_string())]),
        )
    }
}

#[test]
fn forward_url_appends_the_raw_path_and_query_unchanged() {
    let req = raw_request("files/a%2Fb", Some("q=a%26b&x=1&x=2&flag"));
    assert_eq!(
        forward_url("http://localhost:8080/base/", &req),
        "http://localhost:8080/base/files/a%2Fb?q=a%26b&x=1&x=2&flag"
    );
}

#[test]
fn forward_url_without_a_raw_query_has_no_question_mark() {
    for raw_query in [None, Some("")] {
        let req = raw_request("files/x", raw_query);
        assert_eq!(
            forward_url("http://localhost:8080", &req),
            "http://localhost:8080/files/x",
            "{raw_query:?}"
        );
    }
}

#[test]
fn forward_url_with_an_empty_raw_path_is_the_forward_to_root() {
    let req = raw_request("", Some("a=1"));
    assert_eq!(
        forward_url("http://localhost:8080/base", &req),
        "http://localhost:8080/base/?a=1"
    );
}

// --- climbs_above_prefix ---

#[test]
fn paths_that_climb_above_the_prefix_are_detected() {
    for path in [
        "..",
        "../x",
        "..%2Fx",
        "..%2fx",
        "%2e%2e/x",
        "%2E%2E/x",
        ".%2e/x",
        "a/../../x",
        "a/%2e%2e%2F%2e%2e%2Fx",
        "..%5cx",
        "..\\x",
        "a//../../x",
        "./../x",
        "..;jsessionid=1/x",
        ".\t./x",
        "%2e%09%2e/x",
    ] {
        assert!(climbs_above_prefix(path), "{path:?} not detected");
    }
}

#[test]
fn paths_that_stay_inside_the_prefix_are_allowed() {
    for path in [
        "",
        "api/test",
        "files/a%2Fb",
        "a/../b",
        "a/..",
        "./a",
        "a/./b",
        "..a/b",
        "a../b",
        "...",
        "a/b/../../c",
        "%2e%2ea/b",
    ] {
        assert!(!climbs_above_prefix(path), "{path:?} refused");
    }
}

// --- forward_request ---

/// A local service that answers 200 to every request and records each request target (the
/// second word of the request line) exactly as it arrived.
async fn start_target_recording_server() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>)
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let targets = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded = targets.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let recorded = recorded.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = stream.read(&mut buf).await.unwrap();
                    assert!(n > 0, "the client closed before its request head ended");
                    head.extend_from_slice(&buf[..n]);
                }
                let line = String::from_utf8_lossy(&head)
                    .lines()
                    .next()
                    .unwrap()
                    .to_string();
                let target = line.split(' ').nth(1).unwrap().to_string();
                recorded.lock().unwrap().push(target);
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
            });
        }
    });
    (format!("http://127.0.0.1:{}", addr.port()), targets)
}

#[tokio::test]
async fn forward_request_sends_the_raw_path_and_query_byte_for_byte() {
    let (base_url, targets) = start_target_recording_server().await;
    let config = ClientConfig {
        forward_to: format!("{base_url}/base"),
        ..ClientConfig::default()
    };
    let req = raw_request(
        "files/a%2Fb/%7Euser/x+y%20z",
        Some("q=a%26b&x=1&x=2&flag&e=%3D%23%25&a%5B%5D=1&a%5B%5D=2&p=a+b"),
    );

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 200);
    assert_eq!(
        *targets.lock().unwrap(),
        [
            "/base/files/a%2Fb/%7Euser/x+y%20z?q=a%26b&x=1&x=2&flag&e=%3D%23%25&a%5B%5D=1&a%5B%5D=2&p=a+b"
        ]
    );
}

#[tokio::test]
async fn forward_request_refuses_paths_that_climb_above_the_prefix() {
    let (base_url, targets) = start_target_recording_server().await;
    let config = ClientConfig {
        forward_to: format!("{base_url}/base"),
        ..ClientConfig::default()
    };

    for raw_path in ["../x", "..%2Fx", "%2e%2e/x", "a/../../x", "..%5cx"] {
        let resp = forward_request(&http_client(), &config, &raw_request(raw_path, None)).await;

        assert_eq!(resp.status, 400, "{raw_path}");
        let body = resp.body.unwrap();
        assert!(body.contains("path"), "{body}");
        assert!(!body.contains("127.0.0.1"), "{body}");
    }
    assert_eq!(*targets.lock().unwrap(), Vec::<String>::new());
}

#[tokio::test]
async fn a_refused_path_is_logged_without_the_path() {
    let config = ClientConfig {
        forward_to: "http://127.0.0.1:1/base".to_string(),
        ..ClientConfig::default()
    };
    let req = raw_request("..%2Fsecret-name", None);
    let (logs, _guard) = capture::start();

    forward_request(&http_client(), &config, &req).await;

    let event = logs.find("path climbs above the forward_to path; not forwarded");
    assert_eq!(event.level, tracing::Level::WARN);
    assert_eq!(event.field("status"), Some("400"));
    assert_eq!(event.field("req"), Some(short_id(&req.request_id)));
    assert!(
        logs.events()
            .iter()
            .all(|e| e.fields.values().all(|v| !v.contains("secret-name"))),
        "{:#?}",
        logs.events()
    );
}

#[tokio::test]
async fn forward_request_refuses_a_decoded_path_that_climbs_from_an_old_server() {
    let (base_url, targets) = start_target_recording_server().await;
    let config = ClientConfig {
        forward_to: format!("{base_url}/base"),
        ..ClientConfig::default()
    };
    let req = make_request("a/../../x", HashMap::new());

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 400);
    assert_eq!(*targets.lock().unwrap(), Vec::<String>::new());
}

/// Paths whose `..` the segment check reads as a name, but that the URL parser resolves after
/// cutting at `?` or `#` or trimming trailing spaces.
#[tokio::test]
async fn forward_request_refuses_paths_the_url_parser_resolves_above_the_prefix() {
    let (base_url, targets) = start_target_recording_server().await;
    let config = ClientConfig {
        forward_to: format!("{base_url}/base"),
        ..ClientConfig::default()
    };
    let decoded = ["..#", "..?anything", ".. "].map(|path| make_request(path, HashMap::new()));
    let raw = ["..#x", "..?x", ".. "].map(|path| raw_request(path, None));

    for req in decoded.iter().chain(raw.iter()) {
        let resp = forward_request(&http_client(), &config, req).await;

        assert_eq!(resp.status, 400, "{:?} {:?}", req.path, req.raw_path);
    }
    assert_eq!(*targets.lock().unwrap(), Vec::<String>::new());
}

#[tokio::test]
async fn forward_request_resolves_dot_segments_that_stay_inside_the_prefix() {
    let (base_url, targets) = start_target_recording_server().await;
    let config = ClientConfig {
        forward_to: format!("{base_url}/base"),
        ..ClientConfig::default()
    };

    let resp = forward_request(&http_client(), &config, &raw_request("a/../b", None)).await;

    assert_eq!(resp.status, 200);
    assert_eq!(*targets.lock().unwrap(), ["/base/b"]);
}

#[tokio::test]
async fn forward_request_uses_the_decoded_path_and_query_from_an_old_server() {
    let (base_url, targets) = start_target_recording_server().await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = make_request(
        "api/test",
        HashMap::from([("foo".to_string(), "bar".to_string())]),
    );

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 200);
    assert_eq!(*targets.lock().unwrap(), ["/api/test?foo=bar"]);
}

/// The Rails adapter percent-encodes the decoded path so the service gets the path its hooks saw.
#[tokio::test]
async fn forward_request_keeps_the_percent_encoding_of_a_decoded_path() {
    let (base_url, targets) = start_target_recording_server().await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = make_request("api/generate-report%3Fx", HashMap::new());

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 200);
    assert_eq!(*targets.lock().unwrap(), ["/api/generate-report%3Fx"]);
}

async fn start_local_server(handler: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, handler).await.unwrap();
    });
    format!("http://127.0.0.1:{}", addr.port())
}

#[tokio::test]
async fn forward_request_get_returns_response() {
    let app = Router::new().route("/api/test", get(|| async { "hello from local" }));
    let base_url = start_local_server(app).await;

    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = make_request("api/test", HashMap::new());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 200);
    assert_eq!(resp.body_encoding.as_deref(), Some("base64"));

    // Decode base64 body
    let decoded = BASE64.decode(resp.body.as_ref().unwrap()).unwrap();
    assert_eq!(String::from_utf8(decoded).unwrap(), "hello from local");
}

#[tokio::test]
async fn forward_request_sends_decoded_base64_body_bytes() {
    let app = Router::new().route(
        "/upload",
        axum::routing::post(|body: axum::body::Bytes| async move { body }),
    );
    let base_url = start_local_server(app).await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = TunnelRequest {
        method: "POST".to_string(),
        body: Some(BASE64.encode([0xff, 0xfe, 0x00])),
        body_encoding: Some("base64".to_string()),
        ..make_request("upload", HashMap::new())
    };

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 200);
    let echoed = BASE64.decode(resp.body.as_ref().unwrap()).unwrap();
    assert_eq!(echoed, [0xff, 0xfe, 0x00]);
}

#[tokio::test]
async fn forward_request_preserves_request_id() {
    let app = Router::new().route("/test", get(|| async { "ok" }));
    let base_url = start_local_server(app).await;

    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = make_request("test", HashMap::new());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.request_id, req.request_id);
    assert_eq!(resp.msg_type, "response");
}

#[tokio::test]
async fn forward_request_returns_502_when_service_unreachable() {
    let client = http_client();
    let config = ClientConfig {
        forward_to: "http://127.0.0.1:1".to_string(), // nothing listening
        ..ClientConfig::default()
    };
    let req = make_request("test", HashMap::from([("token".into(), "q-secret".into())]));
    let (logs, _guard) = capture::start();

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 502);
    assert!(resp.body.as_ref().unwrap().contains("error"));
    let event = logs.find("local service failed");
    assert_eq!(event.level, tracing::Level::WARN);
    assert_eq!(event.field("status"), Some("502"));
    assert_eq!(event.field("req"), Some(short_id(&req.request_id)));
    // The error names no URL, so the query string stays out of the logs.
    assert!(
        logs.events()
            .iter()
            .all(|e| e.fields.values().all(|v| !v.contains("q-secret"))),
        "{:#?}",
        logs.events()
    );
}

#[tokio::test]
async fn forward_request_502_body_names_no_internal_address() {
    let client = http_client();
    let config = ClientConfig {
        forward_to: "http://127.0.0.1:1".to_string(), // nothing listening
        ..ClientConfig::default()
    };
    let req = make_request(
        "internal/admin",
        HashMap::from([("token".into(), "q-secret".into())]),
    );

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 502);
    let body = resp.body.unwrap();
    assert!(body.contains("local service error"), "{body}");
    for internal in ["127.0.0.1:1", "internal/admin", "q-secret"] {
        assert!(!body.contains(internal), "{internal} in {body}");
    }
}

/// A local service that reads one request head, writes `response` as raw bytes, then closes the
/// connection or, with `hold`, keeps it open.
async fn start_raw_http_server(response: &'static [u8], hold: bool) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = stream.read(&mut buf).await.unwrap();
                    assert!(n > 0, "the client closed before its request head ended");
                    head.extend_from_slice(&buf[..n]);
                }
                stream.write_all(response).await.unwrap();
                if hold {
                    std::future::pending::<()>().await;
                }
            });
        }
    });
    format!("http://127.0.0.1:{}", addr.port())
}

/// Headers promising a 100-byte body, and only 5 bytes of it.
const TRUNCATED_RESPONSE: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort";

#[tokio::test]
async fn forward_request_returns_502_when_the_body_is_cut_off() {
    let base_url = start_raw_http_server(TRUNCATED_RESPONSE, false).await;
    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = make_request("test", HashMap::new());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 502);
    let body = resp.body.unwrap();
    assert!(body.contains("local service error"), "{body}");
}

#[tokio::test]
async fn forward_request_returns_504_when_the_body_stalls() {
    let base_url = start_raw_http_server(TRUNCATED_RESPONSE, true).await;
    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        request_timeout: Duration::from_millis(200),
        ..ClientConfig::default()
    };
    let req = make_request("test", HashMap::new());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 504);
}

#[tokio::test]
async fn forward_request_returns_504_on_timeout() {
    let app = Router::new().route(
        "/slow",
        get(|| async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            "too slow"
        }),
    );
    let base_url = start_local_server(app).await;

    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        request_timeout: Duration::from_millis(50),
        ..ClientConfig::default()
    };
    let req = make_request("slow", HashMap::new());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 504);
    assert!(resp.body.as_ref().unwrap().contains("timeout"));
}

#[tokio::test]
async fn forward_request_post_with_body() {
    use axum::body::Bytes;

    let app = Router::new().route(
        "/echo",
        axum::routing::post(|body: Bytes| async move { body }),
    );
    let base_url = start_local_server(app).await;

    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };

    let mut req = make_request("echo", HashMap::new());
    req.method = "POST".to_string();
    req.body = Some("request body content".to_string());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 200);
    let decoded = BASE64.decode(resp.body.as_ref().unwrap()).unwrap();
    assert_eq!(String::from_utf8(decoded).unwrap(), "request body content");
}

#[tokio::test]
async fn forward_request_forwards_headers() {
    use axum::http::HeaderMap;

    let app = Router::new().route(
        "/headers",
        get(|headers: HeaderMap| async move {
            headers
                .get("x-custom")
                .map(|v| v.to_str().unwrap().to_string())
                .unwrap_or_else(|| "missing".to_string())
        }),
    );
    let base_url = start_local_server(app).await;

    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };

    let mut req = make_request("headers", HashMap::new());
    req.headers
        .insert("x-custom".to_string(), "my-value".to_string());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 200);
    let decoded = BASE64.decode(resp.body.as_ref().unwrap()).unwrap();
    assert_eq!(String::from_utf8(decoded).unwrap(), "my-value");
}

// --- headers verbatim ---

/// A local service that answers `response` to every request and records each request head
/// (request line and header lines, as bytes) exactly as it arrived.
async fn start_head_recording_server(
    response: &'static [u8],
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let heads = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded = heads.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let recorded = recorded.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = stream.read(&mut buf).await.unwrap();
                    assert!(n > 0, "the client closed before its request head ended");
                    head.extend_from_slice(&buf[..n]);
                }
                let end = head.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
                head.truncate(end);
                recorded.lock().unwrap().push(head);
                stream.write_all(response).await.unwrap();
            });
        }
    });
    (format!("http://127.0.0.1:{}", addr.port()), heads)
}

const OK_EMPTY: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// The header lines of `head` whose (lowercase) name is in `names`, in the order they arrived.
fn header_lines(head: &[u8], names: &[&str]) -> Vec<Vec<u8>> {
    head.split(|&b| b == b'\n')
        .skip(1)
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line).to_vec())
        .filter(|line| {
            let name = line.split(|&b| b == b':').next().unwrap_or_default();
            names
                .iter()
                .any(|n| n.as_bytes() == name.to_ascii_lowercase())
        })
        .collect()
}

fn pair(name: &str, value: &[u8]) -> outpunch::protocol::HeaderPair {
    outpunch::protocol::HeaderPair::new(name, value)
}

#[tokio::test]
async fn forward_request_sends_header_pairs_with_repeats_and_raw_bytes() {
    let (base_url, heads) = start_head_recording_server(OK_EMPTY).await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let mut req = make_request("h", HashMap::new());
    req.header_pairs = Some(vec![
        pair("Cookie", b"a=1"),
        pair("X-Multi", b"one"),
        pair("cookie", b"b=2"),
        pair("X-Multi", b"two"),
        pair("X-Bytes", &[b'J', b'o', b's', 0xe9]),
    ]);
    req.headers = HashMap::from([("x-map".to_string(), "from the map".to_string())]);

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 200);
    let head = heads.lock().unwrap()[0].clone();
    let expected: Vec<Vec<u8>> = vec![
        b"cookie: a=1".to_vec(),
        b"cookie: b=2".to_vec(),
        b"x-multi: one".to_vec(),
        b"x-multi: two".to_vec(),
        [b"x-bytes: Jos".as_slice(), &[0xe9]].concat(),
    ];
    assert_eq!(
        header_lines(&head, &["cookie", "x-multi", "x-bytes", "x-map"]),
        expected
    );
}

#[tokio::test]
async fn an_empty_pair_list_sends_no_header_from_the_map() {
    let (base_url, heads) = start_head_recording_server(OK_EMPTY).await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let mut req = make_request("h", HashMap::new());
    req.header_pairs = Some(vec![]);
    req.headers = HashMap::from([
        ("te".to_string(), "trailers".to_string()),
        ("x-map".to_string(), "from the map".to_string()),
    ]);

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 200);
    let head = heads.lock().unwrap()[0].clone();
    assert_eq!(header_lines(&head, &["te", "x-map"]), Vec::<Vec<u8>>::new());
}

#[tokio::test]
async fn a_response_whose_headers_are_all_hop_by_hop_has_an_empty_pair_list() {
    let (base_url, _) = start_head_recording_server(
        b"HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n",
    )
    .await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };

    let resp = forward_request(&http_client(), &config, &make_request("h", HashMap::new())).await;

    assert_eq!(
        (resp.status, resp.header_pairs.as_deref()),
        (200, Some([].as_slice()))
    );
}

#[tokio::test]
async fn forward_request_keeps_a_content_length_of_zero_on_an_empty_post() {
    let (base_url, heads) = start_head_recording_server(OK_EMPTY).await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let mut req = make_request("h", HashMap::new());
    req.method = "POST".to_string();
    req.header_pairs = Some(vec![pair("Content-Length", b"0")]);

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 200);
    let head = heads.lock().unwrap()[0].clone();
    assert_eq!(
        header_lines(&head, &["content-length", "transfer-encoding"]),
        [b"content-length: 0".to_vec()]
    );
}

#[tokio::test]
async fn a_content_length_that_does_not_match_the_body_is_set_from_the_body() {
    let (base_url, heads) = start_head_recording_server(OK_EMPTY).await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let mut req = make_request("h", HashMap::new());
    req.method = "POST".to_string();
    req.body = Some("abc".to_string());
    req.header_pairs = Some(vec![pair("Content-Length", b"99")]);

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(resp.status, 200);
    let head = heads.lock().unwrap()[0].clone();
    assert_eq!(
        header_lines(&head, &["content-length"]),
        [b"content-length: 3".to_vec()]
    );
}

#[tokio::test]
async fn forward_request_refuses_an_invalid_method_without_forwarding() {
    let (base_url, heads) = start_head_recording_server(OK_EMPTY).await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let mut req = make_request("h", HashMap::new());
    req.method = "PO ST".to_string();

    let resp = forward_request(&http_client(), &config, &req).await;

    assert_eq!(
        (resp.status, resp.body.as_deref()),
        (400, Some(r#"{"error":"invalid method"}"#))
    );
    assert!(heads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn forward_request_returns_every_response_header_in_order() {
    let (base_url, _) = start_head_recording_server(
        b"HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nX-Bytes: Jos\xe9\r\nSet-Cookie: b=2\r\n\
          Connection: close\r\nContent-Length: 2\r\n\r\nok",
    )
    .await;
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };

    let resp = forward_request(&http_client(), &config, &make_request("h", HashMap::new())).await;

    assert_eq!(
        resp.header_pairs,
        Some(vec![
            pair("set-cookie", b"a=1"),
            pair("set-cookie", b"b=2"),
            pair("x-bytes", &[b'J', b'o', b's', 0xe9]),
            pair("content-length", b"2"),
        ])
    );
    // The map is still filled, one value per name, for servers that predate the pairs.
    assert_eq!(
        resp.headers.get("set-cookie").map(String::as_str),
        Some("b=2")
    );
}

/// The local service is reached directly even when the environment names a proxy. The proxy
/// variables are set only in a child process running [`proxy_env_child`], so no other test sees
/// them; the proxy they name refuses connections, so only a direct request gets the 200.
#[test]
fn the_local_service_is_reached_directly_when_the_environment_names_a_proxy() {
    let refused = "http://127.0.0.1:1";
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::proxy_env_child", "--ignored"])
        .args(["--test-threads=1", "--nocapture"])
        .env("OUTPUNCH_PROXY_ENV_CHILD", "1")
        .envs(["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"].map(|k| (k, refused)))
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1 passed"), "{stdout}");
    assert!(stdout.contains("proxy_env_child: 200 direct"), "{stdout}");
}

/// Run only by the test above, in its own process with the proxy variables set.
#[tokio::test]
#[ignore = "run in a child process by the_local_service_is_reached_directly_when_the_environment_names_a_proxy"]
async fn proxy_env_child() {
    if std::env::var_os("OUTPUNCH_PROXY_ENV_CHILD").is_none() {
        return;
    }
    let app = Router::new().route("/h", get(|| async { "direct" }));
    let config = ClientConfig {
        forward_to: start_local_server(app).await,
        ..ClientConfig::default()
    };

    let resp = forward_request(&http_client(), &config, &make_request("h", HashMap::new())).await;

    let body = BASE64
        .decode(resp.body.unwrap_or_default())
        .unwrap_or_default();
    println!(
        "proxy_env_child: {} {}",
        resp.status,
        String::from_utf8_lossy(&body)
    );
}

#[tokio::test]
async fn forward_request_returns_redirects_instead_of_following_them() {
    use axum::response::IntoResponse;

    let app = Router::new()
        .route(
            "/old",
            get(|| async {
                (
                    axum::http::StatusCode::FOUND,
                    [("location", "/new"), ("set-cookie", "sid=1")],
                )
                    .into_response()
            }),
        )
        .route("/new", get(|| async { "landed" }));
    let base_url = start_local_server(app).await;

    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = make_request("old", HashMap::new());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 302);
    assert_eq!(resp.headers.get("location").unwrap(), "/new");
    assert_eq!(resp.headers.get("set-cookie").unwrap(), "sid=1");
}

#[tokio::test]
async fn forward_request_captures_response_headers() {
    use axum::response::IntoResponse;

    let app = Router::new().route(
        "/with-headers",
        get(|| async { ([("x-response-header", "response-value")], "body").into_response() }),
    );
    let base_url = start_local_server(app).await;

    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = make_request("with-headers", HashMap::new());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.headers.get("x-response-header").unwrap(),
        "response-value"
    );
}

#[tokio::test]
async fn forward_request_handles_404() {
    let app = Router::new(); // no routes — everything 404s
    let base_url = start_local_server(app).await;

    let client = http_client();
    let config = ClientConfig {
        forward_to: base_url,
        ..ClientConfig::default()
    };
    let req = make_request("nonexistent", HashMap::new());

    let resp = forward_request(&client, &config, &req).await;

    assert_eq!(resp.status, 404);
}

// --- run_connection integration tests ---

use outpunch::server::{OutpunchServer, ServerConfig as CoreServerConfig};

async fn start_outpunch_server(secret: &str) -> String {
    let server = OutpunchServer::new(CoreServerConfig {
        secret: secret.to_string(),
        timeout: std::time::Duration::from_secs(5),
        ..CoreServerConfig::default()
    });
    let app = outpunch_axum::router(server);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("ws://127.0.0.1:{}/ws", addr.port())
}

/// Polls a tunnel URL until the client is registered (the server stops answering 502).
async fn wait_for_tunnel(url: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while reqwest::get(url).await.unwrap().status() == 502 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the client never registered"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn run_connection_authenticates_and_receives_requests() {
    let ws_url = start_outpunch_server("test-secret").await;
    let local_app = Router::new().route("/api/hello", get(|| async { "world" }));
    let local_url = start_local_server(local_app).await;

    let config = ClientConfig {
        server_url: ws_url.clone(),
        secret: "test-secret".to_string(),
        service: "my-service".to_string(),
        forward_to: local_url,
        ..ClientConfig::default()
    };

    // Run connection in background — it will block listening for requests
    let config_clone = config.clone();
    let conn_handle = tokio::spawn(async move { run_connection(&config_clone).await });

    // Make an HTTP request through the tunnel
    let http_url = ws_url.replace("ws://", "http://").replace("/ws", "");
    wait_for_tunnel(&format!("{http_url}/tunnel/my-service/api/hello")).await;
    let resp = reqwest::get(format!("{http_url}/tunnel/my-service/api/hello"))
        .await
        .unwrap();

    assert_eq!(resp.status(), 200);

    // The response body is base64 encoded by the client, decoded by the adapter
    let body = resp.text().await.unwrap();
    assert_eq!(body, "world");

    conn_handle.abort();
}

#[tokio::test]
async fn run_connection_fails_with_wrong_secret() {
    let ws_url = start_outpunch_server("correct-secret").await;

    let config = ClientConfig {
        server_url: ws_url,
        secret: "wrong-secret".to_string(),
        service: "my-service".to_string(),
        ..ClientConfig::default()
    };

    let (logs, _guard) = capture::start();
    let result = run_connection(&config).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("auth rejected"));
    // The in-process server logs its own "auth rejected" too; this is the client's.
    let event = logs.find_from("outpunch_client", "auth rejected");
    assert_eq!(event.level, tracing::Level::ERROR);
    assert!(event.field("reason").unwrap().contains("invalid token"));
    assert!(
        logs.events()
            .iter()
            .all(|e| e.fields.values().all(|v| !v.contains("wrong-secret"))),
        "the secret was logged: {:#?}",
        logs.events()
    );
}

#[tokio::test]
async fn run_connection_fails_when_server_unreachable() {
    let config = ClientConfig {
        server_url: "ws://127.0.0.1:1/ws".to_string(), // nothing listening
        secret: "secret".to_string(),
        service: "my-service".to_string(),
        ..ClientConfig::default()
    };

    let result = run_connection(&config).await;
    assert!(result.is_err());
}

// --- edge case tests using a raw WS server for precise control ---

use axum::extract::ws::{Message as AxumWsMsg, WebSocket, WebSocketUpgrade};

/// Start a WS server that runs a custom handler for each connection.
async fn start_raw_ws_server<F, Fut>(handler: F) -> String
where
    F: Fn(WebSocket) -> Fut + Clone + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let app = Router::new().route(
        "/ws",
        axum::routing::get(move |ws: WebSocketUpgrade| {
            let handler = handler.clone();
            async move { ws.on_upgrade(handler) }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("ws://127.0.0.1:{}/ws", addr.port())
}

#[tokio::test]
async fn run_connection_handles_server_close_frame() {
    // Server authenticates then immediately sends Close
    let ws_url = start_raw_ws_server(|mut socket| async move {
        // Read auth
        let _ = socket.recv().await;
        // Send auth_ok
        socket
            .send(AxumWsMsg::Text(r#"{"type":"auth_ok"}"#.into()))
            .await
            .unwrap();
        // Send Close
        socket.send(AxumWsMsg::Close(None)).await.unwrap();
    })
    .await;

    let config = ClientConfig {
        server_url: ws_url,
        secret: "s".to_string(),
        service: "svc".to_string(),
        ..ClientConfig::default()
    };

    // Should return Ok — clean close
    let result = run_connection(&config).await;
    assert!(result.is_ok());
}

/// Runs a client against a server that sends `frames` after auth_ok, then a request for
/// `/hello`, then closes. Returns the request id and status of the client's answer, or `None`
/// if the connection ended first.
async fn answer_after(frames: Vec<AxumWsMsg>) -> Option<(String, u16)> {
    let local_url =
        start_local_server(Router::new().route("/hello", get(|| async { "world" }))).await;
    let (answer_tx, mut answer_rx) = tokio::sync::mpsc::unbounded_channel();
    let ws_url = start_raw_ws_server(move |mut socket| {
        let answer_tx = answer_tx.clone();
        let frames = frames.clone();
        async move {
            let _ = socket.recv().await;
            let _ = socket
                .send(AxumWsMsg::Text(r#"{"type":"auth_ok"}"#.into()))
                .await;
            for frame in frames {
                let _ = socket.send(frame).await;
            }
            let request = protocol::serialize_request(&make_request("hello", HashMap::new()));
            let _ = socket.send(AxumWsMsg::Text(request.into())).await;
            let answer = loop {
                match socket.recv().await {
                    Some(Ok(AxumWsMsg::Text(text))) => match protocol::parse_message(&text) {
                        Ok(Message::Response(r)) => break Some((r.request_id, r.status)),
                        _ => break None,
                    },
                    Some(Ok(AxumWsMsg::Ping(_) | AxumWsMsg::Pong(_))) => continue,
                    _ => break None,
                }
            };
            let _ = answer_tx.send(answer);
            let _ = socket.send(AxumWsMsg::Close(None)).await;
        }
    })
    .await;

    let config = ClientConfig {
        server_url: ws_url,
        secret: "s".to_string(),
        service: "my-service".to_string(),
        forward_to: local_url,
        ..ClientConfig::default()
    };
    let (result, answer) = tokio::join!(run_connection(&config), answer_rx.recv());
    assert!(result.is_ok(), "{result:?}");
    answer.flatten()
}

#[tokio::test]
async fn run_connection_ignores_non_request_messages() {
    let frames = vec![
        AxumWsMsg::Text("not json".into()),
        AxumWsMsg::Text(r#"{"type":"auth_ok"}"#.into()),
    ];
    assert_eq!(
        answer_after(frames).await,
        Some(("test-req-id".to_string(), 200))
    );
}

#[tokio::test]
async fn run_connection_ignores_binary_frames() {
    let frames = vec![AxumWsMsg::Binary(vec![0xFF, 0xFE].into())];
    assert_eq!(
        answer_after(frames).await,
        Some(("test-req-id".to_string(), 200))
    );
}

#[tokio::test]
async fn authenticate_fails_on_binary_auth_response() {
    // Server sends binary frame instead of auth_ok text
    let ws_url = start_raw_ws_server(|mut socket| async move {
        let _ = socket.recv().await;
        socket
            .send(AxumWsMsg::Binary(vec![0x00].into()))
            .await
            .unwrap();
    })
    .await;

    let config = ClientConfig {
        server_url: ws_url,
        secret: "s".to_string(),
        service: "svc".to_string(),
        ..ClientConfig::default()
    };

    let result = run_connection(&config).await;
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("unexpected WS message type")
    );
}

#[tokio::test]
async fn authenticate_fails_on_unexpected_message_type() {
    // Server sends a request message instead of auth_ok
    let ws_url = start_raw_ws_server(|mut socket| async move {
        let _ = socket.recv().await;
        socket
            .send(AxumWsMsg::Text(
                r#"{"type":"request","request_id":"x","service":"s","method":"GET","path":"/"}"#
                    .into(),
            ))
            .await
            .unwrap();
    })
    .await;

    let config = ClientConfig {
        server_url: ws_url,
        secret: "s".to_string(),
        service: "svc".to_string(),
        ..ClientConfig::default()
    };

    let result = run_connection(&config).await;
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("unexpected message during auth")
    );
}

#[tokio::test]
async fn run_connection_returns_the_error_when_the_server_connection_breaks() {
    use tokio::io::AsyncWriteExt;
    // A raw TCP server: authenticate, then send half a text frame and drop the socket.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let _ = ws.next().await;
        ws.send(WsMessage::text(r#"{"type":"auth_ok"}"#))
            .await
            .unwrap();
        ws.get_mut().write_all(&[0x81, 0x05, b'h']).await.unwrap();
    });
    let config = ClientConfig {
        server_url: format!("ws://127.0.0.1:{}/ws", addr.port()),
        secret: "s".to_string(),
        service: "svc".to_string(),
        ..ClientConfig::default()
    };

    let result = run_connection(&config).await;

    let err = result.expect_err("a broken connection ended as a clean close");
    assert!(err.downcast_ref::<ConnectionError>().is_none(), "{err}");
}

/// Runs one connection with a short idle timeout. The outer limit only guards against a hang.
async fn run_connection_with_short_idle(
    server_url: String,
) -> Result<Result<(), Box<dyn std::error::Error + Send + Sync>>, tokio::time::error::Elapsed> {
    let config = ClientConfig {
        server_url,
        secret: "s".to_string(),
        service: "svc".to_string(),
        idle_timeout: Duration::from_millis(300),
        ..ClientConfig::default()
    };
    tokio::time::timeout(Duration::from_secs(10), run_connection(&config)).await
}

#[tokio::test]
async fn run_connection_gives_up_on_a_server_that_never_answers_the_handshake() {
    // Accepts the TCP connection and holds it without writing a byte.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (_held, _) = listener.accept().await.unwrap();
        std::future::pending::<()>().await;
    });

    let result = run_connection_with_short_idle(format!("ws://127.0.0.1:{}/ws", addr.port())).await;

    assert!(
        matches!(
            &result,
            Ok(Err(e)) if matches!(e.downcast_ref(), Some(ConnectionError::Connect(_)))
        ),
        "{result:?}"
    );
}

#[tokio::test]
async fn run_connection_gives_up_on_a_server_that_never_answers_auth() {
    let ws_url = start_raw_ws_server(|mut socket| async move {
        let _ = socket.recv().await;
        std::future::pending::<()>().await;
        drop(socket);
    })
    .await;

    let result = run_connection_with_short_idle(ws_url).await;

    assert!(
        matches!(
            &result,
            Ok(Err(e)) if matches!(e.downcast_ref(), Some(ConnectionError::ServerSilent(_)))
        ),
        "{result:?}"
    );
}

fn make_request(path: &str, query: HashMap<String, String>) -> TunnelRequest {
    TunnelRequest {
        msg_type: "request".to_string(),
        request_id: "test-req-id".to_string(),
        service: "my-service".to_string(),
        method: "GET".to_string(),
        path: path.to_string(),
        query,
        headers: HashMap::new(),
        body: None,
        body_encoding: None,
        raw_path: None,
        raw_query: None,
        header_pairs: None,
    }
}

/// Through the axum adapter and a running client: the local service gets the URL exactly as the
/// caller sent it, and a path that climbs out of forward_to's path never reaches it.
#[tokio::test]
async fn the_local_service_receives_the_callers_url_through_the_axum_adapter() {
    let ws_url = start_outpunch_server("test-secret").await;
    let (local_url, targets) = start_target_recording_server().await;
    let config = ClientConfig {
        server_url: ws_url.clone(),
        secret: "test-secret".to_string(),
        service: "my-service".to_string(),
        forward_to: format!("{local_url}/base"),
        ..ClientConfig::default()
    };
    let conn_handle = tokio::spawn(async move { run_connection(&config).await });
    let http_url = ws_url.replace("ws://", "http://").replace("/ws", "");
    wait_for_tunnel(&format!("{http_url}/tunnel/my-service/ready")).await;
    targets.lock().unwrap().clear();

    let sent = reqwest::get(format!(
        "{http_url}/tunnel/my-service/files/a%2Fb?q=a%26b&x=1&x=2&flag&e=%3D%23%25"
    ))
    .await
    .unwrap();
    let climbing = reqwest::get(format!("{http_url}/tunnel/my-service/..%2F..%2Fsecret"))
        .await
        .unwrap();

    assert_eq!(sent.status(), 200);
    assert_eq!(climbing.status(), 400);
    assert_eq!(
        *targets.lock().unwrap(),
        ["/base/files/a%2Fb?q=a%26b&x=1&x=2&flag&e=%3D%23%25"]
    );
    conn_handle.abort();
}

/// Through the axum adapter and a running client: repeated request headers reach the local
/// service and repeated response headers reach the caller, every value kept.
#[tokio::test]
async fn repeated_headers_cross_the_tunnel_both_ways_through_the_axum_adapter() {
    let ws_url = start_outpunch_server("test-secret").await;
    let (local_url, heads) = start_head_recording_server(
        b"HTTP/1.1 200 OK\r\nSet-Cookie: session=abc\r\nSet-Cookie: csrf=xyz\r\n\
          Content-Length: 2\r\nConnection: close\r\n\r\nok",
    )
    .await;
    let config = ClientConfig {
        server_url: ws_url.clone(),
        secret: "test-secret".to_string(),
        service: "my-service".to_string(),
        forward_to: local_url,
        ..ClientConfig::default()
    };
    let conn_handle = tokio::spawn(async move { run_connection(&config).await });
    let http_url = ws_url.replace("ws://", "http://").replace("/ws", "");
    wait_for_tunnel(&format!("{http_url}/tunnel/my-service/ready")).await;
    heads.lock().unwrap().clear();

    let resp = reqwest::Client::new()
        .get(format!("{http_url}/tunnel/my-service/x"))
        .header("cookie", "a=1")
        .header("x-multi", "one")
        .header("cookie", "b=2")
        .header("x-multi", "two")
        .send()
        .await
        .unwrap();

    let cookies: Vec<_> = resp.headers().get_all("set-cookie").iter().collect();
    assert_eq!(cookies, ["session=abc", "csrf=xyz"]);
    let head = heads.lock().unwrap()[0].clone();
    let expected: Vec<Vec<u8>> = ["cookie: a=1", "cookie: b=2", "x-multi: one", "x-multi: two"]
        .map(|line| line.as_bytes().to_vec())
        .to_vec();
    assert_eq!(header_lines(&head, &["cookie", "x-multi"]), expected);
    conn_handle.abort();
}

#[tokio::test]
async fn run_connection_does_not_serialize_requests_behind_slow_one() {
    let ws_url = start_outpunch_server("test-secret").await;
    let slow_started = std::sync::Arc::new(tokio::sync::Notify::new());
    let local_app = Router::new()
        .route(
            "/slow",
            get({
                let slow_started = slow_started.clone();
                || async move {
                    slow_started.notify_one();
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    "slow"
                }
            }),
        )
        .route("/fast", get(|| async { "fast" }));
    let local_url = start_local_server(local_app).await;

    let config = ClientConfig {
        server_url: ws_url.clone(),
        secret: "test-secret".to_string(),
        service: "my-service".to_string(),
        forward_to: local_url,
        ..ClientConfig::default()
    };
    let conn_handle = tokio::spawn(async move { run_connection(&config).await });

    let http_url = ws_url.replace("ws://", "http://").replace("/ws", "");
    wait_for_tunnel(&format!("{http_url}/tunnel/my-service/fast")).await;
    let slow_url = format!("{http_url}/tunnel/my-service/slow");
    let slow = tokio::spawn(async move { reqwest::get(slow_url).await });
    // The slow request is in the local service before the fast one is sent.
    tokio::time::timeout(Duration::from_secs(5), slow_started.notified())
        .await
        .expect("the slow request never reached the local service");

    let fast = tokio::time::timeout(
        Duration::from_secs(1),
        reqwest::get(format!("{http_url}/tunnel/my-service/fast")),
    )
    .await
    .expect("fast request should not wait behind the slow one")
    .unwrap();
    assert_eq!(fast.text().await.unwrap(), "fast");

    slow.abort();
    conn_handle.abort();
}

fn heartbeat_config(ws_url: String) -> ClientConfig {
    ClientConfig {
        server_url: ws_url,
        secret: "s".to_string(),
        service: "svc".to_string(),
        ping_interval: Duration::from_millis(200),
        idle_timeout: Duration::from_secs(1),
        ..ClientConfig::default()
    }
}

// R31 in spec/REQUIREMENTS.md: a server that stops answering (a half-open connection, as when
// a Heroku dyno goes away without closing the socket) is detected within idle_timeout, not
// when TCP gives up on the unacknowledged pings (~15 minutes on Linux).
#[tokio::test]
async fn run_connection_gives_up_on_a_server_that_stops_answering() {
    let ws_url = start_raw_ws_server(|mut socket| async move {
        let _ = socket.recv().await;
        socket
            .send(AxumWsMsg::Text(r#"{"type":"auth_ok"}"#.into()))
            .await
            .unwrap();
        // Hold the socket without reading it: pings get no pong.
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(socket);
    })
    .await;

    let (logs, _guard) = capture::start();
    let started = std::time::Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        run_connection(&heartbeat_config(ws_url)),
    )
    .await
    .expect("the client should give up well before the server lets go");
    let err = result.unwrap_err().to_string();
    assert!(err.contains("no message from the server"), "{err}");
    assert!(started.elapsed() >= Duration::from_millis(900));
    let event = logs.find("no message from the server; reconnecting");
    assert_eq!(event.level, tracing::Level::WARN);
    assert_eq!(event.field("idle_s"), Some("1"));
}

#[tokio::test]
async fn run_connection_stays_up_while_the_server_answers_pings() {
    // axum answers pings while the handler keeps reading.
    let ws_url = start_raw_ws_server(|mut socket| async move {
        let _ = socket.recv().await;
        socket
            .send(AxumWsMsg::Text(r#"{"type":"auth_ok"}"#.into()))
            .await
            .unwrap();
        while socket.recv().await.is_some() {}
    })
    .await;

    let still_running = tokio::time::timeout(
        Duration::from_secs(3),
        run_connection(&heartbeat_config(ws_url)),
    )
    .await;
    assert!(
        still_running.is_err(),
        "the client ended the connection: {still_running:?}"
    );
}

#[tokio::test]
async fn heartbeat_continues_while_a_slow_request_is_in_flight() {
    let ws_url = start_outpunch_server("test-secret").await;
    let local_app = Router::new().route(
        "/slow",
        get(|| async {
            tokio::time::sleep(Duration::from_secs(3)).await;
            "slow"
        }),
    );
    let local_url = start_local_server(local_app).await;
    let config = ClientConfig {
        server_url: ws_url.clone(),
        secret: "test-secret".to_string(),
        service: "my-service".to_string(),
        forward_to: local_url,
        ping_interval: Duration::from_millis(200),
        idle_timeout: Duration::from_secs(1),
        ..ClientConfig::default()
    };
    let conn_handle = tokio::spawn(async move { run_connection(&config).await });

    // The request outlasts the idle timeout three times over; pongs keep the client connected.
    let http_url = ws_url.replace("ws://", "http://").replace("/ws", "");
    wait_for_tunnel(&format!("{http_url}/tunnel/my-service/missing")).await;
    let resp = reqwest::get(format!("{http_url}/tunnel/my-service/slow"))
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.text().await.unwrap(), "slow");
    assert!(
        !conn_handle.is_finished(),
        "the client dropped the connection"
    );
    conn_handle.abort();
}

/// An outcome of `run_connection`, and the message, reason and level `log_end` should give it.
type EndCase = (
    Result<(), Box<dyn std::error::Error + Send + Sync>>,
    &'static str,
    &'static str,
    tracing::Level,
);

#[test]
fn log_end_names_how_each_connection_ended() {
    let cases: Vec<EndCase> = vec![
        (
            Ok(()),
            "connection closed",
            "server_closed",
            tracing::Level::INFO,
        ),
        (
            Err(ConnectionError::AuthRejected("invalid token".into()).into()),
            "connection closed",
            "auth_rejected",
            tracing::Level::INFO,
        ),
        (
            Err(ConnectionError::ServerSilent(Duration::from_secs(75)).into()),
            "connection closed",
            "idle",
            tracing::Level::INFO,
        ),
        (
            Err(ConnectionError::WriteTimedOut(Duration::from_secs(75)).into()),
            "connection closed",
            "write_timeout",
            tracing::Level::INFO,
        ),
        (
            Err("connection reset".into()),
            "connection closed",
            "error",
            tracing::Level::WARN,
        ),
    ];
    for (result, message, reason, level) in cases {
        let (logs, _guard) = capture::start();
        log_end(&result, Duration::from_secs(42));
        let event = logs.find(message);
        assert_eq!(
            (
                event.field("reason"),
                event.level,
                event.field("duration_s")
            ),
            (Some(reason), level, Some("42"))
        );
    }

    let (logs, _guard) = capture::start();
    log_end(
        &Err(ConnectionError::Connect("refused".into()).into()),
        Duration::ZERO,
    );
    assert_eq!(logs.find("connect failed").level, tracing::Level::WARN);
}

#[tokio::test]
async fn each_request_is_logged_once_with_its_path_and_status_but_not_its_query() {
    let ws_url = start_outpunch_server("test-secret").await;
    let local_url =
        start_local_server(Router::new().route("/api/hello", get(|| async { "world" }))).await;
    let config = ClientConfig {
        server_url: ws_url.clone(),
        secret: "test-secret".to_string(),
        service: "my-service".to_string(),
        forward_to: local_url,
        ..ClientConfig::default()
    };
    let (logs, _guard) = capture::start();
    let conn_handle = tokio::spawn(async move { run_connection(&config).await });

    let http_url = ws_url.replace("ws://", "http://").replace("/ws", "");
    wait_for_tunnel(&format!("{http_url}/tunnel/my-service/ready")).await;
    let resp = reqwest::get(format!(
        "{http_url}/tunnel/my-service/api/hello?token=q-secret"
    ))
    .await
    .unwrap();
    assert_eq!(resp.status(), 200);

    let logged: Vec<_> = logs
        .events()
        .into_iter()
        .filter(|e| e.message() == "request" && e.field("path") == Some("/api/hello"))
        .collect();
    assert_eq!(logged.len(), 1, "{logged:#?}");
    let event = &logged[0];
    assert_eq!(event.level, tracing::Level::INFO);
    assert_eq!(
        (event.field("method"), event.field("status")),
        (Some("GET"), Some("200"))
    );
    assert!(event.field("duration_ms").is_some());
    assert!(
        logs.events()
            .iter()
            .all(|e| e.fields.values().all(|v| !v.contains("q-secret"))),
        "the query string was logged: {:#?}",
        logs.events()
    );
    conn_handle.abort();
}

#[test]
fn debug_output_of_the_config_hides_the_secret() {
    let config = ClientConfig {
        secret: "s3cr3t-value".to_string(),
        service: "svc".to_string(),
        ..ClientConfig::default()
    };
    let printed = format!("{config:?}");
    assert!(!printed.contains("s3cr3t-value"), "{printed}");
    for shown in [
        "server_url: \"ws://localhost:3000/ws\"",
        "secret: \"<redacted>\"",
        "service: \"svc\"",
        "forward_to: \"http://localhost:8080\"",
        "reconnect_delay: 5s",
        "request_timeout: 25s",
        "ping_interval: 30s",
        "idle_timeout: 75s",
    ] {
        assert!(printed.contains(shown), "{shown:?} missing from {printed}");
    }
}

#[test]
fn debug_output_of_the_config_leaves_out_the_url_query() {
    let config = ClientConfig {
        server_url: "wss://example.test/ws?token=q-secret".to_string(),
        ..ClientConfig::default()
    };
    let printed = format!("{config:?}");
    assert!(!printed.contains("q-secret"), "{printed}");
    assert!(
        printed.contains("server_url: \"wss://example.test/ws\""),
        "{printed}"
    );
}
