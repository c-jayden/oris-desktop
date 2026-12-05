//! Offline installation preparation. It never runs collectors, models, audio or
//! scripts, and never restores an old snapshot over current business data.
use super::{db::Database, env_file::EnvStore, private_files, replay_fence};
use rusqlite::{types::ValueRef, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
#[cfg(unix)]
use std::{
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Component,
};
#[cfg(unix)]
pub struct OwnerLock {
    _data: fs::File,
    directory: PathBuf,
}
#[cfg(windows)]
pub struct OwnerLock {
    _data: crate::platform::windows_files::DataLock,
    _executable: crate::platform::windows_legacy::Fence,
}
#[cfg(windows)]
impl OwnerLock {
    pub(crate) fn executable(&self) -> &crate::platform::windows_legacy::Fence {
        &self._executable
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub schema: u32,
    pub phase: String,
    pub database_id: String,
    pub backup: PathBuf,
    pub prepared_at: i64,
    pub contract: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_data_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_executable: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_executable_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_source_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_credentials_dir: Option<PathBuf>,
}
#[derive(Debug, Serialize)]
pub struct Report {
    pub phase: String,
    pub database_id: String,
    pub backup: PathBuf,
    pub preserved_rows: usize,
    pub durable_revision: u64,
    pub workers_started: bool,
}
#[derive(Serialize)]
struct BackupManifest {
    schema: u32,
    created_at: i64,
    files: BTreeMap<String, String>,
}

pub fn path(path: &Path, regular: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        crate::platform::windows_files::validate(path)?;
        if !regular {
            crate::platform::windows_files::inspect_directory(path)?;
        }
        crate::platform::windows_files::owned_path(path, !regular)
    }
    #[cfg(unix)]
    {
        if !path.is_absolute() {
            return Err("Recovery paths must be absolute".into());
        }
        let mut current = PathBuf::new();
        for component in path.components() {
            match component {
                Component::RootDir | Component::Normal(_) => current.push(component.as_os_str()),
                _ => return Err("Recovery paths cannot contain aliases".into()),
            }
            let metadata = fs::symlink_metadata(&current)
                .map_err(|_| "Recovery path is missing or inaccessible")?;
            if metadata.file_type().is_symlink() {
                return Err("Recovery paths cannot follow symbolic links".into());
            }
        }
        let metadata = fs::metadata(path).map_err(|_| "Cannot inspect recovery path")?;
        if metadata.uid() != unsafe { libc::geteuid() }
            || regular && (!metadata.is_file() || metadata.nlink() != 1)
            || !regular && !metadata.is_dir()
        {
            return Err("Recovery path has unsafe ownership/type or hard links".into());
        }
        Ok(())
    }
}
fn sync_directory(directory: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        fs::File::open(directory)
            .and_then(|file| file.sync_all())
            .map_err(|_| "Cannot sync recovery directory".into())
    }
    #[cfg(windows)]
    {
        let _ = directory;
        Ok(())
    }
}
pub(crate) fn sync_copied_file(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let file = fs::OpenOptions::new().read(true).write(true).open(path);
    #[cfg(unix)]
    let file = fs::File::open(path);
    file.and_then(|file| file.sync_all())
        .map_err(|_| "Cannot sync copied file".into())
}
pub(crate) fn protect_copy(file: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let mode = fs::metadata(file)
            .map_err(|_| "Cannot inspect backup file")?
            .mode();
        fs::set_permissions(file, fs::Permissions::from_mode(0o600 | (mode & 0o100)))
            .map_err(|_| "Cannot protect backup file".into())
    }
    #[cfg(windows)]
    {
        crate::platform::windows_files::protect_copy(file)
    }
}
fn managed_windows(directory: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        crate::platform::windows_runtime::offline_directory(directory)?;
    }
    #[cfg(unix)]
    {
        let _ = directory;
    }
    Ok(())
}

