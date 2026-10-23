//! Fence one explicitly selected legacy user executable. Never kill by name,
//! enumerate credentials, edit startup entries or execute the selected program.
use super::windows_files;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek, SeekFrom},
    mem::size_of,
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
    },
};
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
pub struct Fence {
    _held: windows_files::ExecutableFence,
    pub executable: PathBuf,
    pub sha256: String,
    can_remove: bool,
}
fn key(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', r"\")
        .to_uppercase()
}
fn stopped(executable: &Path) -> Result<(), String> {
    let expected = key(executable);
    let filename = executable
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Invalid legacy executable name")?;
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err("Legacy process snapshot unavailable".into());
    }
    let snapshot = Handle(snapshot);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    let mut count = 0;
    while found != 0 {
        count += 1;
        if count > 65536 {
            return Err("Process snapshot exceeds its bound".into());
        }
        let length = entry
            .szExeFile
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
        if name.eq_ignore_ascii_case(filename) {
            let process =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID) };
            if process.is_null() {
                return Err(
                    "Matching legacy process cannot be inspected; stop is unconfirmed".into(),
                );
            }
            let process = Handle(process);
            let mut path = vec![0u16; 32768];
            let mut length = path.len() as u32;
            if unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) }
                == 0
            {
                return Err("Matching legacy image cannot be resolved; stop is unconfirmed".into());
            }
            let actual = PathBuf::from(
                String::from_utf16(&path[..length as usize])
                    .map_err(|_| "Invalid legacy process path")?,
            );
            if key(&actual) == expected {
                return Err(
                    "Legacy executable is still running; close that exact app before migration"
                        .into(),
                );
            }
        }
        found = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    if unsafe { GetLastError() } != ERROR_NO_MORE_FILES {
        return Err("Legacy process enumeration was incomplete".into());
    }
    Ok(())
}
impl Fence {
    pub fn signer(&self) -> Result<String, String> {
        super::windows_catalog::signature(&self.executable, &self._held.file)
    }
    pub fn acquire(executable: &Path, expected_hash: Option<&str>) -> Result<Self, String> {
        Self::acquire_mode(executable, expected_hash, false)
    }
    pub fn acquire_for_cleanup(executable: &Path, expected_hash: &str) -> Result<Self, String> {
        Self::acquire_mode(executable, Some(expected_hash), true)
    }
    pub fn remove(self) -> Result<(), String> {
        if !self.can_remove {
            return Err("A legacy preservation fence cannot delete its executable".into());
        }
        windows_files::delete_held(&self._held.file)
    }
    fn acquire_mode(
        executable: &Path,
        expected_hash: Option<&str>,
        can_remove: bool,
    ) -> Result<Self, String> {
        windows_files::validate(executable)?;
        if executable
            .extension()
            .and_then(|value| value.to_str())
            .is_none_or(|value| !value.eq_ignore_ascii_case("exe"))
        {
            return Err("Explicit legacy executable must be a local .exe".into());
        }
        let executable = executable
            .canonicalize()
            .map_err(|_| "Legacy executable must exist")?;
        // Exclusive sharing comes before the process snapshot, closing a new-
        // launch race. A live mapped image is separately checked, never assumed
        // absent merely because a file or data lock could be acquired.
        let mut held = if can_remove {
            windows_files::fence_removal_executable(&executable)?
        } else {
            windows_files::fence_executable(&executable)?
        };
        stopped(&executable)?;
        let mut digest = Sha256::new();
        let mut total = 0u64;
        let mut buffer = [0u8; 65536];
        loop {
            let count = held
                .file
                .read(&mut buffer)
                .map_err(|_| "Cannot identify fenced legacy executable")?;
            if count == 0 {
                break;
            }
            total += count as u64;
            if total > 512 * 1024 * 1024 {
                return Err("Legacy executable exceeds its bound".into());
            }
            digest.update(&buffer[..count]);
        }
        held.file
            .seek(SeekFrom::Start(0))
            .map_err(|_| "Cannot rewind fenced executable")?;
        let sha256 = format!("{:x}", digest.finalize());
        if expected_hash.is_some_and(|expected| expected != sha256) {
            return Err("Legacy executable changed since migration; keep execution stopped".into());
        }
        Ok(Self {
            _held: held,
            executable,
            sha256,
            can_remove,
        })
    }
}
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires isolated Windows process/image sharing semantics; cross-typecheck is not runtime acceptance"]
    fn a_fenced_private_executable_cannot_be_reopened_or_changed() {
        use super::*;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("inert.exe");
        windows_files::write(&path, b"non-runnable synthetic fixture", None).unwrap();
        let fence = Fence::acquire(&path, None).unwrap();
        assert!(std::fs::File::open(&path).is_err());
        assert!(std::fs::remove_file(&path).is_err());
        let hash = fence.sha256.clone();
        drop(fence);
        assert!(Fence::acquire(&path, Some(&hash)).is_ok());
        assert!(Fence::acquire(&path, Some(&"0".repeat(64))).is_err());
    }
}
