// Migrate only at startup, before config, logging, SQLite or collectors are opened.
use std::{fs, path::{Path, PathBuf}, os::unix::{ffi::OsStrExt, fs::{DirBuilderExt, PermissionsExt}}};
use rusqlite::{Connection, OpenFlags};

pub struct StorageGuard {
    pub directory: PathBuf,
    // Keep the legacy lock for the entire lifetime: older binaries must not dual-write.
    _legacy_lock: fs::File,
    _current_lock: fs::File,
}

fn directory(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(()),
        Ok(_) => Err("ORIS 数据目录不能是符号链接或普通文件。".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(path).map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn copy_tree(source: &Path, target: &Path) -> Result<(), String> {
    directory(target)?;
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if ["instance.lock", "oris.sqlite", "oris.sqlite-wal", "oris.sqlite-shm"].iter().any(|skip| name == *skip) { continue; }
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let to = target.join(name);
        if kind.is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else if kind.is_file() {
            // Destination is a fresh staging directory; secrets are copied, never logged.
            fs::copy(entry.path(), &to).map_err(|e| e.to_string())?;
            fs::set_permissions(&to, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
            fs::File::open(&to).and_then(|file| file.sync_all()).map_err(|e| e.to_string())?;
        } else {
            return Err("旧 ORIS 数据包含符号链接或特殊文件；未迁移，请先检查旧目录。".into());
        }
    }
    fs::File::open(target).and_then(|file| file.sync_all()).map_err(|e| e.to_string())
}

fn snapshot_database(source: &Path, target: &Path) -> Result<(), String> {
    if !source.exists() { return Ok(()); }
    if fs::symlink_metadata(source).map_err(|e| e.to_string())?.file_type().is_symlink() {
        return Err("旧数据库不能是符号链接。".into());
    }
    let original = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    let mut destination = Connection::open(target).map_err(|e| e.to_string())?;
    {
        let backup = rusqlite::backup::Backup::new(&original, &mut destination).map_err(|e| e.to_string())?;
        backup.run_to_completion(128, std::time::Duration::from_millis(10), None).map_err(|e| e.to_string())?;
    }
    let check: String = destination.query_row("PRAGMA quick_check", [], |row| row.get(0)).map_err(|e| e.to_string())?;
    if check != "ok" { return Err("数据库完整性检查失败，旧数据未改动。".into()); }
    drop(destination);
    fs::set_permissions(target, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    fs::File::open(target).and_then(|file| file.sync_all()).map_err(|e| e.to_string())
}

fn publish(stage: &Path, target: &Path) -> Result<(), String> {
    let from = std::ffi::CString::new(stage.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let to = std::ffi::CString::new(target.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // Unlike rename(), this cannot replace an existing directory, even an empty one.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err("~/.oris 已存在或无法完成迁移；未覆盖任何已有目录。".into());
    }
    fs::File::open(target.parent().ok_or("Missing home directory")?).and_then(|file| file.sync_all()).map_err(|e| e.to_string())
}

pub fn prepare(home: &Path) -> Result<StorageGuard, String> {
    if !home.is_absolute() { return Err("Home directory must be absolute".into()); }
    let legacy = home.join("Library/Application Support/com.jaydenh.oris.release");
    let target = home.join(".oris");
    directory(&legacy)?;
    let legacy_lock = crate::instance::acquire_lock(&legacy)
        .map_err(|_| "请先从菜单栏退出已运行的 ORIS，再打开新版；未迁移或修改数据。".to_owned())?;
    if target.try_exists().map_err(|e| e.to_string())? {
        directory(&target)?;
        // Existing data wins. Do not silently hide an old database behind a partial new directory.
        if !target.join("oris.sqlite").exists() && legacy.join("oris.sqlite").exists() {
            return Err("~/.oris 已存在但没有数据库，旧目录仍有数据。请先备份并移开 ~/.oris 后重试自动迁移；不会覆盖或合并。".into());
        }
    } else {
        let stage = home.join(format!(".oris-migration-{}", uuid::Uuid::new_v4()));
        directory(&stage)?;
        let result = (|| {
            copy_tree(&legacy, &stage)?;
            snapshot_database(&legacy.join("oris.sqlite"), &stage.join("oris.sqlite"))?;
            let old_logs = home.join("Library/Logs/com.jaydenh.oris.release");
            if old_logs.is_dir() && !stage.join("logs").exists() {
                if fs::symlink_metadata(&old_logs).map_err(|e| e.to_string())?.file_type().is_symlink() {
                    return Err("旧日志目录是符号链接，未迁移。".into());
                }
                copy_tree(&old_logs, &stage.join("logs"))?;
            }
            fs::write(stage.join("migration.json"), b"{\"layout\":1,\"legacy_preserved\":true}\n").map_err(|e| e.to_string())?;
            fs::File::open(&stage).and_then(|file| file.sync_all()).map_err(|e| e.to_string())?;
            publish(&stage, &target)
        })();
        if result.is_err() { let _ = fs::remove_dir_all(&stage); }
        result?;
    }
    let current_lock = crate::instance::acquire_lock(&target)
        .map_err(|_| "~/.oris 正在使用中，请先退出另一个 ORIS。".to_owned())?;
    Ok(StorageGuard { directory: target, _legacy_lock: legacy_lock, _current_lock: current_lock })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn legacy(home: &Path) -> PathBuf { home.join("Library/Application Support/com.jaydenh.oris.release") }
    fn db(path: &Path, value: &str) -> Connection {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let conn = Connection::open(path).unwrap();
        conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE records(value TEXT);").unwrap();
        conn.execute("INSERT INTO records VALUES (?1)", [value]).unwrap();
        conn
    }
    #[test]
    fn first_install_and_duplicate_instances_are_isolated() {
        let home = tempfile::tempdir().unwrap();
        let guard = prepare(home.path()).unwrap();
        assert!(guard.directory.join("instance.lock").exists());
        assert!(prepare(home.path()).is_err());
        assert!(crate::instance::acquire_lock(&legacy(home.path())).is_err());
        drop(guard);
        assert!(prepare(home.path()).is_ok());
    }
    #[test]
    fn copies_committed_wal_and_config_without_changing_originals() {
        let home = tempfile::tempdir().unwrap();
        let old = legacy(home.path());
        let conn = db(&old.join("oris.sqlite"), "committed-wal");
        fs::write(old.join(".env"), "TEST_ONLY=fixture").unwrap();
        fs::write(old.join("camera-default.json"), "\"fixture-camera\"").unwrap();
        let guard = prepare(home.path()).unwrap();
        let copied = Connection::open(guard.directory.join("oris.sqlite")).unwrap();
        assert_eq!(copied.query_row("SELECT value FROM records", [], |r| r.get::<_, String>(0)).unwrap(), "committed-wal");
        assert_eq!(fs::read(guard.directory.join(".env")).unwrap(), fs::read(old.join(".env")).unwrap());
        assert!(old.join("oris.sqlite").exists());
        assert!(guard.directory.join("camera-default.json").exists());
        drop(conn);
    }
    #[test]
    fn running_legacy_blocks_migration_before_target_creation() {
        let home = tempfile::tempdir().unwrap();
        let _lock = crate::instance::acquire_lock(&legacy(home.path())).unwrap();
        assert!(prepare(home.path()).is_err());
        assert!(!home.path().join(".oris").exists());
    }
    #[test]
    fn existing_target_is_not_overwritten_or_merged() {
        let home = tempfile::tempdir().unwrap();
        let _old = db(&legacy(home.path()).join("oris.sqlite"), "old");
        let current = db(&home.path().join(".oris/oris.sqlite"), "current");
        fs::write(home.path().join(".oris/.env"), "CURRENT=fixture").unwrap();
        let _guard = prepare(home.path()).unwrap();
        assert_eq!(current.query_row("SELECT value FROM records", [], |r| r.get::<_, String>(0)).unwrap(), "current");
        assert_eq!(fs::read_to_string(home.path().join(".oris/.env")).unwrap(), "CURRENT=fixture");
    }
    #[test]
    fn partial_target_and_invalid_legacy_fail_without_data_loss() {
        let home = tempfile::tempdir().unwrap();
        let _old = db(&legacy(home.path()).join("oris.sqlite"), "old");
        fs::create_dir(home.path().join(".oris")).unwrap();
        fs::write(home.path().join(".oris/.env"), "CURRENT=fixture").unwrap();
        assert!(prepare(home.path()).is_err());
        assert_eq!(fs::read_to_string(home.path().join(".oris/.env")).unwrap(), "CURRENT=fixture");
        let corrupt = tempfile::tempdir().unwrap();
        directory(&legacy(corrupt.path())).unwrap();
        fs::write(legacy(corrupt.path()).join("oris.sqlite"), "invalid").unwrap();
        assert!(prepare(corrupt.path()).is_err());
        assert!(!corrupt.path().join(".oris").exists());
        assert_eq!(fs::read_to_string(legacy(corrupt.path()).join("oris.sqlite")).unwrap(), "invalid");
    }
    #[test]
    fn publish_never_replaces_existing_directory() {
        let home = tempfile::tempdir().unwrap();
        let stage = home.path().join("stage");
        let target = home.path().join("target");
        directory(&stage).unwrap(); directory(&target).unwrap();
        fs::write(target.join("keep"), "fixture").unwrap();
        assert!(publish(&stage, &target).is_err());
        assert!(target.join("keep").exists());
    }
}
