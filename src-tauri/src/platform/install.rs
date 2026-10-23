//! Native, offline app cutover. Business state is backed up and retained in
//! place; app rollback uses the same contract and never restores an old DB.
use super::{
    deployment::{self, Binding},
    launch,
    package::{self, SigningIdentity},
    supervisor, supervisor_managed,
};
use crate::storage::{self, private_files, recovery};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyAgent {
    path: PathBuf,
    bytes: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    schema: u32,
    phase: String,
    source: PathBuf,
    stage: PathBuf,
    previous: PathBuf,
    backup: PathBuf,
    old_binding: Option<Binding>,
    old_identity: Option<SigningIdentity>,
    new_binding: Binding,
    legacy_agent: Option<LegacyAgent>,
    login_enabled: bool,
}
pub struct Options {
    pub development: bool,
    pub supervised: bool,
    pub workers: bool,
    pub activate: bool,
    pub login_home: PathBuf,
}
fn journal_path(data: &Path) -> PathBuf {
    data.join("control/install-journal.json")
}
fn app_lock(target: &Path) -> Result<fs::File, String> {
    let parent = target
        .parent()
        .ok_or("Installation target parent missing")?;
    package::checked_path(parent, true)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(parent.join(".oris-install.lock"))
        .map_err(|_| "Cannot acquire application installation lock")?;
    let metadata = file
        .metadata()
        .map_err(|_| "Cannot inspect installation lock")?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.nlink() != 1
        || metadata.mode() & 0o077 != 0
        || unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0
    {
        return Err("Another installer owns this application or the lock is unsafe".into());
    }
    Ok(file)
}
fn save(journal: &Journal) -> Result<(), String> {
    private_files::put(
        &journal_path(&journal.new_binding.data_dir),
        &serde_json::to_vec_pretty(journal).map_err(|_| "Cannot encode installation journal")?,
    )
}
fn read_journal(data: &Path) -> Result<Option<Journal>, String> {
    private_files::read(&journal_path(data), 128 * 1024)?
        .map(|bytes| {
            serde_json::from_slice(&bytes).map_err(|_| "Invalid installation journal".into())
        })
        .transpose()
}
fn rename(source: &Path, target: &Path) -> Result<(), String> {
    let from = std::ffi::CString::new(source.as_os_str().as_bytes())
        .map_err(|_| "Invalid installation path")?;
    let to = std::ffi::CString::new(target.as_os_str().as_bytes())
        .map_err(|_| "Invalid installation path")?;
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err("Installation path changed or could not be published exclusively; keep execution stopped".into());
    }
    fs::File::open(target.parent().ok_or("Installation parent missing")?)
        .and_then(|file| file.sync_all())
        .map_err(|_| "Cannot sync application publication".into())
}
fn copy_app(source: &Path, target: &Path) -> Result<(), String> {
    let mut command = Command::new("/usr/bin/ditto");
    launch::clean_environment(&mut command);
    let mut child = command
        .args(["--rsrc", "--extattr"])
        .arg(source)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cannot copy Service application")?;
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err("Application copy failed; existing package was not replaced".into())
                }
            }
            Ok(None) => {}
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Application copy status unavailable".into());
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Application copy timed out; keep execution stopped".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn target_path(target: &Path, data: &Path, source: &Path) -> Result<(), String> {
    let parent = target.parent().ok_or("Installation parent missing")?;
    package::checked_path(parent, true)?;
    if !target.is_absolute()
        || target.file_name().and_then(|name| name.to_str()) != Some("ORIS.app")
        || parent.join("ORIS.app") != target
    {
        return Err("Installation target must be a canonical ORIS.app path".into());
    }
    if target.starts_with(data)
        || data.starts_with(target)
        || source.starts_with(data)
        || data.starts_with(source)
        || parent.starts_with(source)
    {
        return Err("Application and business data paths must not overlap".into());
    }
    if target.exists() {
        package::checked_path(target, true)?;
    } else if fs::symlink_metadata(target).is_ok() {
        return Err("Installation target is an unsafe alias".into());
    }
    Ok(())
}
fn legacy_agent(home: &Path, target: &Path) -> Result<Option<LegacyAgent>, String> {
    let path = home.join("Library/LaunchAgents/ORIS.plist");
    let Some(bytes) = private_files::read(&path, 65536)? else {
        return Ok(None);
    };
    package::checked_path(&path, false)?;
    let metadata = fs::metadata(&path).map_err(|_| "Cannot inspect previous GUI login item")?;
    if metadata.uid() != unsafe { libc::geteuid() } || metadata.nlink() != 1 {
        return Err("Previous GUI login item has unsafe ownership".into());
    }
    check_legacy(&bytes, target)?;
    Ok(Some(LegacyAgent { path, bytes }))
}
fn check_legacy(bytes: &[u8], target: &Path) -> Result<(), String> {
    let value = plist::Value::from_reader_xml(bytes)
        .map_err(|_| "Previous GUI login item requires manual review")?;
    let dictionary = value
        .as_dictionary()
        .ok_or("Previous GUI login item requires manual review")?;
    let args = vec![plist::Value::String(
        target
            .join("Contents/MacOS/oris-desktop")
            .to_string_lossy()
            .into_owned(),
    )];
    if dictionary.len() != 3
        || dictionary.get("Label").and_then(plist::Value::as_string) != Some("ORIS")
        || dictionary
            .get("ProgramArguments")
            .and_then(plist::Value::as_array)
            != Some(&args)
        || dictionary
            .get("RunAtLoad")
            .and_then(plist::Value::as_boolean)
            != Some(true)
    {
        return Err(
            "Previous GUI login item differs from the exact known registration; not changed".into(),
        );
    }
    Ok(())
}
fn login_preference(data: &Path) -> Result<bool, String> {
    let bytes = private_files::read(&data.join("config.toml"), 2 * 1024 * 1024)?
        .ok_or("Prepared configuration is missing")?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "Invalid prepared configuration")?;
    let value: toml::Value = toml::from_str(text).map_err(|_| "Invalid prepared configuration")?;
    Ok(value
        .get("settings")
        .and_then(|settings| settings.get("autostart"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false))
}
fn same_package(path: &Path, binding: &Binding) -> Result<(), String> {
    let manifest = package::inspect(path, binding.development)?;
    let identity = package::identity(path)?;
    if manifest.build_id != binding.build_id
        || manifest.version != binding.version
        || identity.team_id != binding.team_id
        || identity.code_hash != binding.code_hash
    {
        return Err("Application changed since installation preparation".into());
    }
    Ok(())
}
fn journal_paths(journal: &Journal) -> Result<(), String> {
    let binding = &journal.new_binding;
    binding.metadata(&binding.data_dir)?;
    let parent = binding.app.parent().ok_or("Invalid journal app path")?;
    let previous = journal
        .previous
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("ORIS.previous-"))
        .and_then(|name| name.strip_suffix(".app"))
        .and_then(|id| uuid::Uuid::parse_str(id).ok());
    let staging = journal
        .stage
        .parent()
        .ok_or("Invalid installation staging path")?;
    let stage_id = staging
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(".oris-install-"))
        .and_then(|id| uuid::Uuid::parse_str(id).ok());
    if journal.previous.parent() != Some(parent)
        || previous.is_none()
        || staging.parent() != Some(parent)
        || stage_id.is_none()
        || journal.stage.file_name().and_then(|name| name.to_str()) != Some("ORIS.app")
    {
        return Err("Installation journal contains unrelated application paths".into());
    }
    if let Some(old) = &journal.old_binding {
        old.metadata(&binding.data_dir)?;
        if old.installation_id != binding.installation_id
            || old.database_id != binding.database_id
            || old.app != binding.app
            || old.login_home != binding.login_home
        {
            return Err("Previous installation identity differs from this cutover".into());
        }
    }
    if let Some(agent) = &journal.legacy_agent {
        if agent.path != binding.login_home.join("Library/LaunchAgents/ORIS.plist") {
            return Err("Installation journal contains an unrelated login item".into());
        }
        check_legacy(&agent.bytes, &binding.app)?;
    }
    Ok(())
}
fn finish(journal: &mut Journal, activate: bool) -> Result<Value, String> {
    journal_paths(journal)?;
    let binding = &journal.new_binding;
    let data = binding.data_dir.clone();
    let receipt = recovery::validate(&data)?;
    if receipt.database_id != binding.database_id {
        return Err("Installation database identity changed; no app was activated".into());
    }
    if binding.app.exists()
        && package::identity(&binding.app).ok().as_ref()
            == Some(&SigningIdentity {
                team_id: binding.team_id.clone(),
                code_hash: binding.code_hash.clone(),
            })
    {
        same_package(&binding.app, binding)?;
    } else {
        same_package(&journal.stage, binding)?;
        if binding.app.exists() {
            let expected = journal
                .old_identity
                .as_ref()
                .ok_or("An unexpected application appeared at the installation target")?;
            package::predecessor(&binding.app, binding.development)?;
            if &package::identity(&binding.app)? != expected {
                return Err("Existing application changed; it was not replaced".into());
            }
            rename(&binding.app, &journal.previous)?;
            journal.phase = "old_saved".into();
            save(journal)?;
        }
        rename(&journal.stage, &journal.new_binding.app)?;
        journal.phase = "new_published".into();
        save(journal)?;
        same_package(&journal.new_binding.app, &journal.new_binding)?;
    }
    if let Some(agent) = &journal.legacy_agent {
        if let Some(current) = private_files::read(&agent.path, 65536)? {
            if current != agent.bytes {
                return Err(
                    "Previous GUI login item changed during installation; not removed".into(),
                );
            }
            private_files::remove(&agent.path, &agent.bytes)?;
        }
    }
    if let Some(old) = &journal.old_binding {
        let old_bytes = supervisor_managed::bytes(old)?;
        let next_bytes = supervisor_managed::bytes(&journal.new_binding)?;
        let login = supervisor::agent_path(&old.login_home);
        if let Some(current) = private_files::read(&login, 65536)? {
            let actual = plist::Value::from_reader_xml(current.as_slice())
                .map_err(|_| "Managed login item changed during cutover")?;
            if actual
                != plist::Value::from_reader_xml(old_bytes.as_slice())
                    .map_err(|_| "Invalid previous login definition")?
                && actual
                    != plist::Value::from_reader_xml(next_bytes.as_slice())
                        .map_err(|_| "Invalid next login definition")?
            {
                return Err("Managed login item changed during cutover; not removed".into());
            }
            private_files::remove(&login, &current)?;
        }
        let path = supervisor_managed::agent(old);
        if let Some(current) = private_files::read(&path, 65536)? {
            if current != old_bytes && current != supervisor_managed::bytes(&journal.new_binding)? {
                return Err("Managed supervisor definition changed during cutover".into());
            }
            private_files::remove(&path, &current)?;
        }
    }
    let mut ready = journal.new_binding.clone();
    ready.phase = "ready".into();
    if ready.supervised {
        supervisor_managed::prepare(&ready)?;
        let bytes = supervisor_managed::bytes(&ready)?;
        supervisor::mac::set_named(
            &ready.spec(),
            &ready.login_home,
            journal.login_enabled,
            &ready.label(),
            &bytes,
        )?;
        if !activate {
            supervisor_managed::unload_with(&ready, &mut supervisor_managed::System)?;
        }
    } else if journal.login_enabled {
        return Err("An unsupervised fixture cannot enable login startup".into());
    }
    private_files::put(
        &data.join("control/launch.json"),
        &serde_json::to_vec_pretty(&ready.spec())
            .map_err(|_| "Cannot encode installed launch metadata")?,
    )?;
    journal.phase = "ready".into();
    save(journal)?;
    deployment::store(&data, &ready)?;
    let previous = journal
        .old_identity
        .as_ref()
        .filter(|expected| package::identity(&journal.previous).as_ref().ok() == Some(*expected))
        .map(|_| &journal.previous);
    Ok(
        json!({"installed":true,"installation_id":ready.installation_id,"app":ready.app,"build_id":ready.build_id,"supervised":ready.supervised,"workers":ready.workers,"backup":journal.backup,"previous_app":previous,"business_data_restored":false}),
    )
}