fn open(directory: &Path) -> Result<Connection, String> {
    path(directory, false)?;
    let database = directory.join("oris.sqlite");
    path(&database, true)?;
    Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|_| "Cannot open recovery database".into())
}
fn integrity(c: &Connection) -> Result<(), String> {
    let result: String = c
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|_| "Database integrity check failed")?;
    if result != "ok" {
        return Err("Database integrity check failed; execution remains stopped".into());
    }
    let foreign: bool = c
        .prepare("PRAGMA foreign_key_check")
        .map_err(|_| "Cannot inspect database references")?
        .exists([])
        .map_err(|_| "Cannot inspect database references")?;
    if foreign {
        return Err("Database references require repair; execution remains stopped".into());
    }
    let version: String = c
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| "Supported ORIS database schema is required")?;
    if !version
        .parse::<u32>()
        .is_ok_and(|version| (1..=6).contains(&version))
    {
        return Err("Unsupported database version; use forward repair".into());
    }
    Ok(())
}
fn hash_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file = fs::File::open(path).map_err(|_| "Cannot read backup file")?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|_| "Cannot hash backup file")?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    Ok(format!("{:x}", digest.finalize()))
}
pub(crate) fn copy_tree(
    source: &Path,
    target: &Path,
    root: &Path,
    manifest: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    private_files::directory(target)?;
    for entry in fs::read_dir(source).map_err(|_| "Cannot enumerate backup files")? {
        let entry = entry.map_err(|_| "Cannot inspect backup entry")?;
        let from = entry.path();
        let name = entry.file_name();
        if source == root
            && [
                "instance.lock",
                #[cfg(windows)]
                "windows-install.lock",
                "oris.sqlite",
                "oris.sqlite-wal",
                "oris.sqlite-shm",
                "backups",
                "logs",
            ]
            .iter()
            .any(|skip| name == *skip)
        {
            continue;
        }
        if source == root.join("control") && name == "owner.sock" {
            continue;
        }
        let metadata = fs::symlink_metadata(&from).map_err(|_| "Cannot inspect backup file")?;
        path(&from, metadata.is_file())?;
        let to = target.join(name);
        if metadata.is_dir() {
            copy_tree(&from, &to, root, manifest)?;
        } else if metadata.is_file() {
            fs::copy(&from, &to).map_err(|_| "Cannot copy private backup file")?;
            protect_copy(&to)?;
            sync_copied_file(&to)?;
            manifest.insert(
                from.strip_prefix(root)
                    .map_err(|_| "Invalid backup path")?
                    .to_string_lossy()
                    .into_owned(),
                hash_file(&to)?,
            );
        } else {
            return Err("Backup refuses special files or hard links".into());
        }
    }
    sync_directory(target)
}
pub(crate) fn snapshot_locked(directory: &Path) -> Result<PathBuf, String> {
    let source = open(directory)?;
    integrity(&source)?;
    let parent = directory.join("backups");
    private_files::directory(&parent)?;
    let backup = parent.join(format!("before-service-{}", uuid::Uuid::new_v4()));
    private_files::directory(&backup)?;
    let mut files = BTreeMap::new();
    copy_tree(directory, &backup, directory, &mut files)?;
    let database = backup.join("oris.sqlite");
    let mut destination =
        Connection::open(&database).map_err(|_| "Cannot create database backup")?;
    {
        let backup = rusqlite::backup::Backup::new(&source, &mut destination)
            .map_err(|_| "Cannot initialize WAL-aware backup")?;
        backup
            .run_to_completion(128, std::time::Duration::from_millis(10), None)
            .map_err(|_| "Cannot finish database backup")?;
    }
    integrity(&destination)?;
    drop(destination);
    protect_copy(&database)?;
    sync_copied_file(&database)?;
    files.insert("oris.sqlite".into(), hash_file(&database)?);
    let manifest = BackupManifest {
        schema: 1,
        created_at: crate::domain::model::now_ms(),
        files,
    };
    private_files::write(
        &backup.join("manifest.json"),
        &serde_json::to_vec_pretty(&manifest).map_err(|_| "Cannot encode backup manifest")?,
        None,
    )?;
    Ok(backup)
}
pub fn backup(directory: &Path) -> Result<PathBuf, String> {
    managed_windows(directory)?;
    path(directory, false)?;
    let _lock = crate::instance::acquire_lock(directory)
        .map_err(|_| "Executor is running; stop it before taking an offline backup")?;
    let _legacy = hold_legacy(directory, receipt(directory)?)?;
    snapshot_locked(directory)
}

