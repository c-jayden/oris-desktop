//! Local private files for the Windows user-session host. No junction traversal,
//! inherited public ACL, plaintext diagnostic or overwrite-on-create fallback.
use super::windows_security::{current_identity, Descriptor};
use std::{
    fs::File,
    io::{Read, Write},
    mem::{size_of, zeroed},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{
        GetLastError, LocalFree, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
        GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::{GetSecurityInfo, SetSecurityInfo, SE_FILE_OBJECT},
        EqualSid, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner, DACL_SECURITY_INFORMATION,
        OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    },
    Storage::FileSystem::*,
};

const READ_CONTROL: u32 = 0x00020000;
const WRITE_DAC: u32 = 0x00040000;
const DELETE: u32 = 0x00010000;
const MAX_FILE: u64 = 8 * 1024 * 1024;
fn wide(path: &Path) -> Result<Vec<u16>, String> {
    validate(path)?;
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) || value.len() > 32760 {
        return Err("Invalid private file path".into());
    }
    value.push(0);
    Ok(value)
}
pub fn validate(path: &Path) -> Result<(), String> {
    let mut components = path.components();
    if !matches!(components.next(),Some(Component::Prefix(prefix)) if matches!(prefix.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        || !matches!(components.next(), Some(Component::RootDir))
    {
        return Err("Private storage requires an absolute local drive path".into());
    }
    for component in components {
        let Component::Normal(name) = component else {
            return Err("Private storage path must be normalized".into());
        };
        let name = name.to_string_lossy();
        let base = name.split('.').next().unwrap_or("").to_ascii_uppercase();
        if name.is_empty()
            || name.ends_with(['.', ' '])
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
            || matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((base.starts_with("COM") || base.starts_with("LPT"))
                && base.len() == 4
                && matches!(base.as_bytes()[3], b'1'..=b'9'))
        {
            return Err("Private storage path contains an unsupported name".into());
        }
    }
    Ok(())
}
fn descriptor() -> Result<Descriptor, String> {
    let owner = current_identity()?.user_sid;
    Descriptor::new(&format!("O:{owner}D:P(A;OICI;FA;;;{owner})"))
}
fn info(file: &File, directory: bool) -> Result<BY_HANDLE_FILE_INFORMATION, String> {
    let mut info = unsafe { zeroed::<BY_HANDLE_FILE_INFORMATION>() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) } == 0 {
        return Err("Cannot inspect private file".into());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || (!directory && info.nNumberOfLinks != 1)
    {
        return Err("Private path is a reparse point, hard link or unexpected file type".into());
    }
    Ok(info)
}
fn verify_owner(file: &File, descriptor: &Descriptor) -> Result<(), String> {
    let mut owner = ptr::null_mut();
    let mut allocated = ptr::null_mut();
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle().cast(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut allocated,
        )
    };
    if status != 0 {
        return Err("Cannot inspect private file ownership".into());
    }
    let mut expected_owner = ptr::null_mut();
    let mut defaulted = 0;
    let matches = unsafe {
        GetSecurityDescriptorOwner(descriptor.pointer(), &mut expected_owner, &mut defaulted) != 0
            && EqualSid(owner, expected_owner) != 0
    };
    unsafe {
        LocalFree(allocated);
    }
    if !matches {
        return Err("Private file belongs to another Windows user".into());
    }
    Ok(())
}
fn secure(file: &File, descriptor: &Descriptor) -> Result<(), String> {
    verify_owner(file, descriptor)?;
    let (mut present, mut defaulted, mut acl) = (0, 0, ptr::null_mut());
    if unsafe {
        GetSecurityDescriptorDacl(descriptor.pointer(), &mut present, &mut acl, &mut defaulted)
    } == 0
        || present == 0
        || acl.is_null()
    {
        return Err("Private file ACL unavailable".into());
    }
    if unsafe {
        SetSecurityInfo(
            file.as_raw_handle().cast(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            acl,
            ptr::null_mut(),
        )
    } != 0
    {
        return Err("Cannot restrict private file ACL".into());
    }
    Ok(())
}
fn open(
    path: &Path,
    access: u32,
    share: u32,
    creation: u32,
    descriptor: Option<&Descriptor>,
) -> Result<Option<File>, String> {
    let path = wide(path)?;
    let attributes = descriptor.map(Descriptor::attributes);
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            share,
            attributes.as_ref().map_or(ptr::null(), |value| value),
            creation,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        if creation == OPEN_EXISTING && matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
        {
            return Ok(None);
        }
        return Err("Cannot open private file; access, type or sharing conflict".into());
    }
    Ok(Some(unsafe { File::from_raw_handle(handle.cast()) }))
}
// Keep each ancestor open without delete sharing until the operation completes.
// This prevents a directory/junction swap between validation and file access.
fn parents(path: &Path) -> Result<Vec<File>, String> {
    validate(path)?;
    let mut result = vec![];
    let mut cursor = PathBuf::new();
    for component in path.components() {
        cursor.push(component.as_os_str());
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        let file = open(
            &cursor,
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            OPEN_EXISTING,
            None,
        )?
        .ok_or("Private parent directory unavailable")?;
        info(&file, true)?;
        result.push(file);
    }
    Ok(result)
}
pub fn directory(path: &Path) -> Result<(), String> {
    validate(path)?;
    let descriptor = descriptor()?;
    if let Some(parent) = path.parent() {
        if !parent.exists() {
            directory(parent)?;
        }
        let _parents = parents(parent)?;
        let target = wide(path)?;
        if unsafe { CreateDirectoryW(target.as_ptr(), &descriptor.attributes()) } == 0
            && unsafe { GetLastError() } != ERROR_ALREADY_EXISTS
        {
            return Err("Cannot create private directory".into());
        }
        let file = open(
            path,
            FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            OPEN_EXISTING,
            None,
        )?
        .ok_or("Private directory unavailable")?;
        info(&file, true)?;
        secure(&file, &descriptor)?;
        return Ok(());
    }
    Err("A drive root cannot be used as private storage".into())
}
fn opened(path: &Path, share: u32, extra: u32) -> Result<Option<File>, String> {
    let Some(file) = open(
        path,
        GENERIC_READ | READ_CONTROL | WRITE_DAC | extra,
        share,
        OPEN_EXISTING,
        None,
    )?
    else {
        return Ok(None);
    };
    info(&file, false)?;
    secure(&file, &descriptor()?)?;
    Ok(Some(file))
}
fn bytes(file: &mut File, limit: u64) -> Result<Vec<u8>, String> {
    if file
        .metadata()
        .map_err(|_| "Cannot inspect private file")?
        .len()
        > limit
    {
        return Err("Private file exceeds its size bound".into());
    }
    let mut bytes = vec![];
    Read::by_ref(file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read private file")?;
    if bytes.len() as u64 > limit {
        return Err("Private file exceeds its size bound".into());
    }
    Ok(bytes)
}
pub fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    validate(path)?;
    let parent = path.parent().ok_or("Invalid private directory")?;
    match std::fs::symlink_metadata(parent) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Cannot inspect private directory".into()),
        Ok(_) => {}
    }
    let _parents = parents(parent)?;
    opened(path, FILE_SHARE_READ, 0)?
        .map(|mut file| bytes(&mut file, limit.min(MAX_FILE)))
        .transpose()
}
pub fn write(path: &Path, value: &[u8], expected: Option<&[u8]>) -> Result<(), String> {
    if value.len() as u64 > MAX_FILE {
        return Err("Private file exceeds its size bound".into());
    }
    let parent = path.parent().ok_or("Invalid private directory")?;
    directory(parent)?;
    let _parents = parents(parent)?;
    let mut previous = opened(path, FILE_SHARE_READ | FILE_SHARE_DELETE, 0)?;
    let before = previous
        .as_mut()
        .map(|file| bytes(file, MAX_FILE))
        .transpose()?;
    if before.as_deref() != expected {
        return Err("Private file changed externally; reload before saving".into());
    }
    let temporary = parent.join(format!(".oris-write-{}", uuid::Uuid::new_v4()));
    let descriptor = descriptor()?;
    let result = (|| {
        let mut file = open(
            &temporary,
            GENERIC_READ | GENERIC_WRITE,
            0,
            CREATE_NEW,
            Some(&descriptor),
        )?
        .ok_or("Cannot create private temporary file")?;
        info(&file, false)?;
        file.write_all(value)
            .and_then(|_| file.sync_all())
            .map_err(|_| "Cannot persist private file")?;
        drop(file);
        // Move preserves the replacement's protected DACL. ReplaceFile would merge
        // the old DACL, including any inherited access from a legacy installation.
        let from = wide(&temporary)?;
        let to = wide(path)?;
        let flags = MOVEFILE_WRITE_THROUGH
            | if expected.is_some() {
                MOVEFILE_REPLACE_EXISTING
            } else {
                0
            };
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } == 0 {
            return Err("Private file publication failed; inspect state before retrying".into());
        }
        Ok(())
    })();
    drop(previous);
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}
pub fn put(path: &Path, value: &[u8]) -> Result<(), String> {
    let previous = read(path, MAX_FILE)?;
    write(path, value, previous.as_deref())
}
pub fn remove(path: &Path, expected: &[u8]) -> Result<(), String> {
    let _parents = parents(path.parent().ok_or("Invalid private directory")?)?;
    let mut file = opened(path, FILE_SHARE_READ | FILE_SHARE_DELETE, DELETE)?
        .ok_or("Private file changed; nothing removed")?;
    if bytes(&mut file, MAX_FILE)? != expected {
        return Err("Private file changed; nothing removed".into());
    }
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle().cast(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        return Err("Cannot remove private file".into());
    }
    Ok(())
}
/// Shell metadata lives in user-owned shared folders. Do not replace their
/// inherited ACLs with the private business-storage ACL.
pub fn read_shared_metadata(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    let parent = path.parent().ok_or("Shell metadata parent unavailable")?;
    if !parent.exists() {
        return Ok(None);
    }
    owned_path(parent, true)?;
    let _parents = parents(parent)?;
    let Some(mut file) = open(
        path,
        GENERIC_READ | READ_CONTROL,
        FILE_SHARE_READ,
        OPEN_EXISTING,
        None,
    )?
    else {
        return Ok(None);
    };
    info(&file, false)?;
    verify_owner(&file, &descriptor()?)?;
    bytes(&mut file, limit.min(65536)).map(Some)
}
pub fn replace_shared_metadata(
    path: &Path,
    value: &[u8],
    expected: Option<&[u8]>,
) -> Result<(), String> {
    if value.len() > 65536 || expected.is_some_and(|v| v.len() > 65536) {
        return Err("Shell metadata exceeds its bound".into());
    }
    let parent = path.parent().ok_or("Shell metadata parent unavailable")?;
    owned_path(parent, true)?;
    let _parents = parents(parent)?;
    let (mut file, created) = if let Some(file) = open(
        path,
        GENERIC_READ | GENERIC_WRITE | READ_CONTROL | DELETE,
        0,
        OPEN_EXISTING,
        None,
    )? {
        (file, false)
    } else {
        if expected.is_some() {
            return Err("Captured shell metadata disappeared; not recreated".into());
        }
        (
            open(
                path,
                GENERIC_READ | GENERIC_WRITE | READ_CONTROL | DELETE,
                0,
                CREATE_NEW,
                None,
            )?
            .ok_or("Cannot create shell metadata")?,
            true,
        )
    };
    info(&file, false)?;
    verify_owner(&file, &descriptor()?)?;
    let before = bytes(&mut file, 65536)?;
    if !created && expected != Some(before.as_slice()) {
        return Err("Shell metadata changed; not replaced".into());
    }
    use std::io::{Seek, SeekFrom};
    let write = |file: &mut File, bytes: &[u8]| -> std::io::Result<()> {
        file.seek(SeekFrom::Start(0))?;
        file.set_len(0)?;
        file.write_all(bytes)?;
        file.sync_all()
    };
    if write(&mut file, value).is_err() {
        if created {
            let _ = delete_held(&file);
        } else {
            let _ = write(&mut file, &before);
        }
        return Err(
            "Shell metadata write failed; captured bytes remain in the recovery journal".into(),
        );
    }
    Ok(())
}
pub fn remove_shared_metadata(path: &Path, expected: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("Shell metadata parent unavailable")?;
    if !parent.exists() {
        return Ok(());
    }
    owned_path(parent, true)?;
    let _parents = parents(parent)?;
    let Some(mut file) = open(
        path,
        GENERIC_READ | READ_CONTROL | DELETE,
        0,
        OPEN_EXISTING,
        None,
    )?
    else {
        return Ok(());
    };
    info(&file, false)?;
    verify_owner(&file, &descriptor()?)?;
    if bytes(&mut file, 65536)? != expected {
        return Err("Shell metadata changed; not removed".into());
    }
    delete_held(&file)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_normalized_local_drive_paths_are_accepted() {
        for valid in [r"C:\fixture\file", r"\\?\C:\fixture\file"] {
            assert!(validate(Path::new(valid)).is_ok());
        }
        for invalid in [
            r"\\server\share\file",
            r"C:\fixture\..\file",
            r"C:\fixture\file:stream",
            r"C:\fixture\NUL",
            r"C:\fixture\COM1.txt",
            r"C:\fixture\file.",
            r"C:relative",
        ] {
            assert!(validate(Path::new(invalid)).is_err(), "{invalid}");
        }
    }
    #[test]
    #[ignore = "requires real interactive Windows NTFS ACL/rename execution"]
    fn private_files_reject_stale_replacement_and_reparse_points() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("private");
        directory(&dir).unwrap();
        let path = dir.join("value");
        write(&path, b"first", None).unwrap();
        assert!(write(&path, b"second", None).is_err());
        assert!(write(&path, b"second", Some(b"stale")).is_err());
        assert_eq!(read(&path, 10).unwrap().unwrap(), b"first");
        write(&path, b"second", Some(b"first")).unwrap();
        assert_eq!(read(&path, 10).unwrap().unwrap(), b"second");
        assert!(remove(&path, b"first").is_err());
        remove(&path, b"second").unwrap();
        assert!(read(&path, 10).unwrap().is_none());
        let target = dir.join("target");
        write(&target, b"keep", None).unwrap();
        let link = dir.join("link");
        if std::os::windows::fs::symlink_file(&target, &link).is_ok() {
            assert!(read(&link, 10).is_err());
            assert!(write(&link, b"bad", Some(b"keep")).is_err());
            assert_eq!(read(&target, 10).unwrap().unwrap(), b"keep");
        }
    }
}

