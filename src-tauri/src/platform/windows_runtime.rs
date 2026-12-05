//! Explicit development ownership until the Windows installation/migration gate exists.
use super::{windows_files as files, windows_security};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Development {
    schema: u8,
    user_sid: String,
    dataset_id: String,
    data_dir: PathBuf,
    #[serde(default)]
    no_workers: bool,
    #[serde(default)]
    platform_ui: bool,
}
fn path_key(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', r"\")
        .trim_end_matches('\\')
        .to_uppercase()
}
fn profile_data() -> Result<PathBuf, String> {
    Ok(super::windows_discovery::profile_directory()?.join(".oris"))
}

// Existing beta.1 users keep their actual database, including DPAPI keys and the WAL.
fn choose_user_data(profile: PathBuf, legacy: PathBuf) -> Result<PathBuf, String> {
    match (profile.try_exists().map_err(|e| e.to_string())?, legacy.try_exists().map_err(|e| e.to_string())?) {
        (true, true) => Err("同时发现 .oris 和 ORIS Beta Data 两份数据。请先确认要保留使用哪一份；两个目录均未改动。".into()),
        (_, true) => Ok(legacy),
        _ => Ok(profile),
    }
}

pub fn user_data_directory() -> Result<PathBuf, String> {
    choose_user_data(
        profile_data()?,
        super::windows_discovery::local_data_directory()?.join("ORIS Beta Data"),
    )
}

pub(super) fn owned_user_state(directory: &Path) -> Result<bool, String> {
    let Some(bytes) = files::read(&directory.join("control/windows-development.json"), 8192)?
    else {
        return Ok(false);
    };
    let state: Development =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid ORIS dataset marker")?;
    if state.schema != 1
        || state.data_dir
            != directory
                .canonicalize()
                .map_err(|_| "Data directory unavailable")?
        || state.user_sid != windows_security::current_identity()?.user_sid
        || uuid::Uuid::parse_str(&state.dataset_id).is_err()
    {
        return Err("Dataset ownership does not match the current user and path".into());
    }
    Ok(true)
}

pub fn prepare_user_launch() -> Result<PathBuf, String> {
    if super::windows_discovery::registered_directory()?.is_some() {
        return Err("正式版 ORIS 已接管数据，请打开已安装的正式版。".into());
    }
    let data = user_data_directory()?;
    if super::windows_binding::read(&data)?.is_some()
        || super::windows_preparation::read(&data)?.is_some()
    {
        return Err("This dataset is managed by the installed ORIS service. Open the installed application.".into());
    }
    if !owned_user_state(&data)? {
        if data != profile_data()? {
            return Err("Existing beta directory has no ORIS ownership marker".into());
        }
        let _guard = files::installation_lock(&data)?;
        if !owned_user_state(&data)? {
            for entry in fs::read_dir(&data).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                if entry.file_name() == "windows-install.lock" {
                    continue;
                }
                if entry.file_name() == "control"
                    && files::inspect_directory(&entry.path()).is_ok()
                    && fs::read_dir(entry.path())
                        .map_err(|e| e.to_string())?
                        .next()
                        .is_none()
                {
                    continue;
                }
                return Err(
                    "Existing .oris data needs explicit recovery; nothing was overwritten".into(),
                );
            }
            write_owner(&data.canonicalize().map_err(|e| e.to_string())?)?;
        }
    }
    preflight(&data)
}

pub fn is_retained_user_data(data: &Path) -> Result<bool, String> {
    Ok(owned_user_state(data)? && path_key(data) == path_key(&user_data_directory()?))
}

