use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};

/// What the adapter passes to the core. No request_id — the core generates that.
#[derive(Debug, Clone)]
pub struct IncomingRequest {
    pub service: String,
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Option<String>,
    /// `Some("base64")` when `body` is base64 of bytes that are not UTF-8; see [`encode_body`].
    pub body_encoding: Option<String>,
    /// The path after the service as the caller sent it, percent-encoding intact, no leading
    /// slash; see [`TunnelRequest::raw_path`].
    pub raw_path: Option<String>,
    /// The query string after `?` as the caller sent it; `None` when there is none or it is empty.
    pub raw_query: Option<String>,
    /// Every request header as the framework gave it: repeats, order and name case kept. The
    /// core drops the ones a proxy must not forward; see [`build_tunnel_request`]. `None` sends
    /// no pairs, so clients use `headers`.
    pub header_pairs: Option<Vec<HeaderPair>>,
}

/// One header line: its name as the framework gave it and the bytes of its value.
///
/// On the wire a JSON array: `[name, value]` when the value is UTF-8, otherwise
/// `[name, base64 of the value, "base64"]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderPair {
    pub name: String,
    pub value: Vec<u8>,
}

impl HeaderPair {
    pub fn new(name: impl Into<String>, value: impl Into<Vec<u8>>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

impl Serialize for HeaderPair {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match std::str::from_utf8(&self.value) {
            Ok(text) => (&self.name, text).serialize(serializer),
            Err(_) => (&self.name, BASE64.encode(&self.value), "base64").serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for HeaderPair {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let items: Vec<String> = Deserialize::deserialize(deserializer)?;
        match <[String; 2]>::try_from(items) {
            Ok([name, value]) => Ok(Self::new(name, value)),
            Err(items) => match <[String; 3]>::try_from(items) {
                Ok([name, value, encoding]) if encoding == "base64" => BASE64
                    .decode(&value)
                    .map(|bytes| Self::new(name, bytes))
                    .map_err(|e| D::Error::custom(format!("header value not base64: {e}"))),
                Ok([_, _, encoding]) => Err(D::Error::custom(format!(
                    "unknown header value encoding: {encoding}"
                ))),
                Err(items) => Err(D::Error::invalid_length(
                    items.len(),
                    &"[name, value] or [name, value, \"base64\"]",
                )),
            },
        }
    }
}

/// Wire protocol: request sent from server to client over WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TunnelRequest {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub request_id: String,
    pub service: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub query: HashMap<String, String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    /// `Some("base64")` when `body` is base64; left out of the JSON when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_encoding: Option<String>,
    /// The path after the service exactly as the caller sent it (percent-encoding intact, no
    /// leading slash). Clients that have it forward it instead of `path`; left out of the JSON
    /// when `None` (servers that predate it), and then clients use `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_path: Option<String>,
    /// The query string after `?` exactly as the caller sent it; `None` when there is none or
    /// it is empty. Used with `raw_path` instead of `query`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_query: Option<String>,
    /// The request headers, in order, repeats kept, less the ones [`build_tunnel_request`] drops
    /// (`Host` and the hop-by-hop ones). Clients that have them forward these instead of
    /// `headers`, even when the list is empty; left out of the JSON when `None` (servers that
    /// predate them), and then clients use `headers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_pairs: Option<Vec<HeaderPair>>,
}

/// Wire protocol: response sent from client to server over WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TunnelResponse {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub request_id: String,
    pub status: u16,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub body_encoding: Option<String>,
    /// The local service's response headers, in order, repeats kept. Adapters write these
    /// instead of `headers`, even when the list is empty; left out of the JSON when `None`
    /// (clients that predate them, and error responses), and then adapters write `headers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_pairs: Option<Vec<HeaderPair>>,
}

/// Largest message, in bytes, a server adapter accepts from a client that has not authenticated
/// yet; a larger one closes the connection. The only message expected then is the auth message,
/// `{"type":"auth","token":…,"service":…}`, about 60 bytes plus the token and the service name:
/// 8 KiB leaves room for a token of several KiB, far below the tens of MiB a WebSocket library
/// accepts by default. Authenticated clients get the library's own limits.
pub const MAX_AUTH_MESSAGE_SIZE: usize = 8 * 1024;

/// Wire protocol: auth message sent from client to server.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct AuthMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub token: String,
    pub service: String,
}

/// Prints every field but the token.
impl std::fmt::Debug for AuthMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthMessage")
            .field("msg_type", &self.msg_type)
            .field("token", &"<redacted>")
            .field("service", &self.service)
            .finish()
    }
}

/// Wire protocol: auth success response from server to client.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuthOk {
    #[serde(rename = "type")]
    pub msg_type: String,
}

/// Wire protocol: auth failure response from server to client.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuthError {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub message: String,
}

/// Parsed message from the WebSocket.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Auth(AuthMessage),
    AuthOk(AuthOk),
    AuthError(AuthError),
    Request(TunnelRequest),
    Response(TunnelResponse),
}

/// Parse a raw JSON string into a Message.
pub fn parse_message(raw: &str) -> Result<Message, String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid JSON: {e}"))?;

    let msg_type = value
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or("missing 'type' field")?;

    match msg_type {
        "auth" => {
            let msg: AuthMessage =
                serde_json::from_value(value).map_err(|e| format!("invalid auth message: {e}"))?;
            Ok(Message::Auth(msg))
        }
        "auth_ok" => {
            let msg: AuthOk = serde_json::from_value(value)
                .map_err(|e| format!("invalid auth_ok message: {e}"))?;
            Ok(Message::AuthOk(msg))
        }
        "auth_error" => {
            let msg: AuthError = serde_json::from_value(value)
                .map_err(|e| format!("invalid auth_error message: {e}"))?;
            Ok(Message::AuthError(msg))
        }
        "request" => {
            let msg: TunnelRequest = serde_json::from_value(value)
                .map_err(|e| format!("invalid request message: {e}"))?;
            Ok(Message::Request(msg))
        }
        "response" => {
            let msg: TunnelResponse = serde_json::from_value(value)
                .map_err(|e| format!("invalid response message: {e}"))?;
            Ok(Message::Response(msg))
        }
        other => Err(format!("unknown message type: {other}")),
    }
}

