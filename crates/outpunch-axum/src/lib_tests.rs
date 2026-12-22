use super::*;
use axum::http::HeaderValue;
use outpunch::protocol::TunnelResponse;
use outpunch::test_capture as capture;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

// --- parse_query ---

#[test]
fn parse_query_none() {
    assert_eq!(parse_query(None), HashMap::new());
}

#[test]
fn parse_query_empty_string() {
    assert_eq!(parse_query(Some("")), HashMap::new());
}

#[test]
fn parse_query_single_param() {
    let result = parse_query(Some("foo=bar"));
    assert_eq!(result.get("foo").unwrap(), "bar");
    assert_eq!(result.len(), 1);
}

#[test]
fn parse_query_multiple_params() {
    let result = parse_query(Some("foo=bar&baz=qux&num=42"));
    assert_eq!(result.get("foo").unwrap(), "bar");
    assert_eq!(result.get("baz").unwrap(), "qux");
    assert_eq!(result.get("num").unwrap(), "42");
    assert_eq!(result.len(), 3);
}

#[test]
fn parse_query_ignores_malformed_pairs() {
    let result = parse_query(Some("foo=bar&bad&baz=qux"));
    assert_eq!(result.get("foo").unwrap(), "bar");
    assert_eq!(result.get("baz").unwrap(), "qux");
    assert_eq!(result.len(), 2);
}

#[test]
fn parse_query_value_with_equals() {
    // only splits on first =
    let result = parse_query(Some("expr=a=b"));
    assert_eq!(result.get("expr").unwrap(), "a=b");
}

// --- extract_headers ---

#[test]
fn extract_headers_passes_through_normal_headers() {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static("application/json"));
    headers.insert("authorization", HeaderValue::from_static("Bearer token"));

    let result = extract_headers(&headers);
    assert_eq!(result.get("content-type").unwrap(), "application/json");
    assert_eq!(result.get("authorization").unwrap(), "Bearer token");
}

#[test]
fn extract_headers_strips_hop_by_hop() {
    let mut headers = HeaderMap::new();
    headers.insert("host", HeaderValue::from_static("example.com"));
    headers.insert("connection", HeaderValue::from_static("keep-alive"));
    headers.insert("upgrade", HeaderValue::from_static("websocket"));
    headers.insert("transfer-encoding", HeaderValue::from_static("chunked"));
    headers.insert("x-custom", HeaderValue::from_static("keep-me"));

    let result = extract_headers(&headers);
    assert!(!result.contains_key("host"));
    assert!(!result.contains_key("connection"));
    assert!(!result.contains_key("upgrade"));
    assert!(!result.contains_key("transfer-encoding"));
    assert_eq!(result.get("x-custom").unwrap(), "keep-me");
    assert_eq!(result.len(), 1);
}

#[test]
fn extract_headers_empty() {
    let headers = HeaderMap::new();
    let result = extract_headers(&headers);
    assert!(result.is_empty());
}

// --- tunnel_response_to_axum ---

#[tokio::test]
async fn response_plain_body() {
    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abc".to_string(),
        status: 200,
        headers: HashMap::from([("content-type".to_string(), "text/plain".to_string())]),
        body: Some("hello world".to_string()),
        body_encoding: None,
        header_pairs: None,
    };

    let axum_resp = tunnel_response_to_axum(resp);
    assert_eq!(axum_resp.status(), StatusCode::OK);
    assert_eq!(
        axum_resp.headers().get("content-type").unwrap(),
        "text/plain"
    );

    let body = axum::body::to_bytes(axum_resp.into_body(), 1024)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), b"hello world");
}

#[tokio::test]
async fn response_base64_body() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;

    let original = "hello from tunnel";
    let encoded = BASE64.encode(original);

    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abc".to_string(),
        status: 200,
        headers: HashMap::new(),
        body: Some(encoded),
        body_encoding: Some("base64".to_string()),
        header_pairs: None,
    };

    let axum_resp = tunnel_response_to_axum(resp);
    let body = axum::body::to_bytes(axum_resp.into_body(), 1024)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), b"hello from tunnel");
}

#[tokio::test]
async fn response_invalid_base64_falls_back_to_raw() {
    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abc".to_string(),
        status: 200,
        headers: HashMap::new(),
        body: Some("not valid base64!!!".to_string()),
        body_encoding: Some("base64".to_string()),
        header_pairs: None,
    };

    let axum_resp = tunnel_response_to_axum(resp);
    let body = axum::body::to_bytes(axum_resp.into_body(), 1024)
        .await
        .unwrap();
    // Falls back to raw bytes of the string
    assert_eq!(body.as_ref(), b"not valid base64!!!");
}

#[tokio::test]
async fn response_empty_body() {
    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abc".to_string(),
        status: 204,
        headers: HashMap::new(),
        body: None,
        body_encoding: None,
        header_pairs: None,
    };

    let axum_resp = tunnel_response_to_axum(resp);
    assert_eq!(axum_resp.status(), StatusCode::NO_CONTENT);

    let body = axum::body::to_bytes(axum_resp.into_body(), 1024)
        .await
        .unwrap();
    assert!(body.is_empty());
}

