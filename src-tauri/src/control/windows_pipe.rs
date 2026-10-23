//! Interactive-logon-only local pipe transport. OS identity is checked before
//! owner-token authentication; request-supplied roles never grant authority.
pub use crate::platform::windows_security::Identity;
use crate::platform::windows_security::{current_identity, peer_identity, Descriptor};
use sha2::{Digest, Sha256};
use std::{os::windows::io::AsRawHandle, path::Path, time::Duration};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};

pub fn endpoint(identity: &Identity, data: &Path) -> Result<String, String> {
    if !data.is_absolute() {
        return Err("Pipe dataset path must be absolute".into());
    }
    let hash = hex_digest(
        format!(
            "{}:{}:{}",
            identity.user_sid,
            identity.logon_sid,
            data.to_string_lossy()
        )
        .as_bytes(),
    );
    Ok(format!(
        r"\\.\pipe\ORIS.service.{}.{}",
        identity.session,
        &hash[..32]
    ))
}
pub fn credential_name(data: &Path) -> Result<String, String> {
    if !data.is_absolute() {
        return Err("Credential dataset path must be absolute".into());
    }
    Ok(format!(
        "service-control:{}",
        hex_digest(data.to_string_lossy().as_bytes())
    ))
}
fn hex_digest(value: &[u8]) -> String {
    format!("{:x}", Sha256::digest(value))
}
fn valid_name(name: &str) -> bool {
    name.starts_with(r"\\.\pipe\ORIS.service.")
        && name.len() <= 160
        && name
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, b'\\' | b'.'))
}
fn create(name: &str, identity: &Identity, first: bool) -> Result<NamedPipeServer, String> {
    if !valid_name(name) {
        return Err("Invalid private pipe endpoint".into());
    }
    // Default pipe ACL grants broad read access. Replace it with a protected
    // descriptor for this logon SID, rejecting other users/sessions/network peers.
    let descriptor = Descriptor::new(&format!(
        "O:{}D:P(A;;GA;;;{})",
        identity.user_sid, identity.logon_sid
    ))?;
    let mut attributes = descriptor.attributes();
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .max_instances(32);
    unsafe {
        options.create_with_security_attributes_raw(
            name,
            (&mut attributes as *mut windows_sys::Win32::Security::SECURITY_ATTRIBUTES).cast(),
        )
    }
    .map_err(|_| "Cannot reserve private pipe instance".into())
}
pub struct Listener {
    name: String,
    owner: Identity,
    next: NamedPipeServer,
}
impl Listener {
    pub fn bind(data: &Path) -> Result<Self, String> {
        let data = data
            .canonicalize()
            .map_err(|_| "Pipe dataset unavailable")?;
        let owner = current_identity()?;
        let name = endpoint(&owner, &data)?;
        let next = create(&name, &owner, true)?;
        Ok(Self { name, owner, next })
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub async fn accept(&mut self) -> Result<NamedPipeServer, String> {
        loop {
            self.next
                .connect()
                .await
                .map_err(|_| "Private pipe accept failed")?;
            // Reserve the successor while this instance still exists: no name
            // gap may allow a different process to become the next server.
            let next = create(&self.name, &self.owner, false)?;
            let connected = std::mem::replace(&mut self.next, next);
            let mut pid = 0;
            if unsafe { GetNamedPipeClientProcessId(connected.as_raw_handle().cast(), &mut pid) }
                == 0
                || peer_identity(pid).ok().as_ref() != Some(&self.owner)
            {
                drop(connected);
                continue;
            }
            return Ok(connected);
        }
    }
}
pub async fn connect(data: &Path) -> Result<NamedPipeClient, String> {
    let data = data
        .canonicalize()
        .map_err(|_| "Pipe dataset unavailable")?;
    let owner = current_identity()?;
    let name = endpoint(&owner, &data)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let client = loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => break client,
            Err(error)
                if error.raw_os_error() == Some(231) && tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(25)).await
            }
            Err(_) => {
                return Err(
                    "Service is stopped or unavailable; no automatic start was attempted".into(),
                )
            }
        }
    };
    let mut pid = 0;
    if unsafe { GetNamedPipeServerProcessId(client.as_raw_handle().cast(), &mut pid) } == 0
        || peer_identity(pid)? != owner
    {
        return Err("Private pipe server identity does not match this user logon".into());
    }
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoint_is_local_and_scoped_by_dataset_and_logon() {
        let a = Identity {
            user_sid: "S-1-5-21-1".into(),
            logon_sid: "S-1-5-5-1-2".into(),
            session: 1,
        };
        let mut b = a.clone();
        b.logon_sid = "S-1-5-5-3-4".into();
        let first = endpoint(&a, Path::new(r"C:\fixture\one")).unwrap();
        assert!(valid_name(&first));
        assert_ne!(first, endpoint(&b, Path::new(r"C:\fixture\one")).unwrap());
        assert_ne!(first, endpoint(&a, Path::new(r"C:\fixture\two")).unwrap());
        assert!(!valid_name(r"\\other-machine\pipe\ORIS.service.1"));
    }
    #[tokio::test]
    #[ignore = "requires a real interactive Windows logon; cross-typecheck is not runtime acceptance"]
    async fn interactive_private_pipe_roundtrip_reserves_the_name_and_checks_both_peers() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("oris-pipe-runtime-{}-{unique}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let mut listener = Listener::bind(&directory).unwrap();
        assert!(Listener::bind(&directory).is_err());
        let server = tokio::spawn(async move {
            let mut stream = listener.accept().await.unwrap();
            let mut bytes = [0; 4];
            stream.read_exact(&mut bytes).await.unwrap();
            assert_eq!(&bytes, b"ping");
            stream.write_all(b"pong").await.unwrap();
            stream.read_exact(&mut bytes).await.unwrap();
            assert_eq!(&bytes, b"done");
        });
        let mut client = connect(&directory).await.unwrap();
        client.write_all(b"ping").await.unwrap();
        let mut bytes = [0; 4];
        client.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"pong");
        client.write_all(b"done").await.unwrap();
        server.await.unwrap();
        drop(client);
        std::fs::remove_dir(directory).unwrap();
    }
}
