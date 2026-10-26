// Publish resource invalidations so clients know when to refresh their cached views.
use serde::Serialize;
use std::sync::Mutex;
use tokio::sync::broadcast;

#[derive(Clone, Debug, Serialize)]
pub struct Invalidation {
    pub boot_id: uuid::Uuid,
    pub seq: u64,
    pub resource: &'static str,
}

/// A bounded invalidation stream. Lag is a resync signal, never silently skipped.
pub struct Events {
    boot_id: uuid::Uuid,
    sequence: Mutex<u64>,
    sender: broadcast::Sender<Invalidation>,
}

impl Events {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity.max(1));
        Self {
            boot_id: uuid::Uuid::new_v4(),
            sequence: Mutex::new(0),
            sender,
        }
    }
    pub fn invalidate(&self, resource: &'static str) {
        let mut seq = self
            .sequence
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *seq += 1;
        let _ = self.sender.send(Invalidation {
            boot_id: self.boot_id,
            seq: *seq,
            resource,
        });
    }
    /// Subscribe and obtain a watermark under the same ordering barrier as publish.
    pub fn subscribe(&self) -> (Invalidation, broadcast::Receiver<Invalidation>) {
        let seq = self
            .sequence
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let receiver = self.sender.subscribe();
        (
            Invalidation {
                boot_id: self.boot_id,
                seq: *seq,
                resource: "watermark",
            },
            receiver,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn subscribe_watermark_and_overflow_require_resync() {
        let events = Events::new(2);
        events.invalidate("messages");
        let (watermark, mut receiver) = events.subscribe();
        events.invalidate("settings");
        assert_eq!(receiver.recv().await.unwrap().seq, watermark.seq + 1);
        for _ in 0..4 {
            events.invalidate("messages");
        }
        assert!(matches!(
            receiver.recv().await,
            Err(broadcast::error::RecvError::Lagged(_))
        ));
        assert_ne!(watermark.boot_id, Events::new(2).subscribe().0.boot_id);
    }
}