/// The open lock file and every ancestor stay unrenamable until this owner exits.
/// No inherited handle, truncation or unlink is used to claim an existing owner.
pub struct DataLock {
    _file: File,
    _parents: Vec<File>,
}
pub fn exclusive_lock(directory_path: &Path) -> Result<DataLock, String> {
    named_lock(directory_path, "instance.lock")
}
pub fn installation_lock(directory_path: &Path) -> Result<DataLock, String> {
    named_lock(directory_path, "windows-install.lock")
}
fn named_lock(directory_path: &Path, name: &str) -> Result<DataLock, String> {
    directory(directory_path)?;
    let parents = parents(directory_path)?;
    let descriptor = descriptor()?;
    let file = open(
        &directory_path.join(name),
        GENERIC_READ | GENERIC_WRITE | READ_CONTROL | WRITE_DAC,
        0,
        OPEN_ALWAYS,
        Some(&descriptor),
    )?
    .ok_or("Cannot open executor lock")?;
    info(&file, false)?;
    secure(&file, &descriptor)?;
    Ok(DataLock {
        _file: file,
        _parents: parents,
    })
}
pub fn append(path: &Path) -> Result<File, String> {
    let parent = path.parent().ok_or("Invalid log directory")?;
    directory(parent)?;
    let _parents = parents(parent)?;
    let descriptor = descriptor()?;
    let file = open(
        path,
        FILE_APPEND_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        OPEN_ALWAYS,
        Some(&descriptor),
    )?
    .ok_or("Cannot open private log")?;
    info(&file, false)?;
    secure(&file, &descriptor)?;
    Ok(file)
}
pub fn truncate_log(path: &Path) -> Result<(), String> {
    let _parents = parents(path.parent().ok_or("Invalid log directory")?)?;
    if let Some(file) = open(
        path,
        GENERIC_WRITE | READ_CONTROL | WRITE_DAC,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        OPEN_EXISTING,
        None,
    )? {
        info(&file, false)?;
        secure(&file, &descriptor()?)?;
        file.set_len(0).map_err(|_| "Cannot trim private log")?;
    }
    Ok(())
}

