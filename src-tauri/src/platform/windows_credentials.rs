//! Current-user DPAPI ciphertext with private, compare-and-replace publication.
//! Names and blob format remain compatible with the earlier native adapter.
use super::windows_files as files;
use sha2::{Digest, Sha256};
use std::ptr;
#[cfg(test)]
use std::sync::MutexGuard;
#[cfg(any(not(feature = "isolated-release"), test))]
use std::{path::PathBuf, sync::Mutex};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

#[cfg(any(not(feature = "isolated-release"), test))]
static IO: Mutex<()> = Mutex::new(());
const LIMIT: u64 = 65536;
#[cfg(any(not(feature = "isolated-release"), test))]
fn path(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
        return Err("Invalid credential name".into());
    }
    let root = PathBuf::from(
        std::env::var_os("LOCALAPPDATA").ok_or("Windows local application data unavailable")?,
    )
    .join("com.jaydenh.oris")
    .join("credentials");
    Ok(root.join(format!(
        "{}.dpapi",
        hex::encode(Sha256::digest(name.as_bytes()))
    )))
}
#[cfg(any(not(feature = "isolated-release"), test))]
fn prepare(path: &std::path::Path) -> Result<(), String> {
    let root = path.parent().ok_or("Invalid credential directory")?;
    // Restrict only managed directories. A query never creates a missing store.
    files::directory(root.parent().ok_or("Invalid credential directory")?)?;
    files::directory(root)
}
struct Output(CRYPT_INTEGER_BLOB, u64);
impl Drop for Output {
    fn drop(&mut self) {
        if !self.0.pbData.is_null() {
            if self.0.cbData as u64 <= self.1 {
                for offset in 0..self.0.cbData as usize {
                    unsafe {
                        ptr::write_volatile(self.0.pbData.add(offset), 0);
                    }
                }
            }
            unsafe {
                LocalFree(self.0.pbData.cast());
            }
        }
    }
}
fn protect(bytes: &[u8], decrypt: bool) -> Result<Vec<u8>, String> {
    protect_bounded(bytes, decrypt, LIMIT)
}
fn protect_bounded(bytes: &[u8], decrypt: bool, limit: u64) -> Result<Vec<u8>, String> {
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err("Invalid protected credential size".into());
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = Output(
        CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        },
        limit,
    );
    let description: Vec<u16> = "ORIS local credential"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // Never use LOCAL_MACHINE. No optional entropy preserves legacy ciphertext.
    let ok = unsafe {
        if decrypt {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.0,
            )
        } else {
            CryptProtectData(
                &input,
                description.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.0,
            )
        }
    };
    if ok == 0
        || output.0.pbData.is_null()
        || output.0.cbData == 0
        || output.0.cbData as u64 > limit
    {
        return Err("Windows credential protection unavailable; detail redacted".into());
    }
    Ok(unsafe { std::slice::from_raw_parts(output.0.pbData, output.0.cbData as usize) }.to_vec())
}
/// A versioned encrypted environment document belongs to the explicit dataset,
/// not the legacy global name store. Empty documents retain their version marker.
pub fn seal_environment(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() > 1024 * 1024 {
        return Err("Environment document exceeds its size bound".into());
    }
    let mut clear = b"ORIS_ENVIRONMENT_V1\n".to_vec();
    clear.extend_from_slice(bytes);
    let result = protect_bounded(&clear, false, 2 * 1024 * 1024);
    clear.fill(0);
    result
}
pub fn open_environment(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut clear = protect_bounded(bytes, true, 2 * 1024 * 1024)?;
    let result = match clear.strip_prefix(b"ORIS_ENVIRONMENT_V1\n") {
        Some(value) if value.len() <= 1024 * 1024 => Ok(value.to_vec()),
        _ => Err("Protected environment version or size is invalid".into()),
    };
    clear.fill(0);
    result
}
#[cfg(any(not(feature = "isolated-release"), test))]
pub fn read_protected(name: &str) -> Result<Option<Vec<u8>>, String> {
    let _guard = IO.lock().map_err(|_| "Credential storage is busy")?;
    files::read(&path(name)?, LIMIT)?
        .map(|bytes| protect(&bytes, true))
        .transpose()
}
#[cfg(any(not(feature = "isolated-release"), test))]
fn validate(value: &[u8]) -> Result<(), String> {
    if value.is_empty() || value.len() > 32768 {
        Err("Credential must contain 1-32768 bytes".into())
    } else {
        Ok(())
    }
}
#[cfg(any(not(feature = "isolated-release"), test))]
pub fn write_protected(name: &str, value: &[u8]) -> Result<(), String> {
    validate(value)?;
    let _guard = IO.lock().map_err(|_| "Credential storage is busy")?;
    let path = path(name)?;
    prepare(&path)?;
    let before = files::read(&path, LIMIT)?;
    files::write(&path, &protect(value, false)?, before.as_deref())
}
#[cfg(not(feature = "isolated-release"))]
pub fn delete_protected(name: &str) -> Result<(), String> {
    let _guard = IO.lock().map_err(|_| "Credential storage is busy")?;
    let path = path(name)?;
    if let Some(before) = files::read(&path, LIMIT)? {
        files::remove(&path, &before)?;
    }
    Ok(())
}
/// An unpublished file mutation holds the credential writer lock through its DB
/// transaction. Only ciphertext is retained for restoration. Owners/references
/// and active session leases still have to be checked by the calling DB worker.
#[cfg(test)]
pub struct Staged {
    _guard: MutexGuard<'static, ()>,
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
    pending: bool,
}
#[cfg(test)]
impl Staged {
    pub fn publish(mut self) {
        self.pending = false;
    }
    pub fn rollback(mut self) -> Result<(), String> {
        self.restore()?;
        self.pending = false;
        Ok(())
    }
    fn restore(&self) -> Result<(), String> {
        match (&self.before, &self.after) {
            (Some(before), after) => files::write(&self.path, before, after.as_deref()),
            (None, Some(after)) => files::remove(&self.path, after),
            (None, None) => Ok(()),
        }
    }
}
#[cfg(test)]
impl Drop for Staged {
    fn drop(&mut self) {
        if self.pending && self.restore().is_err() {
            log::error!("STAGED_DPAPI_ROLLBACK_FAILED; detail=redacted");
        }
    }
}
#[cfg(test)]
pub fn stage_protected(
    name: &str,
    expected: Option<&[u8]>,
    value: Option<&[u8]>,
) -> Result<Staged, String> {
    if let Some(value) = value {
        validate(value)?;
    }
    let guard = IO.lock().map_err(|_| "Credential storage is busy")?;
    let path = path(name)?;
    let before = files::read(&path, LIMIT)?;
    let mut active = before
        .as_deref()
        .map(|bytes| protect(bytes, true))
        .transpose()?;
    let matches = active.as_deref() == expected;
    if let Some(active) = &mut active {
        active.fill(0);
    }
    if !matches {
        return Err("CONFIGURATION_CONFLICT: Credential changed before saving".into());
    }
    prepare(&path)?;
    let after = value.map(|value| protect(value, false)).transpose()?;
    match &after {
        Some(after) => files::write(&path, after, before.as_deref())?,
        None => {
            if let Some(before) = &before {
                files::remove(&path, before)?;
            }
        }
    }
    Ok(Staged {
        _guard: guard,
        path,
        before,
        after,
        pending: true,
    })
}
fn seal_scoped(bytes: &[u8], marker: &[u8], maximum: usize) -> Result<Vec<u8>, String> {
    if bytes.len() > maximum {
        return Err("Protected payload exceeds its bound".into());
    }
    let mut clear = marker.to_vec();
    clear.extend_from_slice(bytes);
    let result = protect(&clear, false);
    clear.fill(0);
    result
}
fn open_scoped(bytes: &[u8], marker: &[u8], maximum: usize) -> Result<Vec<u8>, String> {
    let mut clear = protect(bytes, true)?;
    let result = match clear.strip_prefix(marker) {
        Some(value) if value.len() <= maximum => Ok(value.to_vec()),
        _ => Err("Protected payload purpose/version is invalid".into()),
    };
    clear.fill(0);
    result
}
pub fn seal_identity(bytes: &[u8]) -> Result<Vec<u8>, String> {
    seal_scoped(bytes, b"ORIS_IDENTITY_V1\n", 8192)
}
pub fn open_identity(bytes: &[u8]) -> Result<Vec<u8>, String> {
    open_scoped(bytes, b"ORIS_IDENTITY_V1\n", 8192)
}
pub fn read_control(directory: &std::path::Path) -> Result<Option<String>, String> {
    files::read(&directory.join("control/owner.dpapi"), 65536)?
        .map(|bytes| {
            String::from_utf8(open_scoped(&bytes, b"ORIS_CONTROL_V1\n", 256)?)
                .map_err(|_| "Invalid owner credential text".into())
        })
        .transpose()
}
pub fn ensure_control(directory: &std::path::Path) -> Result<String, String> {
    if let Some(token) = read_control(directory)? {
        return Ok(token);
    }
    let token = format!(
        "oris_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    files::write(
        &directory.join("control/owner.dpapi"),
        &seal_scoped(token.as_bytes(), b"ORIS_CONTROL_V1\n", 256)?,
        None,
    )?;
    Ok(token)
}