// Projections deliberately omit mutable outcome/detail fields. Recovery may add
// rows, but every existing deduplication/identity row must survive unchanged.
const LEDGERS:&[(&str,&str)]=&[
    ("mail_setup_attempts","SELECT id,sequence,source_id,variable,operation_id,created_at FROM mail_setup_attempts ORDER BY id"),
    ("mail_owned_credentials","SELECT name,variable,source_id,created_at FROM mail_owned_credentials ORDER BY name"),
    ("receipts","SELECT source_id||':'||key,fingerprint,job_id,created_at FROM receipts ORDER BY source_id,key"),
    ("receipt_tombstones","SELECT job_id,source_id,created_at,state FROM receipt_tombstones ORDER BY job_id"),
    ("mail_ledger","SELECT key,account,mailbox,uid_validity,uid,notification_job,notification_snapshot FROM mail_ledger ORDER BY key"),
    ("sms_claims","SELECT key,state,created_at FROM sms_claims ORDER BY key"),
    ("briefing_members","SELECT briefing_job_id||':'||original_job_id,episode_id,ordinal FROM briefing_members ORDER BY briefing_job_id,original_job_id"),
    ("playback_runs","SELECT run_id,job_id,executor_id,text_key,requested_at,completed_at,finished_at FROM playback_runs ORDER BY run_id"),
    ("control_operations","SELECT id,principal,request_key,method,fingerprint,created_at FROM control_operations ORDER BY id"),
    ("automation_dispatches","SELECT id,event_id,rule_id,rule_version FROM automation_dispatches ORDER BY id"),
    ("mail_review_scope_delivery","SELECT scope_key,job_id FROM mail_review_scope_delivery ORDER BY scope_key"),
    ("meta","SELECT key,value FROM meta WHERE key GLOB 'mail_cursor:*' OR key GLOB 'sms-watermark:*' OR key='notification_cursor' OR key GLOB 'notification_seen:*' ORDER BY key"),
];
type Ledgers = BTreeMap<String, BTreeMap<String, String>>;
fn ledgers(c: &Connection) -> Result<Ledgers, String> {
    let mut result = BTreeMap::new();
    for (table, sql) in LEDGERS {
        let exists: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                [table],
                |row| row.get(0),
            )
            .map_err(|_| "Cannot inspect recovery ledger")?;
        if !exists {
            continue;
        }
        let mut statement = c
            .prepare(sql)
            .map_err(|_| "Recovery ledger schema requires forward repair")?;
        let columns = statement.column_count();
        let mut rows = statement
            .query([])
            .map_err(|_| "Cannot read recovery ledger")?;
        let mut projection = BTreeMap::new();
        while let Some(row) = rows.next().map_err(|_| "Cannot read recovery ledger")? {
            let key: String = row.get(0).map_err(|_| "Invalid recovery ledger identity")?;
            let mut hash = Sha256::new();
            for column in 1..columns {
                match row
                    .get_ref(column)
                    .map_err(|_| "Invalid recovery ledger value")?
                {
                    ValueRef::Null => hash.update([0]),
                    ValueRef::Integer(value) => {
                        hash.update([1]);
                        hash.update(value.to_le_bytes());
                    }
                    ValueRef::Real(value) => {
                        hash.update([2]);
                        hash.update(value.to_bits().to_le_bytes());
                    }
                    ValueRef::Text(value) | ValueRef::Blob(value) => {
                        hash.update([3]);
                        hash.update((value.len() as u64).to_le_bytes());
                        hash.update(value);
                    }
                }
            }
            projection.insert(key, format!("{:x}", hash.finalize()));
        }
        result.insert((*table).into(), projection);
    }
    Ok(result)
}
fn conserved(before: &Ledgers, after: &Ledgers) -> Result<usize, String> {
    let mut preserved = 0;
    for (table, rows) in before {
        for (key, hash) in rows {
            if after.get(table).and_then(|rows| rows.get(key)) != Some(hash) {
                return Err(
                    "Recovery ledger conservation failed; execution remains stopped".into(),
                );
            }
            preserved += 1;
        }
    }
    Ok(preserved)
}