#[tokio::test]
async fn response_preserves_status_codes() {
    for (code, expected) in [
        (200, StatusCode::OK),
        (201, StatusCode::CREATED),
        (400, StatusCode::BAD_REQUEST),
        (404, StatusCode::NOT_FOUND),
        (500, StatusCode::INTERNAL_SERVER_ERROR),
        (502, StatusCode::BAD_GATEWAY),
        (504, StatusCode::GATEWAY_TIMEOUT),
    ] {
        let resp = TunnelResponse {
            msg_type: "response".to_string(),
            request_id: "abc".to_string(),
            status: code,
            headers: HashMap::new(),
            body: None,
            body_encoding: None,
            header_pairs: None,
        };

        let axum_resp = tunnel_response_to_axum(resp);
        assert_eq!(axum_resp.status(), expected, "failed for status {code}");
    }
}

#[tokio::test]
async fn response_multiple_headers() {
    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abc".to_string(),
        status: 200,
        headers: HashMap::from([
            ("content-type".to_string(), "application/pdf".to_string()),
            (
                "content-disposition".to_string(),
                "attachment; filename=\"report.pdf\"".to_string(),
            ),
            ("x-custom".to_string(), "value".to_string()),
        ]),
        body: None,
        body_encoding: None,
        header_pairs: None,
    };

    let axum_resp = tunnel_response_to_axum(resp);
    assert_eq!(
        axum_resp.headers().get("content-type").unwrap(),
        "application/pdf"
    );
    assert_eq!(
        axum_resp.headers().get("content-disposition").unwrap(),
        "attachment; filename=\"report.pdf\""
    );
    assert_eq!(axum_resp.headers().get("x-custom").unwrap(), "value");
}

#[tokio::test]
async fn response_with_invalid_header_name_returns_502() {
    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abc".to_string(),
        status: 200,
        headers: HashMap::from([("invalid header\n".to_string(), "value".to_string())]),
        body: Some("ok".to_string()),
        body_encoding: None,
        header_pairs: None,
    };

    let axum_resp = tunnel_response_to_axum(resp);
    // Invalid header name causes builder to fail, falls back to 502
    assert_eq!(axum_resp.status(), StatusCode::BAD_GATEWAY);
}

/// The fields of every captured event, so a test can check nothing from a message leaked.
fn all_field_values(logs: &capture::Captured) -> String {
    logs.events()
        .iter()
        .flat_map(|e| e.fields.values().cloned())
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn invalid_base64_response_body_is_logged() {
    let (logs, _guard) = capture::start();
    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abcdef1234567890".to_string(),
        status: 200,
        headers: HashMap::new(),
        body: Some("not valid base64!!!".to_string()),
        body_encoding: Some("base64".to_string()),
        header_pairs: None,
    };

    tunnel_response_to_axum(resp);

    let event = logs.find("response body not valid base64; sent as is");
    assert_eq!(
        (event.level, event.field("req")),
        (tracing::Level::WARN, Some("abcdef12"))
    );
    assert!(!all_field_values(&logs).contains("not valid base64!!!"));
}

#[tokio::test]
async fn invalid_response_header_is_logged() {
    let (logs, _guard) = capture::start();
    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abcdef1234567890".to_string(),
        status: 200,
        headers: HashMap::from([("x-bad".to_string(), "secret-value\n".to_string())]),
        body: Some("ok".to_string()),
        body_encoding: None,
        header_pairs: None,
    };

    let axum_resp = tunnel_response_to_axum(resp);

    assert_eq!(axum_resp.status(), StatusCode::BAD_GATEWAY);
    let event = logs.find("invalid response header; responding 502");
    assert_eq!(
        (event.level, event.field("req")),
        (tracing::Level::WARN, Some("abcdef12"))
    );
    assert!(!all_field_values(&logs).contains("secret-value"));
}

#[tokio::test]
async fn request_body_read_error_is_a_bad_request_not_too_large() {
    let server = Arc::new(OutpunchServer::new(config(Duration::from_secs(1))));
    let failing = futures_util::stream::iter([Err::<axum::body::Bytes, _>(std::io::Error::other(
        "connection reset",
    ))]);

    let resp = handle_tunnel(
        server,
        "my-service".to_string(),
        "upload".to_string(),
        Method::POST,
        Uri::from_static("/tunnel/my-service/upload"),
        HeaderMap::new(),
        Body::from_stream(failing),
    )
    .await;

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    assert_eq!(body.as_ref(), b"could not read request body");
}

const BODY_LIMIT: usize = 100;

/// The status of a request whose body arrives in chunks of these sizes, to a server with
/// `max_body_size` `BODY_LIMIT` and no client: 502 means the body was read and passed on.
async fn status_for_body_chunks(sizes: &[usize]) -> StatusCode {
    let server = Arc::new(OutpunchServer::new(outpunch::server::ServerConfig {
        max_body_size: BODY_LIMIT,
        ..config(Duration::from_secs(1))
    }));
    let chunks: Vec<Result<axum::body::Bytes, std::io::Error>> = sizes
        .iter()
        .map(|&n| Ok(axum::body::Bytes::from(vec![b'x'; n])))
        .collect();
    handle_tunnel(
        server,
        "my-service".to_string(),
        "upload".to_string(),
        Method::POST,
        Uri::from_static("/tunnel/my-service/upload"),
        HeaderMap::new(),
        Body::from_stream(futures_util::stream::iter(chunks)),
    )
    .await
    .status()
}

