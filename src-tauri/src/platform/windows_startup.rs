//! Exact legacy Tauri Run value. Never enumerate startup entries, parse a shell
//! command, or remove values merely because their name resembles ORIS.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[cfg(windows)]
pub const VALUE_NAME: &str = "ORIS Desktop";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunValue {
    pub kind: u32,
    pub bytes: Vec<u8>,
}
impl RunValue {
    fn command(&self) -> Result<String, String> {
        if self.kind != 1
            || self.bytes.len() < 2
            || self.bytes.len() > 32768
            || !self.bytes.len().is_multiple_of(2)
        {
            return Err("Legacy startup must be a bounded REG_SZ value".into());
        }
        let mut units: Vec<u16> = self
            .bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        if units.pop() != Some(0) || units.contains(&0) {
            return Err("Legacy startup string has invalid termination".into());
        }
        let command = String::from_utf16(&units).map_err(|_| "Invalid legacy startup Unicode")?;
        if command.chars().any(char::is_control) || command.contains('%') {
            return Err("Legacy startup contains unsupported expansion/control characters".into());
        }
        Ok(command)
    }
    pub fn matches_executable(&self, executable: &str) -> Result<(), String> {
        // The captured Tauri plugin had no startup args. auto-launch 0.5 writes
        // '<current_exe> ' without quoting. Also allow a quoted exact path,
        // but no switch, shell fragment, environment expansion or path prefix.
        let executable = executable.strip_prefix(r"\\?\").unwrap_or(executable);
        let command = self.command()?;
        let command = command.trim_end_matches(' ');
        if command.eq_ignore_ascii_case(executable)
            || command.eq_ignore_ascii_case(&format!("\"{executable}\""))
        {
            Ok(())
        } else {
            Err("Legacy Run value does not name only the selected executable".into())
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub schema: u32,
    pub user_sid: String,
    pub executable: PathBuf,
    pub executable_sha256: String,
    pub before: Option<RunValue>,
}
impl Snapshot {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != 1
            || !self.executable.is_absolute()
            || !self.user_sid.starts_with("S-1-")
            || self.user_sid.len() > 184
            || !self.user_sid[2..]
                .bytes()
                .all(|v| v.is_ascii_digit() || v == b'-')
            || self.executable_sha256.len() != 64
            || !self
                .executable_sha256
                .bytes()
                .all(|v| v.is_ascii_digit() || matches!(v, b'a'..=b'f'))
        {
            return Err("Invalid legacy startup snapshot identity".into());
        }
        if let Some(value) = &self.before {
            value.matches_executable(
                self.executable
                    .to_str()
                    .ok_or("Legacy path must be Unicode")?,
            )?;
        }
        Ok(())
    }
    fn remove_required(&self, current: Option<&RunValue>) -> Result<bool, String> {
        self.validate()?;
        match current {
            None => Ok(false), // Also covers a prior successful commit with lost reply.
            Some(value) if self.before.as_ref() == Some(value) => Ok(true),
            _ => Err("Legacy startup changed after capture; no value was removed".into()),
        }
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE,
        },
        Storage::FileSystem::{CommitTransaction, CreateTransaction},
        System::Registry::{
            RegCloseKey, RegDeleteValueW, RegOpenCurrentUser, RegOpenKeyExW, RegOpenKeyTransactedW,
            RegQueryValueExW, HKEY, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_64KEY,
        },
    };
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
    struct Transaction(HANDLE);
    impl Drop for Transaction {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }
    fn key_at(path: &str, transaction: Option<&Transaction>) -> Result<Option<Key>, String> {
        let mut root = ptr::null_mut();
        let access = KEY_QUERY_VALUE
            | if transaction.is_some() {
                KEY_SET_VALUE
            } else {
                0
            };
        if unsafe { RegOpenCurrentUser(access, &mut root) } != ERROR_SUCCESS {
            return Err("Current user's registry is unavailable".into());
        }
        let root = Key(root);
        let mut key = ptr::null_mut();
        let subkey = wide(path);
        let status = unsafe {
            match transaction {
                Some(transaction) => RegOpenKeyTransactedW(
                    root.0,
                    subkey.as_ptr(),
                    0,
                    access | KEY_WOW64_64KEY,
                    &mut key,
                    transaction.0,
                    ptr::null(),
                ),
                None => RegOpenKeyExW(
                    root.0,
                    subkey.as_ptr(),
                    0,
                    access | KEY_WOW64_64KEY,
                    &mut key,
                ),
            }
        };
        match status {
            ERROR_SUCCESS => Ok(Some(Key(key))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            _ => Err("Legacy startup lookup failed; absence is unconfirmed".into()),
        }
    }
    fn read(key: Option<&Key>) -> Result<Option<RunValue>, String> {
        let Some(key) = key else {
            return Ok(None);
        };
        let name = wide(VALUE_NAME);
        let (mut kind, mut size) = (0, 32768u32);
        let mut bytes = vec![0u8; size as usize];
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                ptr::null(),
                &mut kind,
                bytes.as_mut_ptr(),
                &mut size,
            )
        };
        match status {
            ERROR_FILE_NOT_FOUND => Ok(None),
            ERROR_SUCCESS if size <= 32768 => {
                bytes.truncate(size as usize);
                Ok(Some(RunValue { kind, bytes }))
            }
            _ => Err("Legacy startup read failed or exceeded its bound".into()),
        }
    }
    pub fn capture(fence: &super::super::windows_legacy::Fence) -> Result<Snapshot, String> {
        let snapshot = Snapshot {
            schema: 1,
            user_sid: super::super::windows_security::current_identity()?.user_sid,
            executable: fence.executable.clone(),
            executable_sha256: fence.sha256.clone(),
            before: read(key_at(RUN, None)?.as_ref())?,
        };
        snapshot.validate()?;
        Ok(snapshot)
    }
    pub(super) fn remove_locked(snapshot: &Snapshot) -> Result<bool, String> {
        remove_at(snapshot, RUN)
    }
    fn remove_at(snapshot: &Snapshot, path: &str) -> Result<bool, String> {
        snapshot.validate()?;
        if snapshot.user_sid != super::super::windows_security::current_identity()?.user_sid {
            return Err("Legacy startup belongs to another user".into());
        }
        let handle = unsafe {
            CreateTransaction(ptr::null_mut(), ptr::null_mut(), 0, 0, 0, 5000, ptr::null())
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err("Registry transaction unavailable; startup was not changed".into());
        }
        let transaction = Transaction(handle);
        let key = key_at(path, Some(&transaction))?;
        let current = read(key.as_ref())?;
        let remove = snapshot.remove_required(current.as_ref())?;
        if remove {
            let status = unsafe {
                RegDeleteValueW(
                    key.as_ref().ok_or("Run key disappeared")?.0,
                    wide(VALUE_NAME).as_ptr(),
                )
            };
            if status != ERROR_SUCCESS {
                return Err(
                    "Exact legacy startup deletion failed; transaction not committed".into(),
                );
            }
        }
        if unsafe { CommitTransaction(transaction.0) } == 0 {
            return Err(
                "Startup transaction conflicted or failed; reconcile before activation".into(),
            );
        }
        // No later operation is performed through this transacted key.
        drop(key);
        drop(transaction);
        Ok(remove)
    }
    pub fn require_absent() -> Result<(), String> {
        if read(key_at(RUN, None)?.as_ref())?.is_some() {
            return Err("An unmanaged legacy ORIS Run value remains; select its exact old owner before cutover".into());
        }
        Ok(())
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::System::Registry::{
            RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, KEY_ALL_ACCESS,
            REG_OPTION_NON_VOLATILE,
        };
        struct Fixture {
            root: Key,
            path: String,
            key: Option<Key>,
        }
        impl Drop for Fixture {
            fn drop(&mut self) {
                drop(self.key.take());
                let status = unsafe { RegDeleteTreeW(self.root.0, wide(&self.path).as_ptr()) };
                if !std::thread::panicking() {
                    assert_eq!(
                        status, ERROR_SUCCESS,
                        "Private registry fixture cleanup failed"
                    );
                }
            }
        }
        #[test]
        #[ignore = "requires Windows native registry transactions; writes only a UUID test key, never the real Run key"]
        fn native_transaction_preserves_intervening_values_and_reconciles_absence() {
            let mut root = ptr::null_mut();
            assert_eq!(
                unsafe { RegOpenCurrentUser(KEY_ALL_ACCESS, &mut root) },
                ERROR_SUCCESS
            );
            let root = Key(root);
            let path = format!(r"Software\ORIS-Refactor-Test\{}", uuid::Uuid::new_v4());
            let mut key = ptr::null_mut();
            let mut disposition = 0;
            assert_eq!(
                unsafe {
                    RegCreateKeyExW(
                        root.0,
                        wide(&path).as_ptr(),
                        0,
                        ptr::null(),
                        REG_OPTION_NON_VOLATILE,
                        KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY,
                        ptr::null(),
                        &mut key,
                        &mut disposition,
                    )
                },
                ERROR_SUCCESS
            );
            let fixture = Fixture {
                root,
                path,
                key: Some(Key(key)),
            };
            let executable = std::env::current_exe().unwrap().canonicalize().unwrap();
            let command = executable.to_str().unwrap();
            let command = command.strip_prefix(r"\\?\").unwrap_or(command);
            let before = RunValue {
                kind: 1,
                bytes: format!("{command} ")
                    .encode_utf16()
                    .chain(Some(0))
                    .flat_map(u16::to_le_bytes)
                    .collect(),
            };
            let snapshot = Snapshot {
                schema: 1,
                user_sid: super::super::super::windows_security::current_identity()
                    .unwrap()
                    .user_sid,
                executable,
                executable_sha256: "a".repeat(64),
                before: Some(before.clone()),
            };
            let write = |raw: &RunValue| {
                assert_eq!(
                    unsafe {
                        RegSetValueExW(
                            fixture.key.as_ref().unwrap().0,
                            wide(VALUE_NAME).as_ptr(),
                            0,
                            raw.kind,
                            raw.bytes.as_ptr(),
                            raw.bytes.len() as u32,
                        )
                    },
                    ERROR_SUCCESS
                );
            };
            write(&before);
            let changed = RunValue {
                kind: 3,
                bytes: vec![7, 8, 9],
            };
            write(&changed);
            assert!(remove_at(&snapshot, &fixture.path).is_err());
            assert_eq!(read(fixture.key.as_ref()).unwrap(), Some(changed));
            write(&before);
            assert!(remove_at(&snapshot, &fixture.path).unwrap());
            assert_eq!(read(fixture.key.as_ref()).unwrap(), None);
            assert!(!remove_at(&snapshot, &fixture.path).unwrap());
        }
    }
}
#[cfg(windows)]
pub use native::{capture, require_absent};
#[cfg(windows)]
pub(super) fn remove_under_legacy_lock(
    snapshot: &Snapshot,
    fence: &super::windows_legacy::Fence,
) -> Result<bool, String> {
    if snapshot.executable != fence.executable || snapshot.executable_sha256 != fence.sha256 {
        return Err("Legacy startup snapshot differs from the held executable fence".into());
    }
    // Retain the caller's image exclusion through registry commit. Acquiring
    // another exclusive image handle here would conflict with that same fence.
    native::remove_locked(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn value(command: &str) -> RunValue {
        RunValue {
            kind: 1,
            bytes: command
                .encode_utf16()
                .chain(Some(0))
                .flat_map(u16::to_le_bytes)
                .collect(),
        }
    }
    #[test]
    fn only_exact_legacy_executable_with_no_arguments_is_accepted() {
        let path = r"C:\Users\Test user\ORIS\oris-desktop.exe";
        for command in [
            format!("{path} "),
            format!("\"{path}\""),
            path.to_ascii_lowercase(),
        ] {
            value(&command).matches_executable(path).unwrap();
        }
        value(&format!("{path} "))
            .matches_executable(&format!(r"\\?\{path}"))
            .unwrap();
        for command in [
            format!("{path} --other-data"),
            format!("{path}.other"),
            format!("cmd /c {path}"),
            format!("%LOCALAPPDATA%\\{path}"),
            format!(" {path}"),
            format!("{path}\0other"),
        ] {
            assert!(
                value(&command).matches_executable(path).is_err(),
                "{command:?}"
            );
        }
    }
    #[test]
    fn malformed_or_expandable_registry_values_cannot_be_removed() {
        for bytes in [
            vec![],
            vec![0],
            vec![65, 0],
            vec![0, 216, 0, 0],
            vec![0, 0, 0, 0],
        ] {
            assert!(RunValue { kind: 1, bytes }.command().is_err());
        }
        let mut raw = value(r"C:\ORIS\oris.exe");
        raw.kind = 2;
        assert!(raw.command().is_err());
    }
    #[test]
    fn removal_is_exact_and_recovery_does_not_adopt_a_new_value() {
        let executable = PathBuf::from(if cfg!(windows) {
            r"C:\ORIS\oris.exe"
        } else {
            "/fixture/oris.exe"
        });
        let before = value(executable.to_str().unwrap());
        let mut snapshot = Snapshot {
            schema: 1,
            user_sid: "S-1-5-21-123".into(),
            executable,
            executable_sha256: "a".repeat(64),
            before: Some(before.clone()),
        };
        assert!(snapshot.remove_required(Some(&before)).unwrap());
        assert!(!snapshot.remove_required(None).unwrap());
        assert!(snapshot.remove_required(Some(&value("other"))).is_err());
        snapshot.before = None;
        assert!(!snapshot.remove_required(None).unwrap());
        assert!(snapshot.remove_required(Some(&before)).is_err());
    }
}