pub fn read_legacy_at(root: &std::path::Path, name: &str) -> Result<Option<Vec<u8>>, String> {
    if name.is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
        return Err("Invalid legacy credential identity".into());
    }
    files::validate(root)?;
    if !root.exists() {
        return Ok(None);
    }
    files::owned_path(root, true)?;
    let file = root.join(format!(
        "{}.dpapi",
        hex::encode(Sha256::digest(name.as_bytes()))
    ));
    files::read(&file, LIMIT)?
        .map(|bytes| protect(&bytes, true))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    struct LocalData(std::ffi::OsString);
    impl LocalData {
        fn fixture(path: &std::path::Path) -> Self {
            // The test requires an existing Windows profile setting. Refuse to
            // proceed if its exact environment can not be restored on unwind.
            let old = std::env::var_os("LOCALAPPDATA").expect("Windows profile required");
            unsafe {
                std::env::set_var("LOCALAPPDATA", path);
            }
            Self(old)
        }
    }
    impl Drop for LocalData {
        fn drop(&mut self) {
            unsafe {
                std::env::set_var("LOCALAPPDATA", &self.0);
            }
        }
    }
    #[test]
    #[ignore = "requires real Windows DPAPI and interactive profile; never run against real credentials"]
    fn dpapi_is_compatible_bounded_and_detects_corrupted_ciphertext() {
        let value = b"synthetic fixture only";
        let encrypted = protect(value, false).unwrap();
        assert_ne!(encrypted, value);
        assert_eq!(protect(&encrypted, true).unwrap(), value);
        let mut corrupt = encrypted;
        let last = corrupt.len() - 1;
        corrupt[last] ^= 1;
        assert!(protect(&corrupt, true).is_err());
        assert!(protect(&[], false).is_err());
        let environment = seal_environment(b"").unwrap();
        assert_eq!(open_environment(&environment).unwrap(), b"");
        assert!(open_environment(&protect(b"unversioned document", false).unwrap()).is_err());
    }
    #[test]
    #[ignore = "requires real Windows DPAPI/ACL/rename execution with a synthetic LOCALAPPDATA"]
    fn staged_credentials_restore_ciphertext_and_refuse_external_changes() {
        // Invoke alone: process environment is a fixture boundary, never a user's
        // actual credential root. No existing store is inspected or migrated.
        let root = tempfile::tempdir().unwrap();
        let _environment = LocalData::fixture(root.path());
        assert!(read_protected("fixture").unwrap().is_none());
        assert!(!root.path().join("com.jaydenh.oris").exists());
        write_protected("fixture", b"first").unwrap();
        let target = path("fixture").unwrap();
        let original = files::read(&target, LIMIT).unwrap().unwrap();
        assert!(stage_protected("fixture", Some(b"stale"), Some(b"bad")).is_err());
        stage_protected("fixture", Some(b"first"), Some(b"second"))
            .unwrap()
            .rollback()
            .unwrap();
        assert_eq!(files::read(&target, LIMIT).unwrap().unwrap(), original);
        {
            let _staged = stage_protected("fixture", Some(b"first"), None).unwrap();
        }
        assert_eq!(read_protected("fixture").unwrap().unwrap(), b"first");
        stage_protected("fixture", Some(b"first"), Some(b"second"))
            .unwrap()
            .publish();
        assert_eq!(read_protected("fixture").unwrap().unwrap(), b"second");
        let staged = stage_protected("fixture", Some(b"second"), Some(b"third")).unwrap();
        let changed = files::read(&target, LIMIT).unwrap().unwrap();
        files::write(&target, b"external", Some(&changed)).unwrap();
        assert!(staged.rollback().is_err());
        assert_eq!(files::read(&target, LIMIT).unwrap().unwrap(), b"external");
    }
}
