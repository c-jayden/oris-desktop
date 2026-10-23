// Private, bounded, atomic local files. Never include file contents in errors.
use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

pub fn directory(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
        Ok(_) => return Err("配置目录类型无效；不会跟随符号链接".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
            .map_err(|_| "无法创建配置目录")?,
        Err(_) => return Err("无法检查配置目录".into()),
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|_| "无法限制配置目录权限".into())
}

pub fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    if path
        .parent()
        .and_then(|p| fs::symlink_metadata(p).ok())
        .is_some_and(|m| m.file_type().is_symlink())
    {
        return Err("配置目录不能是符号链接".into());
    }
    let mut file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("无法读取配置文件；请检查权限和文件类型".into()),
    };
    let meta = file.metadata().map_err(|_| "无法检查配置文件")?;
    if !meta.is_file() || meta.len() > limit {
        return Err("配置文件类型或大小异常".into());
    }
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取配置文件失败")?;
    if bytes.len() as u64 > limit {
        return Err("配置文件超过大小限制".into());
    }
    Ok(Some(bytes))
}

pub fn write(path: &Path, bytes: &[u8], expected: Option<&[u8]>) -> Result<(), String> {
    let parent = path.parent().ok_or("配置目录无效")?;
    directory(parent)?;
    if read(path, 8 * 1024 * 1024)?.as_deref() != expected {
        return Err("配置文件已被外部修改；未覆盖，请重新载入后保存".into());
    }
    let temporary = parent.join(format!(".oris-write-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(|_| "无法创建配置临时文件")?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| "写入配置文件失败")?;
        if expected.is_none() {
            use std::os::unix::ffi::OsStrExt;
            let from = std::ffi::CString::new(temporary.as_os_str().as_bytes())
                .map_err(|_| "配置路径无效")?;
            let to =
                std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| "配置路径无效")?;
            if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
                return Err("配置文件已存在或无法发布；未覆盖".into());
            }
        } else {
            if read(path, 8 * 1024 * 1024)?.as_deref() != expected {
                return Err("配置文件已被外部修改；未覆盖".into());
            }
            fs::rename(&temporary, path).map_err(|_| "无法原子替换配置文件")?;
        }
        fs::File::open(parent)
            .and_then(|file| file.sync_all())
            .map_err(|_| "无法同步配置目录".into())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub fn put(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let old = read(path, 8 * 1024 * 1024)?;
    write(path, bytes, old.as_deref())
}

pub fn remove(path: &Path, expected: &[u8]) -> Result<(), String> {
    if read(path, 8 * 1024 * 1024)?.as_deref() != Some(expected) {
        return Err("文件已变更；未删除".into());
    }
    fs::remove_file(path).map_err(|_| "无法删除受管理文件")?;
    fs::File::open(path.parent().ok_or("配置目录无效")?)
        .and_then(|file| file.sync_all())
        .map_err(|_| "无法同步配置目录".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_atomic_files_reject_stale_writes_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        write(&path, b"fixture", None).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(write(&path, b"changed", Some(b"stale")).is_err());
        assert_eq!(read(&path, 99).unwrap().unwrap(), b"fixture");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(read(&link, 99).is_err());
        assert!(write(&link, b"new", None).is_err());
    }
}
