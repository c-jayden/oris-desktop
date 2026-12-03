//! A persistent multiplexed GUI connection. Slow mail/model work must not delay
//! the same session's heartbeat, history lock or immediate playback controls.
#[cfg(any(unix, windows))]
mod platform {
    use crate::control::{
        client::{Client, ControlStream},
        framed_writer::FramedWriter,
        protocol,
    };
    use serde_json::{json, Value};
    use std::{
        collections::HashMap,
        path::Path,
        sync::{
            atomic::{AtomicBool, AtomicU64, Ordering},
            Arc, Mutex as StdMutex,
        },
        time::Duration,
    };
    use tokio::{
        io::WriteHalf,
        sync::{oneshot, Semaphore},
    };
    type Pending = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

    struct PendingRequest {
        pending: Pending,
        id: u64,
    }
    impl Drop for PendingRequest {
        fn drop(&mut self) {
            self.pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&self.id);
        }
    }

    pub struct SharedClient {
        writer: FramedWriter<WriteHalf<ControlStream>>,
        pending: Pending,
        next: AtomicU64,
        live: Arc<AtomicBool>,
        reader: tokio::task::AbortHandle,
        normal: Semaphore,
        safety: Semaphore,
    }
    impl SharedClient {
        pub async fn connect(directory: &Path) -> Result<Self, String> {
            Self::from_client(Client::connect(directory).await?)
        }
        #[cfg(feature = "desktop")]
        pub async fn connect_gui(directory: &Path) -> Result<Self, String> {
            Self::from_client(Client::connect_gui(directory).await?)
        }
        fn from_client(client: Client) -> Result<Self, String> {
            let (mut reader, writer) = tokio::io::split(client.into_stream());
            let writer = FramedWriter::new(writer);
            let mut failure = writer.failures();
            let pending: Pending = Arc::new(StdMutex::new(HashMap::new()));
            let live = Arc::new(AtomicBool::new(true));
            let reader_live = live.clone();
            let readers = pending.clone();
            let task = tokio::spawn(async move {
                let mut decoder = protocol::ResponseDecoder::default();
                loop {
                    let frame = tokio::select! {biased;_=failure.changed()=>break,frame=protocol::read(&mut reader)=>frame};
                    let Ok(Some(frame)) = frame else {
                        break;
                    };
                    let Ok(response) = serde_json::from_slice::<Value>(&frame) else {
                        break;
                    };
                    let response = match decoder.accept(response) {
                        Ok(Some(value)) => value,
                        Ok(None) => continue,
                        Err(_) => break,
                    };
                    if response["jsonrpc"] != "2.0" {
                        break;
                    }
                    let Some(id) = response["id"].as_u64() else {
                        break;
                    };
                    if let Some(sender) = readers
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .remove(&id)
                    {
                        let _ = sender.send(Ok(response));
                    }
                }
                reader_live.store(false, Ordering::SeqCst);
                for (_, sender) in readers
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .drain()
                {
                    let _=sender.send(Err("Service connection closed; inspect operation state before repeating a write".into()));
                }
            });
            Ok(Self {
                writer,
                pending,
                next: AtomicU64::new(2),
                live,
                reader: task.abort_handle(),
                normal: Semaphore::new(6),
                safety: Semaphore::new(2),
            })
        }
        pub fn connected(&self) -> bool {
            self.live.load(Ordering::SeqCst)
        }
        pub async fn call(
            &self,
            method: &str,
            params: Value,
            key: Option<&str>,
            revision: Option<u64>,
        ) -> Result<Value, String> {
            let urgent = matches!(
                method,
                "set_muted"
                    | "player_action"
                    | "stop_camera_preview"
                    | "gui.heartbeat"
                    | "lock_history"
                    | "service.stop"
                    | "operations.cancel"
            );
            let _permit = (if urgent { &self.safety } else { &self.normal })
                .acquire()
                .await
                .map_err(|_| "Client closed")?;
            if !self.connected() {
                return Err("Service connection is unavailable".into());
            }
            let id = self.next.fetch_add(1, Ordering::SeqCst);
            let (sender, receiver) = oneshot::channel();
            self.pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(id, sender);
            let _pending = PendingRequest {
                pending: self.pending.clone(),
                id,
            };
            let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params,"request_key":key,"expected_revision":revision});
            let written = self.writer.send(&request).await;
            if written.is_err() {
                self.pending
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&id);
                return Err(
                    "Service connection failed; inspect operation state before repeating a write"
                        .into(),
                );
            }
            let response = match tokio::time::timeout(Duration::from_secs(960), receiver).await {
                Ok(Ok(result)) => result?,
                _ => {
                    self.pending
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .remove(&id);
                    return Err("Control response timed out; inspect operation state before repeating a write".into());
                }
            };
            if response.get("error").is_some() {
                return Err(format!(
                    "{}: {}",
                    response["error"]["code"].as_str().unwrap_or("unknown"),
                    response["error"]["message"]
                        .as_str()
                        .unwrap_or("Request failed")
                ));
            }
            response
                .get("result")
                .cloned()
                .ok_or_else(|| "Invalid control response".into())
        }
    }
    impl Drop for SharedClient {
        fn drop(&mut self) {
            self.reader.abort();
        }
    }

    #[cfg(all(test, unix))]
    mod tests {
        use super::*;
        use std::os::unix::fs::PermissionsExt;
        fn fixture() -> (tempfile::TempDir, tokio::net::UnixListener) {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().join("control");
            std::fs::create_dir(&root).unwrap();
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::write(
                root.join("owner.token"),
                "private-owner-fixture-token-with-enough-length",
            )
            .unwrap();
            std::fs::set_permissions(
                root.join("owner.token"),
                std::fs::Permissions::from_mode(0o600),
            )
            .unwrap();
            let listener = tokio::net::UnixListener::bind(root.join("owner.sock")).unwrap();
            (directory, listener)
        }
        async fn request(stream: &mut tokio::net::UnixStream) -> Value {
            serde_json::from_slice(&protocol::read(stream).await.unwrap().unwrap()).unwrap()
        }
        #[tokio::test]
        async fn concurrent_responses_are_correlated_by_id_not_arrival_order() {
            let (directory, listener) = fixture();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let auth = request(&mut stream).await;
                assert_eq!(auth["method"], "session.authenticate");
                protocol::write(
                    &mut stream,
                    &json!({"jsonrpc":"2.0","id":auth["id"],"result":{"authenticated":true}}),
                )
                .await
                .unwrap();
                let first = request(&mut stream).await;
                let second = request(&mut stream).await;
                for request in [second, first] {
                    protocol::write(
                        &mut stream,
                        &json!({"jsonrpc":"2.0","id":request["id"],"result":request["method"]}),
                    )
                    .await
                    .unwrap();
                }
            });
            let client = SharedClient::connect(directory.path()).await.unwrap();
            let (slow, control) = tokio::join!(
                client.call("slow.fixture", json!({}), None, None),
                client.call("service.status", json!({}), None, None)
            );
            assert_eq!(slow.unwrap(), "slow.fixture");
            assert_eq!(control.unwrap(), "service.status");
            server.await.unwrap();
        }
        #[tokio::test]
        async fn disconnect_wakes_pending_requests_with_an_uncertain_outcome() {
            let (directory, listener) = fixture();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let auth = request(&mut stream).await;
                protocol::write(
                    &mut stream,
                    &json!({"jsonrpc":"2.0","id":auth["id"],"result":{}}),
                )
                .await
                .unwrap();
                let _ = request(&mut stream).await;
            });
            let client = SharedClient::connect(directory.path()).await.unwrap();
            let result = tokio::time::timeout(
                Duration::from_secs(2),
                client.call("fixture.write", json!({}), Some("stable-fixture-key"), None),
            )
            .await
            .unwrap();
            assert!(result.unwrap_err().contains("operation state"));
            server.await.unwrap();
        }
    }
}
#[cfg(any(unix, windows))]
#[cfg(feature = "desktop")]
pub use platform::SharedClient;

#[cfg(not(any(unix, windows)))]
pub struct SharedClient;
#[cfg(not(any(unix, windows)))]
impl SharedClient {
    pub async fn connect(_directory: &std::path::Path) -> Result<Self, String> {
        Err("Windows named-pipe transport is not implemented yet".into())
    }
    pub async fn connect_gui(_directory: &std::path::Path) -> Result<Self, String> {
        Err("Windows named-pipe transport is not implemented yet".into())
    }
    pub fn connected(&self) -> bool {
        false
    }
    pub async fn call(
        &self,
        _method: &str,
        _params: serde_json::Value,
        _key: Option<&str>,
        _revision: Option<u64>,
    ) -> Result<serde_json::Value, String> {
        Err("Windows named-pipe transport is not implemented yet".into())
    }
}