pub fn validate_development_path(directory: &Path) -> Result<(), String> {
    files::validate(directory)?;
    windows_security::current_identity()?;
    // Reject known real/legacy locations before creating folders or reading data.
    let mut reserved = vec![profile_data()?];
    for key in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(root) = std::env::var_os(key) {
            for id in ["com.jaydenh.oris", "com.jaydenh.oris.release"] {
                reserved.push(PathBuf::from(&root).join(id));
            }
        }
    }
    if let Some(root) = std::env::var_os("USERPROFILE") {
        reserved.push(PathBuf::from(root).join(".oris"));
    }
    let requested = path_key(directory);
    if reserved.iter().any(|root| {
        let root = path_key(root);
        requested == root || requested.starts_with(&(root + r"\"))
    }) {
        return Err(
            "Windows production/legacy cutover requires a verified installation binding".into(),
        );
    }
    Ok(())
}
pub fn preflight(directory: &Path) -> Result<PathBuf, String> {
    if super::windows_install::publication_pending(directory)? {
        return Err("Installation publication is pending; reconcile it before execution".into());
    }
    preflight_inner(directory)
}
fn preflight_inner(directory: &Path) -> Result<PathBuf, String> {
    if let Some(binding) = super::windows_binding::read(directory)? {
        if binding.phase != "ready" {
            return Err("Installed owner is inactive; use explicit installation or removal recovery before execution".into());
        }
        let binding = super::windows_binding::load(directory)?;
        return Ok(binding.data_dir);
    }
    if super::windows_preparation::read(directory)?.is_some() {
        return Err(
            "Production data preparation is offline; publish installed ownership before execution"
                .into(),
        );
    }
    if path_key(directory) != path_key(&profile_data()?) || !owned_user_state(directory)? {
        validate_development_path(directory)?;
    }
    if directory.exists() {
        files::inspect_directory(directory)?;
        if fs::symlink_metadata(directory.join("control/windows-development.json")).is_err()
            && [
                "oris.sqlite",
                "oris.sqlite-wal",
                "config.toml",
                "security.json",
                "files-initialized",
                ".env",
                ".env.dpapi",
                "codex-hook.json",
                "identity",
            ]
            .iter()
            .any(|name| fs::symlink_metadata(directory.join(name)).is_ok())
        {
            return Err(
                "Existing Windows data requires explicit migration; development adoption refused"
                    .into(),
            );
        }
    }
    files::directory(directory)?;
    let directory = directory
        .canonicalize()
        .map_err(|_| "Cannot resolve Windows dataset")?;
    if !owned_user_state(&directory)?
        && [
            "oris.sqlite",
            "oris.sqlite-wal",
            "config.toml",
            "security.json",
            "files-initialized",
            ".env",
            ".env.dpapi",
            "codex-hook.json",
            "identity",
        ]
        .iter()
        .any(|name| fs::symlink_metadata(directory.join(name)).is_ok())
    {
        return Err(
            "Existing Windows data requires explicit migration; refusing development adoption"
                .into(),
        );
    }
    for name in [
        "oris.sqlite",
        "oris.sqlite-wal",
        "oris.sqlite-shm",
        "config.toml",
        "security.json",
        "files-initialized",
        ".env.dpapi",
    ] {
        files::inspect_data_path(&directory.join(name), false)?;
    }
    files::inspect_data_path(&directory.join("identity"), true)?;
    Ok(directory)
}
/// Explicit installation can reuse a preserved, uninstalled dataset. Ordinary
/// connections/executors continue to reject its tombstone and never adopt it.
pub fn preflight_for_install(directory: &Path) -> Result<PathBuf, String> {
    if let Some(binding) = super::windows_binding::read(directory)? {
        if matches!(binding.phase.as_str(), "ready" | "uninstalled") {
            return Ok(binding.data_dir);
        }
    }
    preflight_inner(directory)
}
pub fn offline_directory(directory: &Path) -> Result<PathBuf, String> {
    if let Some(directory) = super::windows_preparation::offline(directory)? {
        return Ok(directory);
    }
    preflight_for_install(directory)
}
pub fn claim(directory: &Path) -> Result<(), String> {
    let directory = preflight(directory)?;
    if !owned_user_state(&directory)? {
        write_owner(&directory)?;
    }
    Ok(())
}
fn write_owner(directory: &Path) -> Result<(), String> {
    let state = Development {
        schema: 1,
        user_sid: windows_security::current_identity()?.user_sid,
        dataset_id: uuid::Uuid::new_v4().to_string(),
        data_dir: directory.to_owned(),
        no_workers: false,
        platform_ui: false,
    };
    files::write(
        &directory.join("control/windows-development.json"),
        &serde_json::to_vec(&state).map_err(|_| "Cannot encode development ownership")?,
        None,
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Role {
    schema: u8,
    sha256: String,
    identity: serde_json::Value,
}
fn read_artifact(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let mut file = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| {
            "Runtime role metadata unavailable; build the independent Windows artifacts first"
        })?;
    let meta = file
        .metadata()
        .map_err(|_| "Cannot inspect runtime artifact")?;
    if !meta.is_file() || meta.file_attributes() & 1024 != 0 || meta.len() > limit {
        return Err("Invalid runtime artifact type or size".into());
    }
    let mut bytes = vec![];
    Read::by_ref(&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read runtime metadata")?;
    if bytes.len() as u64 > limit {
        return Err("Runtime artifact exceeds its bound".into());
    }
    Ok(bytes)
}
pub fn verify_role(binary: &Path, role: &str) -> Result<(), String> {
    let metadata: Role = serde_json::from_slice(&read_artifact(
        &binary.with_extension("runtime.json"),
        65536,
    )?)
    .map_err(|_| "Invalid runtime role metadata")?;
    let identity = &metadata.identity;
    let desktop = role == "client";
    if metadata.schema != 1
        || identity["product"] != "ORIS"
        || identity["role"] != role
        || identity["contract"] != 1
        || identity["standalone"] != true
        || identity["desktop"] != desktop
        || identity["package_version"] != env!("CARGO_PKG_VERSION")
        || identity["build_id"] != option_env!("ORIS_BUILD_ID").unwrap_or("development")
        || desktop
            && (identity["identifier"] != format!("{}.client", crate::instance::IDENTIFIER)
                || identity["frontend_embedded"] != true)
    {
        return Err(
            "Executable role/build differs from this Service; legacy executors cannot be clients"
                .into(),
        );
    }
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let mut file = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x00200000)
        .open(binary)
        .map_err(|_| "Runtime executable unavailable")?;
    let stat = file
        .metadata()
        .map_err(|_| "Cannot inspect runtime executable")?;
    if !stat.is_file() || stat.file_attributes() & 1024 != 0 || stat.len() > 512 * 1024 * 1024 {
        return Err("Invalid runtime executable".into());
    }
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| "Cannot verify runtime executable")?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    if format!("{:x}", hash.finalize()) != metadata.sha256 {
        return Err("Runtime executable changed after its build metadata was captured".into());
    }
    Ok(())
}

pub fn record_start(directory: &Path, no_workers: bool, platform_ui: bool) -> Result<(), String> {
    let marker = directory.join("control/windows-development.json");
    let before = files::read(&marker, 8192)?.ok_or("Windows ownership missing")?;
    let mut state: Development =
        serde_json::from_slice(&before).map_err(|_| "Invalid Windows ownership")?;
    state.no_workers = no_workers;
    state.platform_ui = platform_ui;
    files::write(
        &marker,
        &serde_json::to_vec(&state).map_err(|_| "Cannot encode start settings")?,
        Some(&before),
    )
}
pub fn start_flags(directory: &Path) -> Result<(bool, bool), String> {
    let bytes = files::read(&directory.join("control/windows-development.json"), 8192)?
        .ok_or("Windows ownership missing")?;
    let state: Development =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid Windows ownership")?;
    Ok((state.no_workers, state.platform_ui))
}

/// Called only by offline copy-once migration before exclusive publication.
/// It never adopts an existing target or marks an installed/production binding.
pub fn relocate_development(stage: &Path, target: &Path) -> Result<(), String> {
    validate_development_path(target)?;
    if target.exists() {
        return Err("Migration target already exists".into());
    }
    let marker = stage.join("control/windows-development.json");
    let before = files::read(&marker, 8192)?.ok_or("Staging ownership missing")?;
    let mut state: Development =
        serde_json::from_slice(&before).map_err(|_| "Invalid staging ownership")?;
    if state.data_dir != stage || state.user_sid != windows_security::current_identity()?.user_sid {
        return Err("Staging ownership changed".into());
    }
    state.data_dir = target.to_owned();
    files::write(
        &marker,
        &serde_json::to_vec(&state).map_err(|_| "Cannot encode published ownership")?,
        Some(&before),
    )
}
pub fn publish_development(stage: &Path, target: &Path) -> Result<(), String> {
    validate_development_path(target)?;
    publish_exclusive(stage, target)
}
pub fn publish_exclusive(stage: &Path, target: &Path) -> Result<(), String> {
    files::validate(stage)?;
    files::validate(target)?;
    if target.exists() {
        return Err("Migration target exists; it will not be replaced".into());
    }
    use std::os::windows::ffi::OsStrExt;
    let from: Vec<u16> = stage.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            windows_sys::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(
            "Migration publication failed or target appeared; no overwrite attempted".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod retained_tests {
    use super::*;
    #[tokio::test]
    async fn beta_and_signed_install_reuse_one_dataset_without_replacing_its_contents() {
        use crate::storage::{db::Database, env_file::EnvStore};
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join(".oris");
        let old = root.path().join("ORIS Beta Data");
        let selected = || choose_user_data(shared.clone(), old.clone());
        assert_eq!(selected().unwrap(), shared);
        claim(&old).unwrap();
        let old = old.canonicalize().unwrap();
        assert_eq!(selected().unwrap().canonicalize().unwrap(), old);
        let env = EnvStore::open(&old, Default::default()).unwrap();
        env.set("ORIS_TEST_KEEP", "fixture").unwrap();
        let db = Database::open(&old.join("oris.sqlite"))
            .unwrap()
            .with_files(&old, env.clone())
            .await
            .unwrap();
        let source = db
            .save_source(
                &crate::domain::model::Source {
                    revision: 0,
                    id: "fixture".into(),
                    name: "Fixture".into(),
                    kind: "webhook".into(),
                    enabled: true,
                    summary_enabled: false,
                    sensitivity: "normal".into(),
                    token_hint: None,
                    config: serde_json::json!({}),
                    created_at: 1,
                },
                None,
            )
            .await
            .unwrap();
        let (job, _) = db
            .ingest(
                source,
                crate::domain::model::Incoming {
                    text: "existing history".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap();
        db.close().await.unwrap();
        let config = fs::read(old.join("config.toml")).unwrap();
        let key_file = fs::read(env.data_path()).unwrap();
        let signer = "a".repeat(64);
        super::super::windows_preparation::prepare_retained(&old, &signer)
            .await
            .unwrap();
        super::super::windows_preparation::prepare_retained(&old, &signer)
            .await
            .unwrap();
        assert_eq!(
            super::super::windows_preparation::for_install(&old, &signer).unwrap(),
            old
        );
        assert_eq!(fs::read(old.join("config.toml")).unwrap(), config);
        assert_eq!(fs::read(env.data_path()).unwrap(), key_file);
        let conn = rusqlite::Connection::open(old.join("oris.sqlite")).unwrap();
        assert_eq!(
            conn.query_row(
                "SELECT json_extract(data,'$.text') FROM jobs WHERE id=?1",
                [job.id],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "existing history"
        );
        assert!(!shared.exists());
        fs::create_dir(&shared).unwrap();
        assert!(selected().is_err());
    }
}
