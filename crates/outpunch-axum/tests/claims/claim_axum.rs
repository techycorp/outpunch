//! Facts about axum's WebSocket support (tungstenite underneath) and the tokio-tungstenite client
//! that the heartbeat relies on (R30, R31 in spec/REQUIREMENTS.md), as nmax claims
//! (docs/testing.md). Each real run serves a reading axum handler on 127.0.0.1 and connects the
//! tokio-tungstenite client to it, on a runtime built for that run. Wrong worlds are canned
//! observations of a library for which the claim is false. None tests our code.
//!
//! Fast tier: cargo test -p outpunch-axum --test claims. Real tier: just real.

use std::future::Future;
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message as AxumMessage, WebSocketUpgrade};
use axum::routing::get;
use futures_util::{SinkExt, Stream, StreamExt};
use nmax::{asserting, stand_in};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as ClientMessage;

/// The text the client sends after its ping, and the text the handler answers it with.
const AFTER: &str = "after";
const ECHO: &str = "echo";

/// A WebSocket subject: the real libraries running one experiment, a canned observation, or
/// unreachable.
pub enum Ws<O> {
    /// Runs the experiment against real axum and tokio-tungstenite on loopback.
    Real(fn() -> O),
    /// What a library for which the claim is false would show.
    Canned(O),
    /// Nothing to connect to: every observation fails.
    Unreachable,
}

impl<O: Clone> Ws<O> {
    /// The probe: runs the experiment, or answers the canned observation.
    fn observe(&self) -> O {
        match self {
            Ws::Real(experiment) => experiment(),
            Ws::Canned(seen) => seen.clone(),
            Ws::Unreachable => panic!("unreachable: no server to connect to"),
        }
    }
}

/// One message, as either side saw it.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Text(String),
    Other(String),
    /// The stream ended or errored, or nothing came within the hang guard.
    Nothing,
}

impl From<AxumMessage> for Seen {
    fn from(msg: AxumMessage) -> Self {
        match msg {
            AxumMessage::Ping(p) => Seen::Ping(p.to_vec()),
            AxumMessage::Pong(p) => Seen::Pong(p.to_vec()),
            AxumMessage::Text(t) => Seen::Text(t.to_string()),
            other => Seen::Other(format!("{other:?}")),
        }
    }
}

impl From<ClientMessage> for Seen {
    fn from(msg: ClientMessage) -> Self {
        match msg {
            ClientMessage::Ping(p) => Seen::Ping(p.to_vec()),
            ClientMessage::Pong(p) => Seen::Pong(p.to_vec()),
            ClientMessage::Text(t) => Seen::Text(t.to_string()),
            other => Seen::Other(format!("{other:?}")),
        }
    }
}

/// A fresh current_thread runtime with real time: the experiments wait on sockets, which paused
/// time would race with its auto-advancing clock.
fn runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a current_thread runtime")
}

/// A hang guard only: every wait below ends on a message the other side sends at once.
async fn guarded<T>(f: impl Future<Output = Option<T>>) -> Option<T> {
    tokio::time::timeout(Duration::from_secs(10), f)
        .await
        .ok()
        .flatten()
}