pub fn receipt(directory: &Path) -> Result<Option<Receipt>, String> {
    private_files::read(&directory.join("control/installation.json"), 16384)?
        .map(|bytes| {
            serde_json::from_slice(&bytes).map_err(|_| "Invalid installation receipt".into())
        })
        .transpose()
}
pub fn validate(directory: &Path) -> Result<Receipt, String> {
    let receipt = receipt(directory)?.ok_or("Installation preparation required")?;
    #[cfg(windows)]
    if receipt.legacy_data_dir.is_some()
        && (receipt.legacy_executable.is_none()
            || receipt.legacy_executable_sha256.is_none()
            || receipt.legacy_source_sha256.is_none())
    {
        return Err("Windows migrated receipt lacks legacy exclusion identity".into());
    }
    if receipt.schema != 1 || receipt.contract != 1 || receipt.phase != "ready" {
        return Err("Recovery required: installation preparation is incomplete".into());
    }
    let c = open(directory)?;
    integrity(&c)?;
    let state = replay_fence::validate(&c, directory)?;
    if state.database_id != receipt.database_id {
        return Err("Recovery required: installation database identity changed".into());
    }
    Ok(receipt)
}
pub fn status(directory: &Path) -> Result<Receipt, String> {
    managed_windows(directory)?;
    path(directory, false)?;
    let _lock = crate::instance::acquire_lock(directory)
        .map_err(|_| "Executor is running; use service status for live health")?;
    let _legacy = hold_legacy(directory, receipt(directory)?)?;
    validate(directory)
}
pub async fn prepare(directory: &Path) -> Result<Report, String> {
    managed_windows(directory)?;
    path(directory, false)?;
    let _lock = crate::instance::acquire_lock(directory)
        .map_err(|_| "Executor is running; stop it before installation preparation")?;
    let previous = receipt(directory)?;
    let _legacy_guard = hold_legacy(directory, previous.clone())?;
    let c = open(directory)?;
    integrity(&c)?;
    if replay_fence::read(directory)?.is_some() {
        replay_fence::validate(&c, directory)?;
    }
    let before = ledgers(&c)?;
    let backup = snapshot_locked(directory)?;
    drop(c);
    let control = directory.join("control");
    private_files::directory(&control)?;
    #[cfg(unix)]
    let legacy_data_dir = _legacy_guard.as_ref().map(|guard| guard.directory.clone());
    #[cfg(windows)]
    let legacy_data_dir = previous
        .as_ref()
        .and_then(|receipt| receipt.legacy_data_dir.clone());
    let mut receipt = Receipt {
        schema: 1,
        phase: "preparing".into(),
        database_id: String::new(),
        backup: backup.clone(),
        prepared_at: crate::domain::model::now_ms(),
        contract: 1,
        legacy_data_dir,
        legacy_executable: previous
            .as_ref()
            .and_then(|receipt| receipt.legacy_executable.clone()),
        legacy_executable_sha256: previous
            .as_ref()
            .and_then(|receipt| receipt.legacy_executable_sha256.clone()),
        legacy_source_sha256: previous
            .as_ref()
            .and_then(|receipt| receipt.legacy_source_sha256.clone()),
        legacy_credentials_dir: previous
            .as_ref()
            .and_then(|receipt| receipt.legacy_credentials_dir.clone()),
    };
    private_files::put(
        &control.join("installation.json"),
        &serde_json::to_vec_pretty(&receipt).map_err(|_| "Cannot encode installation receipt")?,
    )?;
    let db = Database::open(&directory.join("oris.sqlite"))?
        .with_files(directory, EnvStore::open(directory, Default::default())?)
        .await?;
    db.recover().await?;
    db.recover_scripts().await?;
    db.recover_reviews().await?;
    db.recover_external_batches().await?;
    db.recover_review_deliveries().await?;
    db.recover_operations().await?;
    db.recover_mail_setups().await?;
    let after = db
        .call(|c| {
            integrity(c)?;
            ledgers(c)
        })
        .await?;
    let preserved_rows = conserved(&before, &after)?;
    let state = db
        .call(|c| {
            replay_fence::install(c)?;
            replay_fence::state(c)
        })
        .await?;
    // The first fence is published only after a consistent backup and audit.
    let fence = replay_fence::Fence::new(directory.to_owned());
    db.call(move |c| fence.checkpoint(c)).await?;
    db.close().await?;
    receipt.phase = "ready".into();
    receipt.database_id = state.database_id.clone();
    private_files::put(
        &control.join("installation.json"),
        &serde_json::to_vec_pretty(&receipt).map_err(|_| "Cannot encode installation receipt")?,
    )?;
    Ok(Report {
        phase: "ready".into(),
        database_id: state.database_id,
        backup,
        preserved_rows,
        durable_revision: state.revision,
        workers_started: false,
    })
}

