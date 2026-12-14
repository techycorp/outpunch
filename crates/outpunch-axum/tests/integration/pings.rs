//! WebSocket pings between axum (tungstenite underneath) and the tokio-tungstenite client, which
//! the heartbeat relies on (R30, R31 in spec/REQUIREMENTS.md).

use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message as AxumMessage, WebSocketUpgrade};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use outpunch::server::{OutpunchServer, ServerConfig};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as ClientMessage;

/// A hang guard only: each wait ends on a frame the other side sends at once.
const GUARD: Duration = Duration::from_secs(10);

async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    format!("ws://{addr}/ws")
}

// The adapter's read task counts a client ping as a sign of life (crates/outpunch-axum/src/lib.rs),
// so axum must hand pings to a handler that reads in a loop, as that task does.
#[tokio::test]
async fn axum_hands_a_client_ping_to_the_reading_handler() {
    let (seen_tx, mut seen_rx) = mpsc::unbounded_channel();
    let app = Router::new().route(
        "/ws",
        get(move |ws: WebSocketUpgrade| {
            let seen_tx = seen_tx.clone();
            async move {
                ws.on_upgrade(move |mut socket| async move {
                    while let Some(Ok(msg)) = socket.recv().await {
                        let _ = seen_tx.send(msg);
                    }
                })
            }
        }),
    );
    let (mut ws, _) = connect_async(serve(app).await).await.unwrap();

    ws.send(ClientMessage::Ping(b"p".to_vec().into()))
        .await
        .unwrap();
    // Sent after the ping, so a swallowed ping shows as this text arriving first.
    ws.send(ClientMessage::text("after")).await.unwrap();

    let first = tokio::time::timeout(GUARD, seen_rx.recv()).await;
    assert!(
        matches!(first, Ok(Some(AxumMessage::Ping(_)))),
        "the handler's first message was not the ping: {first:?}"
    );
}

// The client's idle check counts any message, a pong included (crates/outpunch-client/src/lib.rs),
// so against a server that sends nothing, the pong is what proves it is alive. The adapter's
// connection sends nothing before auth.
#[tokio::test]
async fn the_adapter_answers_a_quiet_clients_ping_with_a_pong() {
    let server = OutpunchServer::new(ServerConfig {
        secret: "test-secret".to_string(),
        auth_timeout: Duration::from_secs(60),
        ..ServerConfig::default()
    });
    let (mut ws, _) = connect_async(serve(outpunch_axum::router(server)).await)
        .await
        .unwrap();

    ws.send(ClientMessage::Ping(b"p".to_vec().into()))
        .await
        .unwrap();

    let first = tokio::time::timeout(GUARD, ws.next()).await;
    assert!(
        matches!(first, Ok(Some(Ok(ClientMessage::Pong(_))))),
        "the client's first message was not a pong: {first:?}"
    );
}