#[tokio::test]
async fn request_body_of_exactly_the_limit_is_accepted() {
    assert_eq!(
        status_for_body_chunks(&[BODY_LIMIT]).await,
        StatusCode::BAD_GATEWAY
    );
}

#[tokio::test]
async fn request_body_over_the_limit_across_chunks_is_too_large() {
    let first = BODY_LIMIT / 2;
    assert_eq!(
        status_for_body_chunks(&[first, BODY_LIMIT + 1 - first]).await,
        StatusCode::PAYLOAD_TOO_LARGE
    );
}

// The client reads nothing until every request is queued, so the pipe fills and the rest wait in
// the adapter's queue; none may be lost there.
#[tokio::test(start_paused = true)]
async fn slow_reading_client_does_not_lose_requests() {
    const REQUESTS: usize = 100;

    let net = Network::serve(config(Duration::from_secs(10)));
    let mut ws = duplex_client(&net, WebSocketConfig::default()).await;
    let callers: Vec<_> = (0..REQUESTS)
        .map(|_| tokio::spawn(post(net.clone())))
        .collect();

    until_idle().await;
    let mut received = 0;
    while next_request(&mut ws).await.is_some() {
        received += 1;
    }

    assert_eq!(
        received, REQUESTS,
        "requests were dropped before reaching the client"
    );
    for caller in callers {
        caller.abort();
    }
}

// F5 in spec/FINDINGS.md (spec/AxumLate.cfg): requests whose callers already got 504 are
// dropped from the adapter queue instead of written. The client keeps reading, slowly: each
// write finishes well within the request timeout (so F7's write timeout never fires), but
// requests queued behind the others time out before their turn.
#[tokio::test(start_paused = true)]
async fn timed_out_requests_are_not_delivered_later() {
    const REQUESTS: usize = 100;
    const TIMEOUT: Duration = Duration::from_millis(500);
    // Not a divisor of TIMEOUT, so no read falls on the instant the callers time out.
    const PACE: Duration = Duration::from_millis(30);
    // The client's read buffer: a small one holds at most part of one frame beyond the frame
    // being read, instead of draining the pipe ahead of the reader.
    const CLIENT_READ_BUFFER: usize = 4 * 1024;

    let (logs, _guard) = capture::start();
    let net = Network::serve(config(TIMEOUT));
    let mut ws = duplex_client(
        &net,
        WebSocketConfig::default().read_buffer_size(CLIENT_READ_BUFFER),
    )
    .await;
    let callers: Vec<_> = (0..REQUESTS)
        .map(|_| tokio::spawn(post(net.clone())))
        .collect();

    let mut received = 0;
    while next_request(&mut ws).await.is_some() {
        received += 1;
        tokio::time::sleep(PACE).await;
    }
    let mut statuses = Vec::new();
    for caller in callers {
        statuses.push(caller.await.unwrap());
    }

    assert!(statuses.iter().all(|&s| s == 504), "statuses: {statuses:?}");
    // Every caller gets its 504 at TIMEOUT. A request reaches the client only if the adapter
    // wrote it before then: one frame for each read up to TIMEOUT (one at 0, then one per PACE),
    // plus the frames already written and not yet read at that moment, which is what the buffers
    // between them hold: the pipe's whole frames and one partial frame, one partial frame in the
    // client's read buffer, and one frame in the server's WebSocket sink. PIPE_BYTES / BODY_BYTES
    // (4) is an upper bound on the pipe's whole frames: with frame overhead only 3 fit.
    // 17 + 7 = 24 of 100; without the check all 100 arrive.
    let reads_before_timeout = (TIMEOUT.as_millis() / PACE.as_millis()) as usize + 1;
    let buffered = PIPE_BYTES / BODY_BYTES + 3;
    assert!(received > 0, "no request reached the client at all");
    assert!(
        received <= reads_before_timeout + buffered,
        "{received} of {REQUESTS} requests reached the client after their callers got 504"
    );
    // Every request the client did not receive was dropped one by one, at DEBUG.
    let dropped = logs
        .events()
        .into_iter()
        .filter(|e| e.message() == "dropped request whose caller was already answered")
        .collect::<Vec<_>>();
    assert_eq!(dropped.len(), REQUESTS - received);
    assert!(dropped.iter().all(|e| e.level == tracing::Level::DEBUG));
}

type ClientSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn serve(timeout: Duration) -> std::net::SocketAddr {
    serve_with(config(timeout)).await
}

async fn serve_with(config: outpunch::server::ServerConfig) -> std::net::SocketAddr {
    let server = OutpunchServer::new(config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(server)).await.unwrap();
    });
    addr
}

async fn authed_client(addr: std::net::SocketAddr) -> ClientSocket {
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    ws.send(ClientMessage::text(
        r#"{"type":"auth","token":"test-secret","service":"my-service"}"#,
    ))
    .await
    .unwrap();
    let _auth_ok = ws.next().await.unwrap().unwrap();
    ws
}