/// Copy a stopped legacy dataset once, without merging or replacing a target.
/// Keep its lock for the whole copy; the receipt tells every future executor to
/// hold that same legacy lock before opening the migrated database.
#[cfg(target_os = "macos")]
pub async fn migrate(source: &Path, target: &Path) -> Result<Report, String> {
    path(source, false)?;
    if !target.is_absolute() || target.file_name().is_none() {
        return Err("Migration target must be an absolute new directory".into());
    }
    let parent = target
        .parent()
        .ok_or("Migration target parent is missing")?;
    path(parent, false)?;
    if parent.join(target.file_name().unwrap()) != target
        || target
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
    {
        return Err("Migration target cannot contain aliases".into());
    }
    if fs::symlink_metadata(target).is_ok() {
        return Err("Migration target exists; it will not be merged or replaced".into());
    }
    if parent.starts_with(source) {
        return Err("Migration target must be outside the legacy dataset".into());
    }
    let _legacy = crate::instance::acquire_lock(source)
        .map_err(|_| "Legacy executor is running; stop it before migration")?;
    if receipt(source)?.is_some() || replay_fence::read(source)?.is_some() {
        return Err(
            "Managed datasets must be upgraded in place, never cloned as another executor".into(),
        );
    }
    let backup = snapshot_locked(source)?;
    let stage = parent.join(format!(".oris-service-migration-{}", uuid::Uuid::new_v4()));
    private_files::directory(&stage)?;
    let outcome = async {
        copy_tree(&backup, &stage, &backup, &mut BTreeMap::new())?;
        let database = stage.join("oris.sqlite");
        fs::copy(backup.join("oris.sqlite"), &database)
            .map_err(|_| "Cannot copy consistent migration database")?;
        fs::set_permissions(&database, fs::Permissions::from_mode(0o600))
            .map_err(|_| "Cannot protect migration database")?;
        fs::File::open(database)
            .and_then(|file| file.sync_all())
            .map_err(|_| "Cannot sync migration database")?;
        fs::remove_file(stage.join("manifest.json"))
            .map_err(|_| "Cannot finalize migration copy")?;
        // Connection metadata is regenerated by the new owner. Business config,
        // tokens, credentials and private fingerprint keys remain in the copy.
        let launch = stage.join("control/launch.json");
        if launch.exists() {
            fs::remove_file(launch).map_err(|_| "Cannot reset migrated launch metadata")?;
        }
        let mut report = prepare(&stage).await?;
        let mut receipt = validate(&stage)?;
        receipt.legacy_data_dir = Some(source.to_owned());
        receipt.backup = backup.clone();
        private_files::put(
            &stage.join("control/installation.json"),
            &serde_json::to_vec_pretty(&receipt).map_err(|_| "Cannot encode migration receipt")?,
        )?;
        private_files::put(
            &stage.join("migration.json"),
            b"{\"layout\":1,\"legacy_preserved\":true}\n",
        )?;
        use std::os::unix::ffi::OsStrExt;
        let from = std::ffi::CString::new(stage.as_os_str().as_bytes())
            .map_err(|_| "Invalid migration path")?;
        let to = std::ffi::CString::new(target.as_os_str().as_bytes())
            .map_err(|_| "Invalid migration target")?;
        if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
            return Err(
                "Migration target appeared or could not be published; it was not replaced".into(),
            );
        }
        fs::File::open(parent)
            .and_then(|file| file.sync_all())
            .map_err(|_| "Cannot sync migration publication; keep execution stopped")?;
        report.backup = backup;
        Ok(report)
    }
    .await;
    if stage.exists() {
        let _ = fs::remove_dir_all(&stage);
    }
    outcome
}

