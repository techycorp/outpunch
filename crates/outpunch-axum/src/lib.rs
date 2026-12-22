use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, HttpBody};
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::header::CONTENT_LENGTH;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use futures_util::{SinkExt, StreamExt, stream};
use outpunch::protocol::{self, IncomingRequest};
use outpunch::server::OutpunchServer;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

/// Build an axum Router with outpunch tunnel routes.
pub fn router(server: OutpunchServer) -> Router {
    let state = Arc::new(server);

    Router::new()
        .route("/ws", get(ws_handler))
        .route("/tunnel/{service}/{*path}", any(tunnel_handler))
        .route("/tunnel/{service}", any(tunnel_handler_no_path))
        .with_state(state)
}

async fn tunnel_handler(
    State(server): State<Arc<OutpunchServer>>,
    Path((service, path)): Path<(String, String)>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    handle_tunnel(server, service, path, method, uri, headers, body).await
}

async fn tunnel_handler_no_path(
    State(server): State<Arc<OutpunchServer>>,
    Path(service): Path<String>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    handle_tunnel(server, service, String::new(), method, uri, headers, body).await
}

/// `uri`'s path after `/tunnel/<service>/`, percent-encoding intact. Inside a nested router,
/// axum strips the nest prefix from `uri`, so it still starts with `/tunnel`.
fn raw_path(uri: &Uri) -> String {
    uri.path().splitn(4, '/').nth(3).unwrap_or("").to_string()
}

async fn handle_tunnel(
    server: Arc<OutpunchServer>,
    service: String,
    path: String,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let raw_query = uri.query().filter(|q| !q.is_empty()).map(str::to_string);
    let limit = server.max_body_size();
    let mut body_bytes = Vec::new();
    let mut chunks = body.into_data_stream();
    while let Some(chunk) = chunks.next().await {
        let Ok(chunk) = chunk else {
            return (StatusCode::BAD_REQUEST, "could not read request body").into_response();
        };
        if body_bytes.len() + chunk.len() > limit {
            info!(service = %service, limit, "request body too large");
            return (StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response();
        }
        body_bytes.extend_from_slice(&chunk);
    }

    let (body, body_encoding) = protocol::encode_body(&body_bytes);

    let query = parse_query(raw_query.as_deref());

    let incoming = IncomingRequest {
        service,
        method: method.to_string(),
        path,
        query,
        headers: extract_headers(&headers),
        body,
        body_encoding,
        raw_path: Some(raw_path(&uri)),
        raw_query,
        header_pairs: Some(header_pairs(&headers)),
    };

    let resp = server.handle_request(incoming).await;
    framed_response(resp, method == Method::HEAD)
}

/// The response to write, framed right whatever `Content-Length` the client sent; `head` when it
/// answers a HEAD.
fn framed_response(resp: protocol::TunnelResponse, head: bool) -> Response {
    let mut response = tunnel_response_to_axum(resp);
    if !content_length_fits(&response, head) {
        response.headers_mut().remove(CONTENT_LENGTH);
        // From an empty body axum would write `content-length: 0`, which tells the caller a GET's
        // body is empty; from one of unknown length it writes none.
        let no_body = head || response.status() == StatusCode::NOT_MODIFIED;
        if no_body && response.body().is_end_stream() {
            *response.body_mut() =
                Body::from_stream(stream::empty::<Result<Vec<u8>, Infallible>>());
        }
    }
    response
}

/// Whether the response has one `Content-Length`, which is its body's length or, on an answer to
/// a HEAD or a 304, which have no body, any number.
fn content_length_fits(response: &Response, head: bool) -> bool {
    let mut values = response.headers().get_all(CONTENT_LENGTH).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return false;
    };
    let value = value.as_bytes();
    let body_len = response.body().size_hint().lower();
    let no_body = head || (response.status() == StatusCode::NOT_MODIFIED && body_len == 0);
    value == body_len.to_string().as_bytes()
        || (no_body && !value.is_empty() && value.iter().all(u8::is_ascii_digit))
}

async fn ws_handler(State(server): State<Arc<OutpunchServer>>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| handle_ws(server, socket))
}