/// Sends `n` requests with 256 KB bodies and returns their status codes.
async fn upload_all(addr: std::net::SocketAddr, n: usize) -> Vec<u16> {
    let http = reqwest::Client::new();
    let body = "x".repeat(256 * 1024);
    let requests: Vec<_> = (0..n)
        .map(|_| {
            let http = http.clone();
            let body = body.clone();
            tokio::spawn(async move {
                http.post(format!("http://{addr}/tunnel/my-service/upload"))
                    .body(body)
                    .send()
                    .await
                    .unwrap()
                    .status()
                    .as_u16()
            })
        })
        .collect();
    let mut statuses = Vec::new();
    for r in requests {
        statuses.push(r.await.unwrap());
    }
    statuses
}

// In-memory network for tests that depend on timing: `axum::serve` accepts
// `tokio::io::duplex` pipes instead of TCP sockets, so the server, the tunnel client and the
// callers all run on the test's single thread, with no kernel buffers, under a paused clock
// (`start_paused`). Time then moves only when every task is blocked, so timeouts and pacing are
// exact in virtual time and do not depend on the machine's load.

/// Bytes each direction of a pipe holds before its writer blocks.
const PIPE_BYTES: usize = 64 * 1024;
/// Body size of each caller's request: a pipe holds about `PIPE_BYTES / BODY_BYTES` of them.
const BODY_BYTES: usize = 16 * 1024;

type DuplexClient = tokio_tungstenite::WebSocketStream<tokio::io::DuplexStream>;

struct DuplexListener(mpsc::UnboundedReceiver<tokio::io::DuplexStream>);

impl axum::serve::Listener for DuplexListener {
    type Io = tokio::io::DuplexStream;
    type Addr = ();

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.0.recv().await {
            Some(io) => (io, ()),
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(())
    }
}

/// Connects to an adapter served over [`DuplexListener`].
#[derive(Clone)]
struct Network(mpsc::UnboundedSender<tokio::io::DuplexStream>);

impl Network {
    fn serve(config: outpunch::server::ServerConfig) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let app = router(OutpunchServer::new(config));
        tokio::spawn(async move {
            axum::serve(DuplexListener(rx), app).await.unwrap();
        });
        Network(tx)
    }

    fn connect(&self) -> tokio::io::DuplexStream {
        let (client, server) = tokio::io::duplex(PIPE_BYTES);
        self.0.send(server).unwrap();
        client
    }
}

fn config(timeout: Duration) -> outpunch::server::ServerConfig {
    outpunch::server::ServerConfig {
        secret: "test-secret".to_string(),
        timeout,
        ..outpunch::server::ServerConfig::default()
    }
}

/// A tunnel client for "my-service", authenticated.
async fn duplex_client(net: &Network, ws_config: WebSocketConfig) -> DuplexClient {
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    let (mut ws, _) = tokio_tungstenite::client_async_with_config(
        "ws://outpunch/ws",
        net.connect(),
        Some(ws_config),
    )
    .await
    .unwrap();
    ws.send(ClientMessage::text(
        r#"{"type":"auth","token":"test-secret","service":"my-service"}"#,
    ))
    .await
    .unwrap();
    let _auth_ok = ws.next().await.unwrap().unwrap();
    ws
}

/// A caller: one POST with a `BODY_BYTES` body on its own connection; returns the status code.
async fn post(net: Network) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut io = net.connect();
    let head = format!(
        "POST /tunnel/my-service/upload HTTP/1.1\r\nhost: outpunch\r\n\
         content-length: {BODY_BYTES}\r\nconnection: close\r\n\r\n"
    );
    io.write_all(head.as_bytes()).await.unwrap();
    io.write_all(&[b'x'; BODY_BYTES]).await.unwrap();
    let mut response = Vec::new();
    io.read_to_end(&mut response).await.unwrap();
    let response = String::from_utf8_lossy(&response);
    let status = response.split_whitespace().nth(1);
    status
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no HTTP status line in {response:?}"))
}

/// Returns once every task is blocked and no timer is due within 1 ms: with the clock paused, the
/// runtime moves time forward, and so ends this sleep, only when nothing else can run.
async fn until_idle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

/// The next request frame, or `None` once the runtime goes idle with none to read.
async fn next_request(ws: &mut DuplexClient) -> Option<String> {
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    loop {
        tokio::select! {
            biased;
            frame = ws.next() => match frame?.unwrap() {
                ClientMessage::Text(text) if text.contains(r#""type":"request""#) => {
                    return Some(text.to_string());
                }
                _ => {}
            },
            () = until_idle() => return None,
        }
    }
}

// F7 in spec/FINDINGS.md (spec/AxumStuck.cfg): a client that stays connected but stops reading
// is disconnected once one write has waited longer than the request timeout, so its service is
// unregistered and new requests fail fast instead of queueing.
#[tokio::test]
async fn client_that_stops_reading_is_disconnected() {
    let (logs, _guard) = capture::start();
    let addr = serve(Duration::from_millis(500)).await;
    let _ws = authed_client(addr).await;

    // The client never reads: 50 MB fills the socket buffers and blocks a write. Requests time
    // out (504) until the write timeout closes the connection; those still in flight then fail
    // with 502.
    assert!(
        upload_all(addr, 200)
            .await
            .iter()
            .all(|&s| s == 504 || s == 502)
    );
    // Without the write timeout the service stays registered and requests time out (504).
    let unregistered = eventually(Duration::from_secs(5), || async {
        upload_all(addr, 1).await == vec![502]
    })
    .await;
    assert!(unregistered, "the stalled client is still registered");
    let stalled = logs.find("client stopped reading; closing connection");
    assert_eq!(
        (
            stalled.level,
            stalled.field("service"),
            stalled.field("wait_s")
        ),
        (tracing::Level::WARN, Some("my-service"), Some("0"))
    );
    assert_eq!(stalled.field("conn"), Some("1"));
}