/// Serves one WebSocket endpoint whose handler reads forever, as the adapter's read task does,
/// reporting each message it sees, and answering the text `AFTER` with the text `ECHO`.
async fn reading_server() -> (String, mpsc::UnboundedReceiver<AxumMessage>) {
    let (seen_tx, seen_rx) = mpsc::unbounded_channel();
    let app = Router::new().route(
        "/ws",
        get(move |ws: WebSocketUpgrade| {
            let seen_tx = seen_tx.clone();
            async move {
                ws.on_upgrade(move |mut socket| async move {
                    while let Some(Ok(msg)) = socket.recv().await {
                        let after = matches!(msg, AxumMessage::Text(ref t) if t.as_str() == AFTER);
                        let _ = seen_tx.send(msg);
                        if after && socket.send(AxumMessage::text(ECHO)).await.is_err() {
                            break;
                        }
                    }
                })
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback listener");
    let addr = listener.local_addr().expect("the listener's address");
    tokio::spawn(async move { axum::serve(listener, app).await });
    (format!("ws://{addr}/ws"), seen_rx)
}

type Client =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Connects the client and sends a ping with payload `p`.
async fn connect_and_ping(url: &str) -> Client {
    let (mut ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .expect("the client connects");
    ws.send(ClientMessage::Ping(b"p".to_vec().into()))
        .await
        .expect("the ping is sent");
    ws
}

/// Sends the text `AFTER`.
async fn send_after(ws: &mut Client) {
    ws.send(ClientMessage::text(AFTER))
        .await
        .expect("the text is sent");
}

/// Collects what `messages` yields until the text `last` (included), or until nothing more comes.
async fn until(mut messages: impl Stream<Item = Seen> + Unpin, last: &str) -> Vec<Seen> {
    let mut seen = Vec::new();
    loop {
        let msg = guarded(messages.next()).await.unwrap_or(Seen::Nothing);
        let done = matches!(msg, Seen::Text(ref t) if t == last) || msg == Seen::Nothing;
        seen.push(msg);
        if done {
            return seen;
        }
    }
}

// C34 -----------------------------------------------------------------------------------------

/// What the handler saw, up to the text sent after the ping.
fn handler_sees_a_ping_then_a_text() -> Vec<Seen> {
    runtime().block_on(async {
        let (url, mut handler) = reading_server().await;
        let mut ws = connect_and_ping(&url).await;
        send_after(&mut ws).await;
        let messages = futures_util::stream::poll_fn(|cx| handler.poll_recv(cx)).map(Seen::from);
        until(messages, AFTER).await
    })
}

nmax::interface! {
    AXUM_PING: Ws<Vec<Seen>>,
    about = "cargo:axum",
    real = || Ok(Ws::Real(handler_sees_a_ping_then_a_text)),
    unreachable = || Ws::Unreachable,
}

/// An axum that answers pings itself without surfacing them: the handler sees only the text.
#[stand_in(AXUM_PING)]
fn ping_swallowed() -> Ws<Vec<Seen>> {
    Ws::Canned(vec![Seen::Text(AFTER.into())])
}

/// The axum adapter's read task relies on this to count a client ping as a sign of life.
// Claim:    axum delivers a client's WebSocket ping frame to the handler as Message::Ping
// Scope:    axum 0.8.8 (this workspace's lock) serving on 127.0.0.1, its handler reading in a loop
//           as the adapter's read task does (tungstenite 0.28.0 underneath, not checked by this
//           version); the tokio-tungstenite 0.29.0 client; the ping's payload isn't relied on
// Relied on by: the adapter's read task (crates/outpunch-axum/src/lib.rs: Ping counts as a
//           heartbeat)
// Fails if: axum answered pings internally without surfacing them; the handler would see only
//           the text frame (ping_swallowed)
// Control:  in the body, outside the claim's assertion: the text sent after the ping reaches the
//           handler, so it was reading
#[nmax::claim(AXUM_PING,
    statement = "axum delivers a client's WebSocket ping frame to the handler as Message::Ping",
    scope = "axum 0.8.8 (this workspace's lock, tungstenite 0.28.0 underneath, not checked by this version) serving on 127.0.0.1, its handler reading in a loop as the adapter's read task does; the tokio-tungstenite 0.29.0 client; the ping's payload isn't relied on",
    version = ">=0.8.8, <0.9",
    control = none,
    fails_if = [ping_swallowed])]
fn axum_must_deliver_client_ping_frames_to_the_handler(axum: &Ws<Vec<Seen>>) {
    let seen = axum.observe();
    assert_eq!(
        seen.last(),
        Some(&Seen::Text(AFTER.into())),
        "the handler never read the text sent after the ping: {seen:?}"
    );
    asserting(|| assert!(matches!(seen.first(), Some(Seen::Ping(_))), "{seen:?}"));
}

// C35 -----------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct QuietHandler {
    /// The client's first message after its ping, while the handler sends nothing and nothing
    /// else is sent.
    first: Seen,
    /// What the client saw after it then sent a text, up to the handler's answer.
    after_text: Vec<Seen>,
}

fn client_pings_a_quiet_handler() -> QuietHandler {
    runtime().block_on(async {
        let (url, _handler) = reading_server().await;
        let mut ws = connect_and_ping(&url).await;
        let first = guarded(async {
            ws.next()
                .await
                .map(|msg| msg.map_or(Seen::Nothing, Seen::from))
        })
        .await
        .unwrap_or(Seen::Nothing);
        send_after(&mut ws).await;
        let after_text = until(ws.map(|msg| msg.map_or(Seen::Nothing, Seen::from)), ECHO).await;
        QuietHandler { first, after_text }
    })
}

nmax::interface! {
    CLIENT_PONG: Ws<QuietHandler>,
    about = "cargo:tokio-tungstenite",
    real = || Ok(Ws::Real(client_pings_a_quiet_handler)),
    unreachable = || Ws::Unreachable,
}

/// A client that consumes pongs internally, or a server that never answers: the client sees
/// nothing until the handler's answer to its text.
#[stand_in(CLIENT_PONG)]
fn pong_never_surfaces() -> Ws<QuietHandler> {
    Ws::Canned(QuietHandler {
        first: Seen::Nothing,
        after_text: vec![Seen::Text(ECHO.into())],
    })
}

/// A server that holds the pong back until later traffic flushes it: while the handler sends
/// nothing, the client sees nothing.
#[stand_in(CLIENT_PONG)]
fn pong_held_until_later_traffic() -> Ws<QuietHandler> {
    Ws::Canned(QuietHandler {
        first: Seen::Nothing,
        after_text: vec![Seen::Pong(b"p".to_vec()), Seen::Text(ECHO.into())],
    })
}

/// The client's idle check relies on this: against a quiet server, the pong is what proves it is
/// alive.
// Claim:    while an axum handler is reading and sends nothing, a client ping is answered with a pong that the tokio-tungstenite client yields as Message::Pong
// Scope:    tokio-tungstenite 0.29.0 (this workspace's lock) against axum 0.8.8 on 127.0.0.1, the
//           handler reading in a loop as the adapter's read task does; the pong is written by
//           axum's tungstenite 0.28.0, whose version isn't recorded by the claim's `version`
//           (tokio-tungstenite's); the pong's payload isn't relied on
// Relied on by: the client's idle check (crates/outpunch-client/src/lib.rs: last_heard)
// Fails if: no pong came back, or the client consumed it internally (pong_never_surfaces); or the
//           pong waited for later traffic (pong_held_until_later_traffic). In both the client's
//           first message, read with nothing else sent, is not a pong (the hang guard ends that
//           read)
// Control:  in the body, outside the claim's assertion: after a text is sent, the handler's answer
//           arrives, so the connection carried traffic both ways
#[nmax::claim(CLIENT_PONG,
    statement = "while an axum handler is reading and sends nothing, a client ping is answered with a pong that the tokio-tungstenite client yields as Message::Pong",
    scope = "tokio-tungstenite 0.29.0 (this workspace's lock) against axum 0.8.8 on 127.0.0.1, the handler reading in a loop as the adapter's read task does; the pong is written by axum's tungstenite 0.28.0, not checked by this version; the pong's payload isn't relied on",
    version = ">=0.29, <0.30",
    control = none,
    fails_if = [pong_never_surfaces, pong_held_until_later_traffic])]
fn axum_must_answer_a_client_ping_with_a_pong_the_client_sees(client: &Ws<QuietHandler>) {
    let seen = client.observe();
    assert_eq!(
        seen.after_text.last(),
        Some(&Seen::Text(ECHO.into())),
        "the handler's answer never arrived: {seen:?}"
    );
    asserting(|| assert!(matches!(seen.first, Seen::Pong(_)), "{seen:?}"));
}