pub fn legacy_lock(directory: &Path) -> Result<Option<OwnerLock>, String> {
    hold_legacy(directory, Some(validate(directory)?))
}
#[cfg(target_os = "macos")]
fn standard_legacy_directory(directory: &Path, home: &Path) -> Result<Option<PathBuf>, String> {
    if directory != home.join(".oris") {
        return Ok(None);
    }
    let legacy = home.join("Library/Application Support/com.jaydenh.oris.release");
    match fs::symlink_metadata(&legacy) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Cannot inspect the existing legacy release directory".into()),
        Ok(_) => {}
    }
    path(&legacy, false)?;
    Ok(Some(legacy))
}
#[cfg(unix)]
fn hold_legacy_directory(directory: &Path, legacy: &Path) -> Result<OwnerLock, String> {
    path(legacy, false)?;
    if legacy == directory || directory.starts_with(legacy) || legacy.starts_with(directory) {
        return Err("Recovery required: invalid legacy executor path".into());
    }
    let data = crate::instance::acquire_lock(legacy)
        .map_err(|_| "Legacy executor owns migrated storage; keep the Service stopped")?;
    Ok(OwnerLock {
        _data: data,
        directory: legacy.to_owned(),
    })
}
fn hold_legacy(directory: &Path, receipt: Option<Receipt>) -> Result<Option<OwnerLock>, String> {
    #[cfg(windows)]
    {
        let Some(receipt) = receipt else {
            return Ok(None);
        };
        let Some(legacy) = receipt.legacy_data_dir else {
            return Ok(None);
        };
        path(&legacy, false)?;
        if legacy == directory || legacy.starts_with(directory) || directory.starts_with(&legacy) {
            return Err("Invalid Windows legacy source binding".into());
        }
        let executable = receipt
            .legacy_executable
            .ok_or("Legacy executable identity missing")?;
        let expected = receipt
            .legacy_executable_sha256
            .ok_or("Legacy executable digest missing")?;
        let executable =
            crate::platform::windows_legacy::Fence::acquire(&executable, Some(&expected))?;
        let data = crate::instance::acquire_lock(&legacy)
            .map_err(|_| "Legacy data is owned by another executor")?;
        if receipt.legacy_source_sha256.as_deref() != Some(source_fingerprint(&legacy)?.as_str()) {
            return Err(
                "Legacy data changed after migration; explicit reconciliation required".into(),
            );
        }
        Ok(Some(OwnerLock {
            _data: data,
            _executable: executable,
        }))
    }
    #[cfg(unix)]
    {
        let mut legacy = receipt.and_then(|receipt| receipt.legacy_data_dir);
        #[cfg(target_os = "macos")]
        if legacy.is_none() {
            // The previous GUI held both standard directories even after its
            // copy-once migration. In-place Service adoption must retain that
            // exclusion without copying/merging the old snapshot again.
            legacy = standard_legacy_directory(directory, &super::paths::account_home()?)?;
        }
        let Some(legacy) = legacy else {
            return Ok(None);
        };
        hold_legacy_directory(directory, &legacy).map(Some)
    }
}

#[cfg(windows)]
pub(crate) fn source_fingerprint(directory: &Path) -> Result<String, String> {
    let mut digest = Sha256::new();
    for name in ["oris.sqlite", "oris.sqlite-wal"] {
        let file = directory.join(name);
        digest.update(name.as_bytes());
        if file.exists() {
            path(&file, true)?;
            digest.update(hash_file(&file)?.as_bytes());
        } else {
            digest.update(b"missing");
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[cfg(all(test, target_os = "macos"))]
#[path = "recovery/tests.rs"]
mod tests;