/// The first 8 characters of a request id, as logged (docs/logging.md, `req`).
pub fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// The `request_id` of a `request` message, without copying its other fields; `None` for
/// any other message or unparsable JSON.
pub fn request_id_of(raw: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(rename = "type")]
        msg_type: String,
        request_id: Option<String>,
    }
    let envelope: Envelope = serde_json::from_str(raw).ok()?;
    if envelope.msg_type == "request" {
        envelope.request_id
    } else {
        None
    }
}

/// Serialize a TunnelRequest to JSON string.
pub fn serialize_request(req: &TunnelRequest) -> String {
    serde_json::to_string(req).expect("TunnelRequest serialization should never fail")
}

/// Serialize a TunnelResponse to JSON string.
pub fn serialize_response(resp: &TunnelResponse) -> String {
    serde_json::to_string(resp).expect("TunnelResponse serialization should never fail")
}

/// Build a TunnelRequest from an IncomingRequest, generating a request_id.
/// The request headers go as given, less [`without_hop_by_hop`] and `Host`: the client's HTTP
/// library sets `Host` from `forward_to`.
pub fn build_tunnel_request(incoming: &IncomingRequest) -> TunnelRequest {
    TunnelRequest {
        msg_type: "request".to_string(),
        request_id: uuid::Uuid::new_v4().to_string(),
        service: incoming.service.clone(),
        method: incoming.method.clone(),
        path: incoming.path.clone(),
        query: incoming.query.clone(),
        headers: incoming.headers.clone(),
        body: incoming.body.clone(),
        body_encoding: incoming.body_encoding.clone(),
        raw_path: incoming.raw_path.clone(),
        raw_query: incoming.raw_query.clone(),
        header_pairs: incoming.header_pairs.as_deref().map(|pairs| {
            without_hop_by_hop(pairs)
                .into_iter()
                .filter(|pair| !pair.name.eq_ignore_ascii_case("host"))
                .collect()
        }),
    }
}

const HOP_BY_HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// `pairs` without the headers a proxy must not forward: the hop-by-hop ones (`Connection`,
/// `Keep-Alive`, `Proxy-Connection`, `Proxy-Authenticate`, `Proxy-Authorization`, `TE`, `Trailer`,
/// `Transfer-Encoding`, `Upgrade`, and every header named in a `Connection` header), and
/// `Content-Length` when there is a `Transfer-Encoding`. Names compare without case; everything
/// else is kept as it is, in order.
pub fn without_hop_by_hop(pairs: &[HeaderPair]) -> Vec<HeaderPair> {
    let named = |name: &str| pairs.iter().any(|p| p.name.eq_ignore_ascii_case(name));
    let in_connection: Vec<String> = pairs
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case("connection"))
        .flat_map(|p| p.value.split(|&b| b == b','))
        .map(|option| String::from_utf8_lossy(option).trim().to_ascii_lowercase())
        .collect();
    let chunked = named("transfer-encoding");
    pairs
        .iter()
        .filter(|p| {
            let name = p.name.to_ascii_lowercase();
            !HOP_BY_HOP.contains(&name.as_str())
                && !in_connection.contains(&name)
                && !(chunked && name == "content-length")
        })
        .cloned()
        .collect()
}

/// `response` with its pairs and its map less the headers [`without_hop_by_hop`] drops. A client
/// that sends pairs has left them out of those; one that sends only the map has not.
pub(crate) fn response_without_hop_by_hop(mut response: TunnelResponse) -> TunnelResponse {
    response.header_pairs = response.header_pairs.as_deref().map(without_hop_by_hop);
    let map: Vec<HeaderPair> = response
        .headers
        .iter()
        .map(|(name, value)| HeaderPair::new(name, value.as_str()))
        .collect();
    let kept = without_hop_by_hop(&map);
    response
        .headers
        .retain(|name, _| kept.iter().any(|pair| pair.name == *name));
    response
}

/// A request body as it goes on the wire: `(body, body_encoding)`. No body when `bytes` is
/// empty; the text itself when it is UTF-8, so clients that predate `body_encoding` still
/// read it; otherwise base64 with encoding `"base64"`.
pub fn encode_body(bytes: &[u8]) -> (Option<String>, Option<String>) {
    if bytes.is_empty() {
        return (None, None);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => (Some(text.to_string()), None),
        Err(_) => (Some(BASE64.encode(bytes)), Some("base64".to_string())),
    }
}

/// The bytes of a wire body: base64-decoded when `encoding` is `"base64"`; the raw text when
/// it is anything else or the base64 does not decode.
pub fn decode_body(body: &str, encoding: Option<&str>) -> Vec<u8> {
    match encoding {
        Some("base64") => BASE64
            .decode(body)
            .unwrap_or_else(|_| body.as_bytes().to_vec()),
        _ => body.as_bytes().to_vec(),
    }
}

/// Build an error TunnelResponse.
pub fn error_response(request_id: &str, status: u16, message: &str) -> TunnelResponse {
    TunnelResponse {
        msg_type: "response".to_string(),
        request_id: request_id.to_string(),
        status,
        headers: HashMap::from([("Content-Type".to_string(), "application/json".to_string())]),
        body: Some(serde_json::json!({ "error": message }).to_string()),
        body_encoding: None,
        header_pairs: None,
    }
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
