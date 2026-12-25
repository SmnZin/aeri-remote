use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

use crate::protocol::{BridgeEvent, Snapshot};

#[derive(Clone)]
pub struct UpstreamHandle {
    state_rx: watch::Receiver<BridgeEvent>,
    cmd_tx: mpsc::Sender<String>,
}

impl UpstreamHandle {
    pub fn subscribe(&self) -> watch::Receiver<BridgeEvent> {
        self.state_rx.clone()
    }

    pub fn current(&self) -> BridgeEvent {
        self.state_rx.borrow().clone()
    }

    pub fn is_connected(&self) -> bool {
        self.state_rx.borrow().connected
    }

    pub fn send_cmd(&self, normalized_json: String) -> Result<(), SendCmdError> {
        if !self.is_connected() {
            return Err(SendCmdError::Disconnected);
        }
        self.cmd_tx
            .try_send(normalized_json)
            .map_err(|_| SendCmdError::Busy)
    }

    pub async fn send_cmd_async(&self, normalized_json: String) -> Result<(), SendCmdError> {
        if !self.is_connected() {
            return Err(SendCmdError::Disconnected);
        }
        self.cmd_tx
            .send(normalized_json)
            .await
            .map_err(|_| SendCmdError::Disconnected)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendCmdError {
    Disconnected,
    Busy,
}

/// Spawns a background task that maintains a reconnecting WebSocket link to Aeri (`ytm-rs`).
pub fn spawn_upstream(url: String) -> UpstreamHandle {
    let (state_tx, state_rx) = watch::channel(BridgeEvent::disconnected());
    let (cmd_tx, cmd_rx) = mpsc::channel::<String>(256);

    tokio::spawn(run_upstream_loop(url, state_tx, cmd_rx));

    UpstreamHandle { state_rx, cmd_tx }
}

async fn run_upstream_loop(
    url: String,
    state_tx: watch::Sender<BridgeEvent>,
    mut cmd_rx: mpsc::Receiver<String>,
) {
    let mut backoff_ms = 500u64;
    let mut logged_waiting = false;

    loop {
        // Drain stale commands queued while disconnected so they don't fire unexpectedly later.
        while cmd_rx.try_recv().is_ok() {}

        match tokio_tungstenite::connect_async(&url).await {
            Ok((ws, _)) => {
                println!("Conectado a Aeri en {url}");
                backoff_ms = 500;
                logged_waiting = false;
                let _ = state_tx.send(BridgeEvent {
                    connected: true,
                    state: None,
                });

                let (mut write, mut read) = ws.split();
                let mut ping_interval = tokio::time::interval(Duration::from_secs(20));
                ping_interval.tick().await;

                loop {
                    tokio::select! {
                        msg = read.next() => {
                            match msg {
                                Some(Ok(Message::Text(text))) => {
                                    match serde_json::from_str::<Snapshot>(&text) {
                                        Ok(snap) => {
                                            let event = BridgeEvent::connected(snap);
                                            state_tx.send_if_modified(|cur| {
                                                if *cur == event {
                                                    false
                                                } else {
                                                    *cur = event;
                                                    true
                                                }
                                            });
                                        }
                                        Err(e) => {
                                            eprintln!("Aviso: no se pudo leer snapshot de Aeri: {e}");
                                        }
                                    }
                                }
                                Some(Ok(Message::Ping(payload))) => {
                                    if write.send(Message::Pong(payload)).await.is_err() {
                                        break;
                                    }
                                }
                                Some(Ok(Message::Close(_))) | None => break,
                                Some(Ok(_)) => {}
                                Some(Err(e)) => {
                                    eprintln!("Conexión con Aeri perdida: {e}");
                                    break;
                                }
                            }
                        }
                        cmd = cmd_rx.recv() => {
                            let Some(cmd_json) = cmd else {
                                // All handles dropped; shut down gracefully.
                                return;
                            };
                            if write.send(Message::text(cmd_json)).await.is_err() {
                                break;
                            }
                        }
                        _ = ping_interval.tick() => {
                            if write.send(Message::Ping(Vec::new().into())).await.is_err() {
                                break;
                            }
                        }
                    }
                }

                let _ = state_tx.send(BridgeEvent::disconnected());
                eprintln!("Desconectado de Aeri. Reintentando en {backoff_ms} ms...");
            }
            Err(e) => {
                let _ = state_tx.send(BridgeEvent::disconnected());
                if !logged_waiting {
                    eprintln!(
                        "Esperando a Aeri en {url} ({e}).\n  -> Abre Aeri y activa: Configuración → Conexiones → Stream Deck"
                    );
                    logged_waiting = true;
                }
            }
        }

        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
        backoff_ms = (backoff_ms * 2).min(2000);
    }
}