/// Bridge a WebSocket to the core's Connection interface.
async fn handle_ws(server: Arc<OutpunchServer>, socket: WebSocket) {
    let (mut ws_sink, mut ws_stream) = socket.split();

    let connection = server.create_connection();

    // Outgoing: core → WS sink (via channel bridged from on_message callback)
    let (msg_tx, mut msg_rx) = mpsc::unbounded_channel::<String>();
    connection.on_message(move |msg| {
        let _ = msg_tx.send(msg);
    });

    // Skips requests whose caller has already been answered (F5). A write that takes longer
    // than the request timeout closes the connection (F7).
    let server_for_write = server.clone();
    let conn_for_write = connection.clone();
    let mut write_handle = tokio::spawn(async move {
        let write_timeout = server_for_write.request_timeout();
        while let Some(msg) = msg_rx.recv().await {
            if !server_for_write.is_pending(&msg) {
                if let Some(id) = protocol::request_id_of(&msg) {
                    debug!(
                        req = %protocol::short_id(&id),
                        "dropped request whose caller was already answered"
                    );
                }
                continue;
            }
            let written =
                tokio::time::timeout(write_timeout, ws_sink.send(WsMessage::text(msg))).await;
            match written {
                Ok(Ok(())) => continue,
                Ok(Err(e)) => {
                    let error = e.to_string();
                    debug!(
                        conn = conn_for_write.id(),
                        error = error.as_str(),
                        "socket write failed"
                    )
                }
                Err(_) => warn!(
                    conn = conn_for_write.id(),
                    service = %conn_for_write.service().unwrap_or_else(|| "-".into()),
                    wait_s = write_timeout.as_secs(),
                    "client stopped reading; closing connection"
                ),
            }
            conn_for_write.close();
            break;
        }
    });

    // Incoming: WS stream → connection.push_message. The core takes the first text message as the
    // auth message, so until one arrives the peer is unauthenticated and a data message over
    // MAX_AUTH_MESSAGE_SIZE closes the connection. axum's WebSocket cannot change its size limits
    // after the upgrade, so the message has already been read in full by then (up to axum's
    // max_message_size); this keeps it out of the core and ends the connection at once.
    let conn_for_read = connection.clone();
    let read_handle = tokio::spawn(async move {
        let mut before_auth = true;
        while let Some(Ok(msg)) = ws_stream.next().await {
            let size = match &msg {
                WsMessage::Text(text) => text.len(),
                WsMessage::Binary(data) => data.len(),
                _ => 0,
            };
            if before_auth && size > protocol::MAX_AUTH_MESSAGE_SIZE {
                warn!(
                    conn = conn_for_read.id(),
                    reason = %"too_large",
                    size,
                    limit = protocol::MAX_AUTH_MESSAGE_SIZE,
                    "auth rejected"
                );
                break;
            }
            match msg {
                WsMessage::Text(text) => {
                    before_auth = false;
                    conn_for_read.push_message(text.to_string()).await;
                }
                WsMessage::Close(_) => break,
                // A client ping (answered by the WebSocket library) counts as a sign of life.
                // Tested: lib_tests.rs::pinging_client_stays_registered
                WsMessage::Ping(_) | WsMessage::Pong(_) => conn_for_read.heartbeat(),
                _ => {}
            }
        }
        conn_for_read.close();
    });

    // Core handles the connection lifecycle.
    connection.run().await;

    // Give the write task time to flush remaining messages, then stop it: a peer that never
    // reads would otherwise keep the task and the socket alive (F6).
    if tokio::time::timeout(Duration::from_millis(100), &mut write_handle)
        .await
        .is_err()
    {
        write_handle.abort();
    }
    read_handle.abort();
}

fn parse_query(raw: Option<&str>) -> HashMap<String, String> {
    let Some(qs) = raw else {
        return HashMap::new();
    };

    qs.split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

fn extract_headers(headers: &HeaderMap) -> HashMap<String, String> {
    // content-length: the tunnel client sets it from the body it forwards.
    let skip = [
        "host",
        "connection",
        "upgrade",
        "transfer-encoding",
        "content-length",
    ];

    headers
        .iter()
        .filter(|(name, _)| !skip.contains(&name.as_str()))
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|v| (name.to_string(), v.to_string()))
        })
        .collect()
}

/// Every header as hyper parsed it: each value of a repeated name (grouped by name, in order
/// of the name's first line), names lowercase, values as bytes. The core drops hop-by-hop ones.
fn header_pairs(headers: &HeaderMap) -> Vec<protocol::HeaderPair> {
    headers
        .iter()
        .map(|(name, value)| protocol::HeaderPair::new(name.as_str(), value.as_bytes()))
        .collect()
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

fn tunnel_response_to_axum(resp: outpunch::protocol::TunnelResponse) -> Response {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;

    let req = protocol::short_id(&resp.request_id);
    let Ok(status) = StatusCode::from_u16(resp.status) else {
        warn!(req = %req, status = resp.status, "invalid response status; responding 502");
        return bad_gateway();
    };

    let body_bytes = match (resp.body, resp.body_encoding.as_deref()) {
        (Some(encoded), Some("base64")) => BASE64.decode(&encoded).unwrap_or_else(|_| {
            warn!(req = %req, "response body not valid base64; sent as is");
            encoded.into_bytes()
        }),
        (Some(plain), _) => plain.into_bytes(),
        (None, _) => Vec::new(),
    };

    let mut builder = Response::builder().status(status);

    // `header` appends, so repeated names keep every value.
    match &resp.header_pairs {
        Some(pairs) => {
            for pair in pairs {
                builder = builder.header(pair.name.as_str(), pair.value.as_slice());
            }
        }
        None => {
            for (key, value) in &resp.headers {
                builder = builder.header(key.as_str(), value.as_str());
            }
        }
    }

    builder.body(Body::from(body_bytes)).unwrap_or_else(|_| {
        warn!(req = %req, "invalid response header; responding 502");
        bad_gateway()
    })
}

/// The answer to a response from the client that is not valid HTTP.
fn bad_gateway() -> Response {
    (StatusCode::BAD_GATEWAY, "invalid response from client").into_response()
}