pub async fn apply(
    data: &Path,
    source: &Path,
    target: &Path,
    options: Options,
) -> Result<Value, String> {
    let manifest = package::inspect(source, options.development)?;
    if !manifest.supported_database_schemas.contains(&6) {
        return Err("Package does not support the current database schema; use compatible app rollback or forward repair".into());
    }
    recovery::path(&options.login_home, false)?;
    target_path(target, data, source)?;
    let _app_lock = app_lock(target)?;
    let identity = package::identity(source)?;
    if !options.development
        && (!options.supervised
            || !options.workers
            || identity.team_id.is_none()
            || options.login_home != storage::paths::account_home()?
            || data != options.login_home.join(".oris"))
    {
        return Err("Production installation requires signed supervised workers in the account's ORIS directory".into());
    }
    if options.development
        && (deployment::production_data(data)?
            || options.login_home == storage::paths::account_home()?)
    {
        return Err("Development installation requires private fixture paths".into());
    }
    let previous_identity = if target.exists() {
        let team = package::predecessor(target, options.development)?;
        if team != identity.team_id {
            return Err("New and previous application signing teams differ; not replaced".into());
        }
        Some(package::identity(target)?)
    } else {
        None
    };
    let legacy = legacy_agent(&options.login_home, target)?;
    if source == target {
        return Err("Installation requires a separate validated package artifact".into());
    }
    if data.exists() {
        crate::control::lifecycle::stop(data).await?;
        if read_journal(data)?.is_some_and(|journal| journal.phase != "ready") {
            return Err("An installation is incomplete; use service reconcile-install".into());
        }
    } else {
        let parent = data.parent().ok_or("Installation data parent missing")?;
        recovery::path(parent, false)?;
        if !options.development
            && options
                .login_home
                .join("Library/Application Support")
                .join(package::HOST_ID)
                .exists()
        {
            return Err("Legacy data exists; migrate it explicitly before installation".into());
        }
        private_files::directory(data)?;
        let _lock =
            crate::instance::acquire_lock(data).map_err(|_| "Installation data owner is busy")?;
        let db = storage::db::Database::open(&data.join("oris.sqlite"))?;
        db.close().await?;
    }
    recovery::prepare(data).await?;
    let lock = crate::instance::acquire_lock(data)
        .map_err(|_| "Executor resumed before installation; not replaced")?;
    let legacy_lock = recovery::legacy_lock(data)?;
    if read_journal(data)?.is_some_and(|journal| journal.phase != "ready") {
        return Err("An installation is incomplete; use service reconcile-install".into());
    }
    let old = deployment::read(data)?;
    if let Some(old) = &old {
        if old.phase != "ready"
            || old.app != target
            || old.login_home != options.login_home
            || old.development != options.development
        {
            return Err(
                "Existing installation binding differs; reconcile before replacing it".into(),
            );
        }
        deployment::load(data)?;
    }
    let backup = recovery::snapshot_locked(data)?;
    if let Some(agent) = &legacy {
        private_files::write(&backup.join("legacy-login-item.plist"), &agent.bytes, None)?;
    }
    let receipt = recovery::validate(data)?;
    let binding = Binding {
        schema: 1,
        installation_id: old
            .as_ref()
            .map(|binding| binding.installation_id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        phase: "changing".into(),
        data_dir: data.to_owned(),
        app: target.to_owned(),
        login_home: options.login_home,
        database_id: receipt.database_id,
        build_id: manifest.build_id,
        version: manifest.version,
        team_id: identity.team_id,
        code_hash: identity.code_hash,
        development: options.development,
        supervised: options.supervised,
        workers: options.workers,
    };
    let parent = target.parent().unwrap();
    let staging = parent.join(format!(".oris-install-{}", uuid::Uuid::new_v4()));
    private_files::directory(&staging)?;
    let stage = staging.join("ORIS.app");
    let mut journal = Journal {
        schema: 1,
        phase: "staging".into(),
        source: source.to_owned(),
        stage,
        previous: parent.join(format!("ORIS.previous-{}.app", uuid::Uuid::new_v4())),
        backup,
        old_binding: old.clone(),
        old_identity: previous_identity,
        new_binding: binding.clone(),
        legacy_agent: legacy,
        login_enabled: login_preference(data)?,
    };
    save(&journal)?;
    deployment::store(data, &binding)?;
    if let Some(old) = &old {
        if old.supervised {
            supervisor_managed::unload_with(old, &mut supervisor_managed::System)?;
        }
    }
    journal.phase = "copying".into();
    save(&journal)?;
    copy_app(source, &journal.stage)?;
    same_package(&journal.stage, &binding)?;
    journal.phase = "staged".into();
    save(&journal)?;
    let mut result = finish(&mut journal, options.activate)?;
    if journal.stage.exists() && same_package(&journal.stage, &binding).is_ok() {
        let _ = fs::remove_dir_all(&journal.stage);
    }
    let _ = fs::remove_dir(&staging);
    drop(legacy_lock);
    drop(lock);
    if options.activate {
        let started = crate::control::lifecycle::start(data, Default::default()).await?;
        result["service"] = started;
    }
    Ok(result)
}

pub async fn reconcile(data: &Path, activate: bool) -> Result<Value, String> {
    recovery::path(data, false)?;
    let mut journal = read_journal(data)?.ok_or("No installation journal to reconcile")?;
    if journal.schema != 1
        || journal.new_binding.data_dir != data
        || !matches!(
            journal.phase.as_str(),
            "staging" | "copying" | "staged" | "old_saved" | "new_published" | "ready"
        )
    {
        return Err("Invalid installation recovery journal".into());
    }
    journal_paths(&journal)?;
    let _app_lock = app_lock(&journal.new_binding.app)?;
    let lock = crate::instance::acquire_lock(data)
        .map_err(|_| "Stop the executor before installation recovery")?;
    let legacy_lock = recovery::legacy_lock(data)?;
    let current = deployment::read(data)?.ok_or("Installation recovery binding missing")?;
    if current.installation_id != journal.new_binding.installation_id
        || current.database_id != journal.new_binding.database_id
    {
        return Err("Installation journal no longer owns this dataset".into());
    }
    target_path(&journal.new_binding.app, data, &journal.source)?;
    if !(current.phase == "ready" && journal.phase == "ready") {
        if current != journal.new_binding && journal.old_binding.as_ref() != Some(&current) {
            return Err(
                "Installation binding differs from both journal owners; keep execution stopped"
                    .into(),
            );
        }
        deployment::store(data, &journal.new_binding)?;
    }
    if journal.phase == "staging" {
        if let Some(old) = &journal.old_binding {
            if old.supervised {
                supervisor_managed::unload_with(old, &mut supervisor_managed::System)?;
            }
        }
        journal.phase = "copying".into();
        save(&journal)?;
    }
    if journal.phase == "copying" {
        if same_package(&journal.stage, &journal.new_binding).is_err() {
            same_package(&journal.source, &journal.new_binding)?;
            let staging = journal
                .new_binding
                .app
                .parent()
                .unwrap()
                .join(format!(".oris-install-{}", uuid::Uuid::new_v4()));
            private_files::directory(&staging)?;
            journal.stage = staging.join("ORIS.app");
            save(&journal)?;
            copy_app(&journal.source, &journal.stage)?;
            same_package(&journal.stage, &journal.new_binding)?;
        }
        journal.phase = "staged".into();
        save(&journal)?;
    }
    let mut result = if current.phase == "ready" && journal.phase == "ready" {
        deployment::load(data)?;
        if !activate && current.supervised {
            journal.login_enabled = login_preference(data)?;
            save(&journal)?;
            let mut blocked = current.clone();
            blocked.phase = "changing".into();
            deployment::store(data, &blocked)?;
            supervisor_managed::unload_with(&blocked, &mut supervisor_managed::System)?;
            deployment::store(data, &current)?;
        }
        json!({"installed":true,"already_reconciled":true,"installation_id":current.installation_id,"business_data_restored":false})
    } else {
        finish(&mut journal, activate)?
    };
    drop(legacy_lock);
    drop(lock);
    if activate {
        result["service"] = crate::control::lifecycle::start(data, Default::default()).await?;
    }
    Ok(result)
}

pub fn status(data: &Path) -> Result<Value, String> {
    let binding = deployment::read(data)?.ok_or("No installed Service binding")?;
    if binding.phase == "ready" {
        deployment::load(data)?;
    }
    Ok(
        json!({"phase":binding.phase,"installation_id":binding.installation_id,"app":binding.app,"build_id":binding.build_id,"supervised":binding.supervised,"workers":binding.workers}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_login_items_require_the_exact_gui_path_and_shape() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().canonicalize().unwrap();
        let directory = home.join("Library/LaunchAgents");
        fs::create_dir_all(&directory).unwrap();
        let target = home.join("ORIS.app");
        let path = directory.join("ORIS.plist");
        let value = plist::Value::Dictionary(
            [
                ("Label".to_owned(), plist::Value::String("ORIS".into())),
                ("RunAtLoad".to_owned(), plist::Value::Boolean(true)),
                (
                    "ProgramArguments".to_owned(),
                    plist::Value::Array(vec![plist::Value::String(
                        target
                            .join("Contents/MacOS/oris-desktop")
                            .to_string_lossy()
                            .into_owned(),
                    )]),
                ),
            ]
            .into_iter()
            .collect(),
        );
        value.to_file_xml(&path).unwrap();
        assert!(legacy_agent(&home, &target).unwrap().is_some());
        assert!(legacy_agent(&home, &home.join("Other.app")).is_err());
        let mut changed = value;
        changed
            .as_dictionary_mut()
            .unwrap()
            .insert("KeepAlive".to_owned(), plist::Value::Boolean(true));
        changed.to_file_xml(&path).unwrap();
        assert!(legacy_agent(&home, &target).is_err());
        assert!(path.exists());
    }
    #[test]
    fn publication_is_exclusive_and_never_replaces_an_unrelated_target() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let target = root.path().join("target");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep"), b"fixture").unwrap();
        assert!(rename(&source, &target).is_err());
        assert_eq!(fs::read(target.join("keep")).unwrap(), b"fixture");
    }
}