// F6 in spec/FINDINGS.md (spec/AxumStalled.cfg): once a connection is over, a write task
// blocked on a client that never reads is aborted and the socket closed, without waiting for
// the request timeout (F7). Seen from the client: its sends fail (the server's end of the pipe
// is gone).
#[tokio::test(start_paused = true)]
async fn socket_of_a_finished_connection_closes_even_if_the_client_never_reads() {
    use tokio::io::AsyncReadExt;
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    const REQUESTS: usize = 100;
    const TIMEOUT: Duration = Duration::from_secs(30);
    // Past the adapter's 100 ms flush wait, well short of the write timeout (TIMEOUT), which
    // would also close the socket.
    const AFTER_THE_END: Duration = Duration::from_secs(1);

    let net = Network::serve(config(TIMEOUT));
    let mut stalled = duplex_client(&net, WebSocketConfig::default()).await;

    // The stalled client never reads, so the requests fill the pipe and block the write task.
    // Then a new client for the same service replaces it, which ends its connection.
    let callers: Vec<_> = (0..REQUESTS)
        .map(|_| tokio::spawn(post(net.clone())))
        .collect();
    until_idle().await;
    let _newer = duplex_client(&net, WebSocketConfig::default()).await;
    for caller in callers {
        assert_eq!(caller.await.unwrap(), 502);
    }
    tokio::time::sleep(AFTER_THE_END).await;

    let sent = stalled.send(ClientMessage::text("x".repeat(1024))).await;
    assert!(
        sent.is_err(),
        "the server kept the finished connection's socket open"
    );
    // The pipe still holds what the server wrote: it is full, so the write task was blocked
    // when the connection ended.
    let mut unread = Vec::new();
    stalled.get_mut().read_to_end(&mut unread).await.unwrap();
    assert_eq!(unread.len(), PIPE_BYTES, "the write task never blocked");
}

fn idle_config(idle: Duration) -> outpunch::server::ServerConfig {
    outpunch::server::ServerConfig {
        secret: "test-secret".to_string(),
        client_idle_timeout: idle,
        ..outpunch::server::ServerConfig::default()
    }
}

async fn status_of(addr: std::net::SocketAddr) -> u16 {
    reqwest::get(format!("http://{addr}/tunnel/my-service/x"))
        .await
        .unwrap()
        .status()
        .as_u16()
}

