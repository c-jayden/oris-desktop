//! A failed or cancelled frame permanently closes its connection. A later
//! response must never be appended to a partial length-prefixed frame.
use super::protocol;
use serde_json::Value;
use std::{io, time::Duration};
use tokio::{
    io::AsyncWrite,
    sync::{watch, Mutex},
};

pub struct FramedWriter<W> {
    writer: Mutex<Option<W>>,
    failed: watch::Sender<bool>,
}
impl<W: AsyncWrite + Unpin> FramedWriter<W> {
    pub fn new(writer: W) -> Self {
        Self {
            writer: Mutex::new(Some(writer)),
            failed: watch::channel(false).0,
        }
    }
    pub fn failures(&self) -> watch::Receiver<bool> {
        self.failed.subscribe()
    }
    pub async fn send(&self, value: &Value) -> io::Result<()> {
        self.send_before(value, Duration::from_secs(5)).await
    }
    async fn send_before(&self, value: &Value, deadline: Duration) -> io::Result<()> {
        let mut writer = match tokio::time::timeout(deadline, self.writer.lock()).await {
            Ok(writer) => writer,
            Err(_) => {
                self.failed.send_replace(true);
                return Err(timeout());
            }
        };
        if *self.failed.borrow() || writer.is_none() {
            writer.take();
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "Control connection closed",
            ));
        }
        let mut attempt = Attempt {
            writer: &mut writer,
            failed: &self.failed,
            complete: false,
        };
        let result = tokio::time::timeout(
            deadline,
            protocol::write(attempt.writer.as_mut().unwrap(), value),
        )
        .await
        .unwrap_or_else(|_| Err(timeout()));
        attempt.complete = result.is_ok() && !*self.failed.borrow();
        if result.is_ok() && !attempt.complete {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "Control connection closed",
            ));
        }
        result
    }
}
fn timeout() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "Control write backpressure")
}

struct Attempt<'a, W> {
    writer: &'a mut Option<W>,
    failed: &'a watch::Sender<bool>,
    complete: bool,
}
impl<W> Drop for Attempt<'_, W> {
    fn drop(&mut self) {
        if !self.complete {
            self.failed.send_replace(true);
            self.writer.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;
    use tokio::io::AsyncReadExt;
    #[tokio::test]
    async fn partial_write_timeout_closes_and_rejects_later_frames() {
        let (tx, mut rx) = tokio::io::duplex(8);
        let writer = FramedWriter::new(tx);
        let failed = writer.failures();
        assert_eq!(
            writer
                .send_before(&json!({"body":"x".repeat(1024)}), Duration::from_millis(20))
                .await
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        assert!(*failed.borrow());
        assert_eq!(
            writer.send(&json!({"id":2})).await.unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
        let mut partial = Vec::new();
        rx.read_to_end(&mut partial).await.unwrap();
        assert_eq!(partial.len(), 8);
        assert!(protocol::read(&mut partial.as_slice()).await.is_err());
    }
    #[tokio::test]
    async fn cancelling_a_partial_write_also_closes_the_stream() {
        let (tx, mut rx) = tokio::io::duplex(8);
        let writer = Arc::new(FramedWriter::new(tx));
        let failed = writer.failures();
        let owned = writer.clone();
        let task = tokio::spawn(async move { owned.send(&json!({"body":"x".repeat(1024)})).await });
        let mut header = [0; 4];
        rx.read_exact(&mut header).await.unwrap();
        task.abort();
        let _ = task.await;
        assert!(*failed.borrow());
        assert!(writer.send(&json!({"id":2})).await.is_err());
        let mut partial = Vec::new();
        rx.read_to_end(&mut partial).await.unwrap();
        assert!(partial.len() < 1024);
    }
}