pub fn inspect_directory(path: &Path) -> Result<(), String> {
    parents(path).map(|_| ())
}

/// Inspect a live SQLite/config path without reading its contents or changing ACLs.
pub fn inspect_data_path(path: &Path, is_directory: bool) -> Result<(), String> {
    if let Some(file) = open(
        path,
        FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        OPEN_EXISTING,
        None,
    )? {
        info(&file, is_directory)?;
    }
    Ok(())
}
#[cfg(test)]
mod owner_lock_tests {
    use super::*;
    #[test]
    #[ignore = "requires real Windows sharing/ACL semantics in an isolated interactive logon"]
    fn owner_lock_prevents_a_second_executor_and_directory_or_lock_replacement() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let first = exclusive_lock(&data).unwrap();
        assert!(exclusive_lock(&data).is_err());
        assert!(std::fs::rename(&data, root.path().join("moved")).is_err());
        assert!(std::fs::remove_file(data.join("instance.lock")).is_err());
        drop(first);
        assert!(exclusive_lock(&data).is_ok());
    }
}

/// Recovery ownership/type checks do not change the existing source ACL.
pub fn owned_path(path: &Path, is_directory: bool) -> Result<(), String> {
    let _parents = parents(path.parent().ok_or("Recovery path parent unavailable")?)?;
    let file = open(
        path,
        FILE_READ_ATTRIBUTES | READ_CONTROL,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        OPEN_EXISTING,
        None,
    )?
    .ok_or("Recovery path unavailable")?;
    info(&file, is_directory)?;
    verify_owner(&file, &descriptor()?)
}
pub fn protect_copy(path: &Path) -> Result<(), String> {
    let _parents = parents(path.parent().ok_or("Backup parent unavailable")?)?;
    let file = open(
        path,
        FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        OPEN_EXISTING,
        None,
    )?
    .ok_or("Backup file unavailable")?;
    info(&file, false)?;
    secure(&file, &descriptor()?)
}

