//! Deterministic in-memory mock channel for offline tests and `--faux` runs.

use std::pin::Pin;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::broadcast;
use tokio_stream::Stream;

use get_hired_core::traits::{Channel, Inbound, Outbound};

/// Records outbound messages and replays injected inbound events.
#[derive(Clone)]
pub struct MockChannel {
    sent: Arc<Mutex<Vec<Outbound>>>,
    tx: broadcast::Sender<Inbound>,
}

impl MockChannel {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(64);
        Self {
            sent: Arc::new(Mutex::new(Vec::new())),
            tx,
        }
    }

    /// Return all outbound messages delivered to this channel.
    pub fn sent_messages(&self) -> Vec<Outbound> {
        self.sent.lock().unwrap().clone()
    }

    /// Inject a simulated inbound event (e.g. `/pause`, `Approve`).
    pub fn push_inbound(&self, event: Inbound) {
        let _ = self.tx.send(event);
    }
}

impl Default for MockChannel {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Channel for MockChannel {
    async fn send(&self, message: Outbound) -> anyhow::Result<()> {
        self.sent.lock().unwrap().push(message);
        Ok(())
    }

    fn events(&self) -> Pin<Box<dyn Stream<Item = Inbound> + Send>> {
        let rx = self.tx.subscribe();
        Box::pin(futures::stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(item) => return Some((item, rx)),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }))
    }
}