/// Polls until `check` holds or `limit` passes; returns whether it held.
async fn eventually<F, Fut>(limit: Duration, mut check: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + limit;
    while tokio::time::Instant::now() < deadline {
        if check().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

// R30 in spec/REQUIREMENTS.md: a client that sends nothing, not even a ping, is evicted after
// client_idle_timeout; requests then fail fast with 502 instead of timing out.
#[tokio::test]
async fn silent_client_is_evicted() {
    let addr = serve_with(idle_config(Duration::from_millis(500))).await;
    let _silent = authed_client(addr).await;

    let evicted = eventually(Duration::from_secs(5), || async {
        status_of(addr).await == 502
    })
    .await;
    assert!(evicted, "the silent client is still registered");
}

#[tokio::test]
async fn pinging_client_stays_registered() {
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    let addr = serve_with(idle_config(Duration::from_millis(500))).await;
    let mut ws = authed_client(addr).await;

    // Only pings, for four idle timeouts; each is answered with a pong, which the read loop below
    // skips.
    for _ in 0..20 {
        ws.send(ClientMessage::Ping(vec![].into())).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let started = tokio::time::Instant::now();
    let reply = tokio::spawn(async move {
        while let Some(Ok(message)) = ws.next().await {
            if let ClientMessage::Text(text) = message
                && text.contains(r#""type":"request""#)
            {
                return Some(ws);
            }
        }
        None
    });
    // A request is routed to the client (it is still registered), so it is delivered.
    let status = tokio::spawn(status_of(addr));
    assert!(
        tokio::time::timeout(Duration::from_secs(5), reply)
            .await
            .unwrap()
            .unwrap()
            .is_some(),
        "the request did not reach the client"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    status.abort();
}

// --- request bodies ---

/// POSTs `body` through the tunnel and returns the request the client receives.
async fn tunneled_request(body: Vec<u8>) -> protocol::TunnelRequest {
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    let addr = serve(Duration::from_secs(10)).await;
    let mut ws = authed_client(addr).await;
    let post = tokio::spawn(async move {
        reqwest::Client::new()
            .post(format!("http://{addr}/tunnel/my-service/upload"))
            .body(body)
            .send()
            .await
    });
    let Some(Ok(ClientMessage::Text(text))) = ws.next().await else {
        panic!("no request reached the client");
    };
    post.abort();
    match protocol::parse_message(&text).unwrap() {
        protocol::Message::Request(req) => req,
        other => panic!("expected a request, got {other:?}"),
    }
}

/// Sends `GET <target>` over a plain TCP socket, so no HTTP client rewrites the target, and
/// returns the request the client receives.
async fn tunneled_target(target: &str) -> protocol::TunnelRequest {
    tunneled_target_nested("", target).await
}

/// [`tunneled_target`] with the router nested under `nest` ("" for not nested).
async fn tunneled_target_nested(nest: &str, target: &str) -> protocol::TunnelRequest {
    let request = format!("GET {nest}{target} HTTP/1.1\r\nHost: localhost\r\n\r\n");
    tunneled_raw_nested(nest, request.as_bytes()).await
}

/// Sends `request` (raw bytes) over a plain TCP socket to a router nested under `nest`, and
/// returns the request the client receives.
async fn tunneled_raw_nested(nest: &str, request: &[u8]) -> protocol::TunnelRequest {
    use tokio::io::AsyncWriteExt;
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    let server = OutpunchServer::new(config(Duration::from_secs(10)));
    let app = if nest.is_empty() {
        router(server)
    } else {
        Router::new().nest(nest, router(server))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}{nest}/ws"))
        .await
        .unwrap();
    ws.send(ClientMessage::text(
        r#"{"type":"auth","token":"test-secret","service":"my-service"}"#,
    ))
    .await
    .unwrap();
    let _auth_ok = ws.next().await.unwrap().unwrap();
    let mut caller = tokio::net::TcpStream::connect(addr).await.unwrap();
    caller.write_all(request).await.unwrap();
    let Some(Ok(ClientMessage::Text(text))) = ws.next().await else {
        panic!("no request reached the client");
    };
    match protocol::parse_message(&text).unwrap() {
        protocol::Message::Request(req) => req,
        other => panic!("expected a request, got {other:?}"),
    }
}

#[tokio::test]
async fn the_raw_path_and_query_are_sent_as_the_caller_wrote_them() {
    let req = tunneled_target("/tunnel/my-service/files/a%2Fb?q=a%26b&x=1&x=2&flag").await;
    assert_eq!(
        (req.raw_path.as_deref(), req.raw_query.as_deref()),
        (Some("files/a%2Fb"), Some("q=a%26b&x=1&x=2&flag"))
    );
}

#[tokio::test]
async fn the_raw_path_is_right_when_the_router_is_nested() {
    let req = tunneled_target_nested("/outer", "/tunnel/my-service/files/a%2Fb?q=1").await;
    assert_eq!(
        (req.raw_path.as_deref(), req.raw_query.as_deref()),
        (Some("files/a%2Fb"), Some("q=1"))
    );
}

#[tokio::test]
async fn an_encoded_dot_dot_slash_stays_encoded_in_the_raw_path() {
    let req = tunneled_target("/tunnel/my-service/..%2F..%2Fsecret").await;
    assert_eq!(req.raw_path.as_deref(), Some("..%2F..%2Fsecret"));
}

#[tokio::test]
async fn a_request_without_a_path_has_an_empty_raw_path() {
    let req = tunneled_target("/tunnel/my-service?a=1").await;
    assert_eq!(
        (req.raw_path.as_deref(), req.raw_query.as_deref()),
        (Some(""), Some("a=1"))
    );
}

#[tokio::test]
async fn an_empty_query_is_sent_as_no_raw_query() {
    let req = tunneled_target("/tunnel/my-service/x?").await;
    assert_eq!(
        (req.raw_path.as_deref(), req.raw_query.as_deref()),
        (Some("x"), None)
    );
}

#[tokio::test]
async fn the_decoded_path_and_query_are_still_sent_for_old_clients() {
    let req = tunneled_target("/tunnel/my-service/files/a%20b?q=1").await;
    assert_eq!(req.path, "files/a b");
    assert_eq!(req.query.get("q").map(String::as_str), Some("1"));
}

// --- headers verbatim ---

fn pair(name: &str, value: &[u8]) -> protocol::HeaderPair {
    protocol::HeaderPair::new(name, value)
}

fn blank_response(status: u16) -> TunnelResponse {
    TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abc".to_string(),
        status,
        headers: HashMap::new(),
        body: None,
        body_encoding: None,
        header_pairs: None,
    }
}

#[tokio::test]
async fn request_headers_are_sent_as_pairs_with_repeats_and_raw_bytes() {
    let req = tunneled_raw_nested(
        "",
        b"POST /tunnel/my-service/x HTTP/1.1\r\nHost: localhost\r\nCookie: a=1\r\n\
          X-Multi: one\r\nCookie: b=2\r\nX-Multi: two\r\nX-Bytes: Jos\xe9\r\n\
          Connection: keep-alive\r\nContent-Length: 0\r\n\r\n",
    )
    .await;

    assert_eq!(
        req.header_pairs,
        Some(vec![
            pair("cookie", b"a=1"),
            pair("cookie", b"b=2"),
            pair("x-multi", b"one"),
            pair("x-multi", b"two"),
            pair("x-bytes", b"Jos\xe9"),
            pair("content-length", b"0"),
        ])
    );
}

#[tokio::test]
async fn an_empty_response_pair_list_writes_no_header_from_the_map() {
    let resp = TunnelResponse {
        headers: HashMap::from([
            ("keep-alive".to_string(), "timeout=5".to_string()),
            ("x-map".to_string(), "from-the-map".to_string()),
        ]),
        header_pairs: Some(vec![]),
        ..blank_response(200)
    };

    let axum_resp = tunnel_response_to_axum(resp);

    let names: Vec<&str> = axum_resp.headers().keys().map(|k| k.as_str()).collect();
    assert_eq!(names, Vec::<&str>::new());
}

#[tokio::test]
async fn response_header_pairs_are_written_with_repeats_and_raw_bytes() {
    let resp = TunnelResponse {
        headers: HashMap::from([("set-cookie".to_string(), "from-the-map".to_string())]),
        header_pairs: Some(vec![
            pair("set-cookie", b"a=1"),
            pair("x-bytes", b"Jos\xe9"),
            pair("set-cookie", b"b=2"),
        ]),
        ..blank_response(200)
    };

    let axum_resp = tunnel_response_to_axum(resp);

    let cookies: Vec<&[u8]> = axum_resp
        .headers()
        .get_all("set-cookie")
        .iter()
        .map(HeaderValue::as_bytes)
        .collect();
    assert_eq!(cookies, [b"a=1".as_slice(), b"b=2"]);
    assert_eq!(
        axum_resp
            .headers()
            .get("x-bytes")
            .map(HeaderValue::as_bytes),
        Some(b"Jos\xe9".as_slice())
    );
}

// --- response framing ---

/// Sends `<method> /tunnel/my-service/x` over a plain TCP socket, answers it with `response` (a
/// response message without type and request id), and returns what the caller reads until the
/// server closes the connection: the status ("" when it answered nothing), the `Content-Length`
/// values, and everything after the head.
async fn framing_of(method: &str, mut response: serde_json::Value) -> Framing {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    let addr = serve(Duration::from_secs(10)).await;
    let mut ws = authed_client(addr).await;
    let mut caller = tokio::net::TcpStream::connect(addr).await.unwrap();
    let request =
        format!("{method} /tunnel/my-service/x HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
    caller.write_all(request.as_bytes()).await.unwrap();
    let Some(Ok(ClientMessage::Text(text))) = ws.next().await else {
        panic!("no request reached the client");
    };
    response["type"] = "response".into();
    response["request_id"] = protocol::request_id_of(&text).unwrap().to_string().into();
    ws.send(ClientMessage::text(response.to_string()))
        .await
        .unwrap();

    let mut raw = String::new();
    caller.read_to_string(&mut raw).await.unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or_default();
    assert!(!head.contains("transfer-encoding"), "{head}");
    let status = head.split_whitespace().nth(1).unwrap_or_default();
    let lengths: Vec<&str> = head
        .lines()
        .filter_map(|line| line.strip_prefix("content-length: "))
        .collect();
    framing(status, &lengths, body)
}

type Framing = (String, Vec<String>, String);

fn framing(status: &str, lengths: &[&str], body: &str) -> Framing {
    (
        status.to_string(),
        lengths.iter().map(|l| l.to_string()).collect(),
        body.to_string(),
    )
}

#[tokio::test]
async fn a_response_content_length_longer_than_the_body_is_replaced() {
    let got = framing_of(
        "GET",
        serde_json::json!({"status": 200, "headers": {}, "body": "ok",
            "header_pairs": [["Content-Length", "99"]]}),
    )
    .await;
    assert_eq!(got, framing("200", &["2"], "ok"));
}

#[tokio::test]
async fn a_response_content_length_shorter_than_the_body_is_replaced() {
    let got = framing_of(
        "GET",
        serde_json::json!({"status": 200, "headers": {}, "body": "ok",
            "header_pairs": [["content-length", "1"]]}),
    )
    .await;
    assert_eq!(got, framing("200", &["2"], "ok"));
}

#[tokio::test]
async fn a_wrong_response_content_length_in_the_map_is_replaced() {
    let got = framing_of(
        "GET",
        serde_json::json!({"status": 200, "headers": {"content-length": "99"}, "body": "ok"}),
    )
    .await;
    assert_eq!(got, framing("200", &["2"], "ok"));
}

#[tokio::test]
async fn conflicting_response_content_lengths_are_replaced() {
    let got = framing_of(
        "GET",
        serde_json::json!({"status": 200, "headers": {}, "body": "ok",
            "header_pairs": [["content-length", "2"], ["content-length", "99"]]}),
    )
    .await;
    assert_eq!(got, framing("200", &["2"], "ok"));
}

#[tokio::test]
async fn a_transfer_encoding_from_the_client_is_left_out() {
    let in_pairs = framing_of(
        "GET",
        serde_json::json!({"status": 200, "headers": {}, "body": "ok",
            "header_pairs": [["Transfer-Encoding", "chunked"], ["Content-Length", "2"]]}),
    )
    .await;
    assert_eq!(in_pairs, framing("200", &["2"], "ok"));
}

/// What a 0.6.0 client, which sends no pairs, relays of a chunked response.
#[tokio::test]
async fn a_transfer_encoding_in_the_map_is_left_out() {
    let got = framing_of(
        "GET",
        serde_json::json!({"status": 200, "headers": {"transfer-encoding": "chunked"},
            "body": "ok"}),
    )
    .await;
    assert_eq!(got, framing("200", &["2"], "ok"));
}

#[tokio::test]
async fn a_response_content_length_that_matches_the_body_goes_through() {
    let got = framing_of(
        "GET",
        serde_json::json!({"status": 200, "headers": {}, "body": "ok",
            "header_pairs": [["content-length", "2"]]}),
    )
    .await;
    assert_eq!(got, framing("200", &["2"], "ok"));
}

#[tokio::test]
async fn a_head_response_keeps_the_local_services_content_length() {
    let got = framing_of(
        "HEAD",
        serde_json::json!({"status": 200, "headers": {},
            "header_pairs": [["content-length", "52341"]]}),
    )
    .await;
    assert_eq!(got, framing("200", &["52341"], ""));
}

/// axum sets `0` on a HEAD response that has no `Content-Length` and no body.
#[tokio::test]
async fn conflicting_content_lengths_are_left_out_of_a_head_response() {
    let got = framing_of(
        "HEAD",
        serde_json::json!({"status": 200, "headers": {},
            "header_pairs": [["content-length", "5"], ["content-length", "99"]]}),
    )
    .await;
    assert_eq!(got, framing("200", &[], ""));
}

#[tokio::test]
async fn a_content_length_that_is_no_number_is_left_out_of_a_head_response() {
    let got = framing_of(
        "HEAD",
        serde_json::json!({"status": 200, "headers": {},
            "header_pairs": [["content-length", "5x"]]}),
    )
    .await;
    assert_eq!(got, framing("200", &[], ""));
}

#[tokio::test]
async fn a_head_response_without_a_content_length_gets_none() {
    let got = framing_of("HEAD", serde_json::json!({"status": 200, "headers": {}})).await;
    assert_eq!(got, framing("200", &[], ""));
}

#[tokio::test]
async fn a_304_without_a_content_length_gets_none() {
    let response = serde_json::json!({"status": 304, "headers": {}});
    let to_get = framing_of("GET", response.clone()).await;
    let to_head = framing_of("HEAD", response).await;
    assert_eq!(
        (to_get, to_head),
        (framing("304", &[], ""), framing("304", &[], ""))
    );
}

/// The tunnel's own errors have a body, whose length a HEAD gets as a GET would.
#[tokio::test]
async fn an_error_response_to_a_head_keeps_its_bodys_length() {
    let got = framing_of(
        "HEAD",
        serde_json::json!({"status": 502, "headers": {}, "body": "error"}),
    )
    .await;
    assert_eq!(got, framing("502", &["5"], ""));
}

/// hyper leaves a 304's `Content-Length` out over HTTP/1, so this asks the adapter alone.
#[test]
fn a_304_keeps_the_local_services_content_length() {
    let resp = tunnel_response_to_axum(TunnelResponse {
        header_pairs: Some(vec![pair("content-length", b"52341")]),
        ..blank_response(304)
    });
    assert!(content_length_fits(&resp, false));
}

/// Over HTTP/2 nothing removes the `content-length: 0` axum writes for a body it knows is empty.
#[test]
fn a_304_without_a_content_length_has_a_body_of_unknown_length() {
    let response = framed_response(blank_response(304), false);
    assert_eq!(response.body().size_hint().exact(), None);
}

/// A 304 has no body; one from the client is not written, whatever length it claims.
#[tokio::test]
async fn a_304_with_a_body_and_a_wrong_content_length_is_answered_without_the_body() {
    let got = framing_of(
        "GET",
        serde_json::json!({"status": 304, "headers": {}, "body": "ok",
            "header_pairs": [["content-length", "99"]]}),
    )
    .await;
    assert_eq!(got, framing("304", &["2"], ""));
}

#[tokio::test]
async fn an_invalid_status_from_the_client_is_a_502() {
    let (logs, _guard) = capture::start();
    let axum_resp = tunnel_response_to_axum(blank_response(1000));
    assert_eq!(axum_resp.status(), StatusCode::BAD_GATEWAY);
    let event = logs.find("invalid response status; responding 502");
    assert_eq!(
        (event.level, event.field("req"), event.field("status")),
        (tracing::Level::WARN, Some("abc"), Some("1000"))
    );
}

#[tokio::test]
async fn non_utf8_request_body_is_sent_as_base64() {
    let req = tunneled_request(vec![0xff, 0xfe, 0x00]).await;
    assert_eq!(req.body.as_deref(), Some("//4A"));
    assert_eq!(req.body_encoding.as_deref(), Some("base64"));
}

#[tokio::test]
async fn utf8_request_body_is_sent_as_text() {
    let req = tunneled_request("héllo".as_bytes().to_vec()).await;
    assert_eq!(req.body.as_deref(), Some("héllo"));
    assert_eq!(req.body_encoding, None);
}

#[tokio::test]
async fn request_content_length_is_not_forwarded() {
    let req = tunneled_request(vec![0xff, 0xfe, 0x00]).await;
    assert!(
        !req.headers.contains_key("content-length"),
        "{:?}",
        req.headers
    );
}