/// Hold a specifically selected old executable without allowing another read,
/// execute, write or delete open. The caller also checks existing processes.
pub struct ExecutableFence {
    pub file: File,
    _parents: Vec<File>,
}
pub fn fence_executable(path: &Path) -> Result<ExecutableFence, String> {
    executable_fence(path, 0)
}
pub fn fence_removal_executable(path: &Path) -> Result<ExecutableFence, String> {
    executable_fence(path, DELETE)
}
fn executable_fence(path: &Path, extra: u32) -> Result<ExecutableFence, String> {
    let parents = parents(
        path.parent()
            .ok_or("Legacy executable parent unavailable")?,
    )?;
    let file = open(
        path,
        GENERIC_READ | READ_CONTROL | extra,
        0,
        OPEN_EXISTING,
        None,
    )?
    .ok_or("Legacy executable unavailable; exclusion is unconfirmed")?;
    info(&file, false)?;
    verify_owner(&file, &descriptor()?)?;
    Ok(ExecutableFence {
        file,
        _parents: parents,
    })
}
pub fn delete_held(file: &File) -> Result<(), String> {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle().cast(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        return Err("Verified code file is busy or could not be removed".into());
    }
    Ok(())
}
pub fn remove_hashed_code(
    path: &Path,
    expected_sha256: &str,
    expected_bytes: u64,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    if expected_bytes > 512 * 1024 * 1024 || expected_sha256.len() != 64 {
        return Err("Code removal proof exceeds its bound".into());
    }
    let _parents = parents(path.parent().ok_or("Code parent unavailable")?)?;
    let Some(mut file) = open(
        path,
        GENERIC_READ | READ_CONTROL | DELETE,
        0,
        OPEN_EXISTING,
        None,
    )?
    else {
        return Ok(());
    };
    let metadata = info(&file, false)?;
    verify_owner(&file, &descriptor()?)?;
    let size = ((metadata.nFileSizeHigh as u64) << 32) | metadata.nFileSizeLow as u64;
    if size != expected_bytes {
        return Err("Code file size changed; not removed".into());
    }
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    let mut count = 0u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| "Cannot verify code removal digest")?;
        if read == 0 {
            break;
        }
        count += read as u64;
        if count > expected_bytes {
            return Err("Code file grew; not removed".into());
        }
        hash.update(&buffer[..read]);
    }
    if count != expected_bytes || format!("{:x}", hash.finalize()) != expected_sha256 {
        return Err("Code digest changed; not removed".into());
    }
    delete_held(&file)
}
