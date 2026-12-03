// Authenticate a local control connection and match framed requests to their replies.
use super::protocol;
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

#[cfg(unix)]
pub type ControlStream = tokio::net::UnixStream;
#[cfg(windows)]
pub type ControlStream = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(any(unix, windows))]
pub struct Client {
    stream: ControlStream,
    next_id: u64,
}

#[cfg(any(unix, windows))]
impl Client {
    #[cfg(any(feature = "desktop", test))]
    pub fn into_stream(self) -> ControlStream {
        self.stream
    }
    pub async fn connect(directory: &Path) -> Result<Self, String> {
        Self::connect_with_client(directory, None).await
    }
    #[cfg(feature = "desktop")]
    pub async fn connect_gui(directory: &Path) -> Result<Self, String> {
        Self::connect_with_client(directory, Some("gui")).await
    }
    async fn connect_with_client(
        directory: &Path,
        client_role: Option<&str>,
    ) -> Result<Self, String> {
        #[cfg(unix)]
        {
            use std::{
                io::Read,
                os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
            };
            let root = directory.join("control");
            let meta = std::fs::symlink_metadata(&root).map_err(|_| {
                "Service connection directory unavailable; start the service explicitly"
            })?;
            if !meta.is_dir()
                || meta.file_type().is_symlink()
                || meta.uid() != unsafe { libc::geteuid() }
                || meta.permissions().mode() & 0o077 != 0
            {
                return Err("Unsafe service connection directory".into());
            }
            let file = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(root.join("owner.token"))
                .map_err(|_| "Local connection credential unavailable")?;
            let meta = file
                .metadata()
                .map_err(|_| "Cannot inspect local credential")?;
            if !meta.is_file()
                || meta.uid() != unsafe { libc::geteuid() }
                || meta.permissions().mode() & 0o077 != 0
                || meta.len() > 512
            {
                return Err("Unsafe local connection credential".into());
            }
            let mut token = String::new();
            file.take(513)
                .read_to_string(&mut token)
                .map_err(|_| "Cannot read local credential")?;
            let stream = tokio::net::UnixStream::connect(root.join("owner.sock"))
                .await
                .map_err(|_| {
                    "Service is stopped or unavailable; no automatic start was attempted"
                })?;
            Self::authenticate(stream, token, client_role).await
        }
        #[cfg(windows)]
        {
            let directory = directory
                .canonicalize()
                .map_err(|_| "Service connection directory unavailable")?;
            let token = crate::platform::windows_credentials::read_control(&directory)?
                .ok_or("Local connection credential unavailable; start the Service explicitly")?;
            let stream = super::windows_pipe::connect(&directory).await?;
            Self::authenticate(stream, token, client_role).await
        }
    }
    async fn authenticate(
        stream: ControlStream,
        token: String,
        client_role: Option<&str>,
    ) -> Result<Self, String> {
        if token.len() < 32 || token.len() > 256 || token.chars().any(char::is_control) {
            return Err("Invalid owner connection credential".into());
        }
        let mut client = Self { stream, next_id: 0 };
        let params = match client_role {
            Some(role) => json!({"token": token, "client": role}),
            None => json!({"token": token}),
        };
        tokio::time::timeout(
            Duration::from_secs(3),
            client.call("session.authenticate", params, None),
        )
        .await
        .map_err(|_| {
            "Owner authentication handshake timed out; Service readiness is not confirmed"
        })??;
        Ok(client)
    }
    pub async fn call(
        &mut self,
        method: &str,
        params: Value,
        key: Option<&str>,
    ) -> Result<Value, String> {
        self.call_expected(method, params, key, None).await
    }
    pub async fn call_expected(
        &mut self,
        method: &str,
        params: Value,
        key: Option<&str>,
        expected: Option<u64>,
    ) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params,"request_key":key,"expected_revision":expected});
        let response = tokio::time::timeout(Duration::from_secs(960), async {
            protocol::write(&mut self.stream, &request).await?;
            let mut decoder = protocol::ResponseDecoder::default();
            loop {
                let Some(bytes) = protocol::read(&mut self.stream).await? else {
                    return Ok(None);
                };
                let frame = serde_json::from_slice(&bytes).map_err(std::io::Error::other)?;
                if let Some(value) = decoder.accept(frame).map_err(std::io::Error::other)? {
                    return serde_json::to_vec(&value)
                        .map(Some)
                        .map_err(std::io::Error::other);
                }
            }
        })
        .await
        .map_err(|_| "Control request timed out; query the operation before repeating")?
        .map_err(|_| "Service connection failed; outcome may require operation lookup")?
        .ok_or("Service connection closed")?;
        let value: Value =
            serde_json::from_slice(&response).map_err(|_| "Invalid service response")?;
        if value["jsonrpc"] != "2.0" || value["id"] != id {
            return Err("Mismatched service response".into());
        }
        if value.get("error").is_some() {
            return Err(format!(
                "{}: {}",
                value["error"]["code"].as_str().unwrap_or("unknown"),
                value["error"]["message"]
                    .as_str()
                    .unwrap_or("Request failed")
            ));
        }
        value
            .get("result")
            .cloned()
            .ok_or_else(|| "Service response has no result".into())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[tokio::test]
    async fn an_unready_peer_cannot_hold_owner_authentication_for_a_business_request_deadline() {
        let root = tempfile::tempdir().unwrap();
        let control = root.path().join("control");
        std::fs::create_dir(&control).unwrap();
        std::fs::set_permissions(&control, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(
            control.join("owner.token"),
            "private-owner-handshake-fixture-token",
        )
        .unwrap();
        std::fs::set_permissions(
            control.join("owner.token"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        let listener = tokio::net::UnixListener::bind(control.join("owner.sock")).unwrap();
        let peer = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = protocol::read(&mut stream).await.unwrap();
            std::future::pending::<()>().await;
        });
        let started = std::time::Instant::now();
        let result = Client::connect(root.path()).await;
        assert!(matches!(result,Err(error)if error.contains("handshake timed out")));
        assert!(started.elapsed() < Duration::from_secs(5));
        peer.abort();
        let _ = peer.await;
    }
}
