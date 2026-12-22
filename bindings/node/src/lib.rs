#![deny(clippy::all)]

use std::collections::HashMap;
use std::time::Duration;

use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive::napi;

#[napi(object)]
pub struct ServerConfig {
    pub secret: String,
    pub timeout_ms: Option<u32>,
    pub max_body_size: Option<u32>,
    /// How long a connected client may send nothing (not even a WebSocket ping) before it is
    /// treated as gone. Default 90000.
    pub client_idle_timeout_ms: Option<u32>,
}

#[napi]
pub struct OutpunchServer {
    inner: outpunch::server::OutpunchServer,
}

#[napi]
impl OutpunchServer {
    #[napi(constructor)]
    pub fn new(config: ServerConfig) -> Self {
        let defaults = outpunch::server::ServerConfig::default();
        let millis = |ms: u32| Duration::from_millis(ms as u64);
        let inner = outpunch::server::OutpunchServer::new(outpunch::server::ServerConfig {
            secret: config.secret,
            timeout: config.timeout_ms.map_or(defaults.timeout, millis),
            max_body_size: config
                .max_body_size
                .map_or(defaults.max_body_size, |size| size as usize),
            client_idle_timeout: config
                .client_idle_timeout_ms
                .map_or(defaults.client_idle_timeout, millis),
            ..defaults
        });
        Self { inner }
    }

    #[napi]
    pub fn create_connection(&self) -> OutpunchConnection {
        OutpunchConnection {
            inner: self.inner.create_connection(),
        }
    }

    /// False only for a request message whose caller has already been answered.
    #[napi]
    pub fn is_pending(&self, msg: String) -> bool {
        self.inner.is_pending(&msg)
    }

    #[napi]
    pub async fn handle_request(&self, request: IncomingRequest) -> Result<TunnelResponse> {
        let incoming = outpunch::protocol::IncomingRequest {
            service: request.service,
            method: request.method,
            path: request.path,
            query: request.query.unwrap_or_default(),
            headers: request.headers.unwrap_or_default(),
            body: request.body,
            body_encoding: request.body_encoding,
            raw_path: request.raw_path,
            raw_query: request.raw_query,
            header_pairs: request.header_pairs.map(|pairs| {
                pairs
                    .into_iter()
                    .map(|pair| outpunch::protocol::HeaderPair::new(pair.name, pair.value.to_vec()))
                    .collect()
            }),
        };
        let resp = self.inner.handle_request(incoming).await;
        Ok(TunnelResponse {
            status: resp.status,
            headers: resp.headers,
            header_pairs: resp.header_pairs.map(|pairs| {
                pairs
                    .into_iter()
                    .map(|pair| HeaderPair {
                        name: pair.name,
                        value: pair.value.into(),
                    })
                    .collect()
            }),
            body: resp.body,
            body_encoding: resp.body_encoding,
            request_id: resp.request_id,
        })
    }
}

/// One header line: its name as given and the bytes of its value.
#[napi(object)]
pub struct HeaderPair {
    pub name: String,
    pub value: Buffer,
}

#[napi(object)]
pub struct IncomingRequest {
    pub service: String,
    pub method: String,
    pub path: String,
    pub query: Option<HashMap<String, String>>,
    pub headers: Option<HashMap<String, String>>,
    pub body: Option<String>,
    /// `"base64"` when `body` is base64 of bytes that are not UTF-8.
    pub body_encoding: Option<String>,
    /// The path after the service as the caller sent it, percent-encoding intact, no leading slash.
    pub raw_path: Option<String>,
    /// The query string after `?` as the caller sent it; absent when there is none or it is empty.
    pub raw_query: Option<String>,
    /// Every request header as received (`req.rawHeaders`): repeats, order and name case kept.
    pub header_pairs: Option<Vec<HeaderPair>>,
}

#[napi(object)]
pub struct TunnelResponse {
    pub request_id: String,
    pub status: u16,
    /// One value per name; for clients that predate `headerPairs`.
    pub headers: HashMap<String, String>,
    /// Every response header, repeats kept; absent from clients that predate them (and on error
    /// responses), and then `headers` is what to write.
    pub header_pairs: Option<Vec<HeaderPair>>,
    pub body: Option<String>,
    pub body_encoding: Option<String>,
}

#[napi]
pub struct OutpunchConnection {
    inner: outpunch::server::Connection,
}

#[napi]
impl OutpunchConnection {
    #[napi]
    pub async fn push_message(&self, text: String) -> Result<()> {
        self.inner.push_message(text).await;
        Ok(())
    }

    #[napi(ts_args_type = "callback: (err: null, msg: string) => void")]
    pub fn on_message(&self, callback: ThreadsafeFunction<String>) -> Result<()> {
        self.inner.on_message(move |msg| {
            callback.call(Ok(msg), ThreadsafeFunctionCallMode::NonBlocking);
        });
        Ok(())
    }

    #[napi]
    pub fn close(&self) {
        self.inner.close();
    }

    /// Record that the client is alive; call it for every WebSocket ping frame.
    #[napi]
    pub fn heartbeat(&self) {
        self.inner.heartbeat();
    }

    #[napi]
    pub async fn run(&self) -> Result<()> {
        self.inner.run().await;
        Ok(())
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
