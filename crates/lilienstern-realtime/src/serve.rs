//! The network side: a WebSocket already accepted (with [`config`]) is served here, and a task
//! ticks the hub every second.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::channel;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use crate::hub::{Hub, MAX_MESSAGE, QUEUE};

/// Milliseconds since 1970.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The WebSocket settings for a realtime connection (messages of at most 16 KB).
pub fn config() -> WebSocketConfig {
    WebSocketConfig {
        max_message_size: Some(MAX_MESSAGE),
        max_frame_size: Some(MAX_MESSAGE),
        ..Default::default()
    }
}

/// Serves one realtime connection, `id` (unique in the process), until it closes.
pub async fn serve<S>(ws: WebSocketStream<S>, hub: Arc<Mutex<Hub>>, id: u64)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    serve_only(ws, hub, id, None).await;
}

/// As [`serve`], for a connection that may join room `only` and no other (None: any room).
pub async fn serve_only<S>(
    ws: WebSocketStream<S>,
    hub: Arc<Mutex<Hub>>,
    id: u64,
    only: Option<String>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sink, mut source) = ws.split();
    let (tx, mut rx) = channel::<String>(QUEUE);
    hub.lock().unwrap().connect_only(id, tx, now_ms(), only);
    // Writes what the rooms send, and pings now and then so that proxies keep the line open.
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(25));
        loop {
            tokio::select! {
                m = rx.recv() => match m {
                    Some(t) => if sink.send(Message::Text(t)).await.is_err() { break },
                    None => break,
                },
                _ = ping.tick() => if sink.send(Message::Ping(Vec::new())).await.is_err() { break },
            }
        }
        let _ = sink.close().await;
    });
    while let Some(Ok(m)) = source.next().await {
        let text = match m {
            Message::Text(t) => t,
            Message::Close(_) => break,
            _ => continue,
        };
        if !hub.lock().unwrap().handle(id, &text, now_ms()) {
            break; // flooding: goodbye
        }
    }
    hub.lock().unwrap().disconnect(id, now_ms());
    writer.abort();
}

/// Ticks the hub every second (grace periods, empty and old rooms), and logs now and then.
pub async fn tick_forever(hub: Arc<Mutex<Hub>>) {
    let mut every = tokio::time::interval(Duration::from_secs(1));
    let mut n: u64 = 0;
    loop {
        every.tick().await;
        n += 1;
        let mut h = hub.lock().unwrap();
        h.tick(now_ms());
        if n % 600 == 0 && h.rooms() > 0 {
            let r = h.report();
            eprintln!(
                "{} realtime rooms, {} people connected",
                r["rooms"], r["peers"]
            );
        }
    }
}
