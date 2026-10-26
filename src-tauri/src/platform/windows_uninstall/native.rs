// Execute the journaled Windows uninstall plan while keeping retained data outside code cleanup.
use super::{retained_outside, Cleanup, Journal};
use crate::{
    platform::{
        windows_binding as binding, windows_discovery as discovery, windows_files as files,
        windows_identity as identity, windows_install, windows_legacy::Fence,
        windows_package as package, windows_scheduler, windows_task,
    },
    storage::{private_files, recovery},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
const RECORD: &str = "control/windows-uninstall.json";
fn save(data: &Path, journal: &Journal) -> Result<(), String> {
    journal.validate()?;
    let bytes =
        serde_json::to_vec_pretty(journal).map_err(|_| "Cannot encode uninstall journal")?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Uninstall journal exceeds its bound".into());
    }
    private_files::put(&data.join(RECORD), &bytes)
}
fn read(data: &Path) -> Result<Journal, String> {
    let bytes = private_files::read(&data.join(RECORD), 2 * 1024 * 1024)?
        .ok_or("Uninstall journal missing")?;
    let journal: Journal =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid uninstall journal")?;
    journal.validate()?;
    if journal.cleanup.owner.data_dir != data {
        return Err("Uninstall journal belongs to another dataset".into());
    }
    Ok(journal)
}
fn capture(owner: &binding::Binding, checked: &package::Verified) -> Result<Cleanup, String> {
    owner.same_package(checked)?;
    let mut entries = checked.manifest.files.clone();
    for (name, hash) in [
        ("service-package.json", checked.manifest_sha256.as_str()),
        ("service-package.cat", checked.catalog_sha256.as_str()),
    ] {
        if hash.is_empty() {
            continue;
        }
        let bytes = fs::metadata(owner.package.join(name))
            .map_err(|_| "Package proof file unavailable")?
            .len();
        entries.insert(
            name.into(),
            package::Entry {
                sha256: hash.into(),
                bytes,
            },
        );
    }
    let plan = Cleanup {
        owner: owner.clone(),
        files: entries,
    };
    plan.validate()?;
    Ok(plan)
}
fn paths(data: &Path, receipt: &recovery::Receipt) -> Vec<PathBuf> {
    let mut paths = vec![data.to_owned(), receipt.backup.clone()];
    paths.extend(receipt.legacy_data_dir.iter().cloned());
    paths.extend(receipt.legacy_credentials_dir.iter().cloned());
    paths.extend(receipt.legacy_executable.iter().cloned());
    paths
}
fn protect(
    data: &Path,
    receipt: &recovery::Receipt,
    owner: &binding::Binding,
) -> Result<(), String> {
    retained_outside(&paths(data, receipt), &owner.package)?;
    if !owner.development {
        if receipt.legacy_data_dir.is_some() && receipt.legacy_credentials_dir.is_none() {
            return Err(
                "Legacy credential provenance is missing; reconcile it before identity removal"
                    .into(),
            );
        }
        retained_outside(
            &paths(data, receipt),
            &discovery::local_data_directory()?.join("Packages"),
        )?;
    }
    Ok(())
}
pub async fn apply(data: &Path) -> Result<Value, String> {
    let data = data
        .canonicalize()
        .map_err(|_| "Selected dataset unavailable")?;
    if windows_install::publication_pending(&data)? {
        return Err("Finish installation publication before uninstall".into());
    }
    let owner = binding::read(&data)?.ok_or("No installed owner to uninstall")?;
    if matches!(owner.phase.as_str(), "removing" | "uninstalled") {
        return reconcile(&data, false).await;
    }
    if owner.phase != "ready" {
        return Err("Finish installation recovery before uninstall".into());
    }
    let global = windows_install::default_guard(owner.development)?;
    let _installation = files::installation_lock(&data)?;
    let checked = package::inspect(&owner.package, owner.development)?;
    owner.same_package(&checked)?;
    let receipt = recovery::receipt(&data)?.ok_or("Prepared data receipt required")?;
    protect(&data, &receipt, &owner)?;
    let identity = if owner.development {
        None
    } else {
        Some(identity::capture_removal(&owner.package, &checked)?)
    };
    let mut journal = Journal {
        schema: 1,
        phase: "staged".into(),
        cleanup: capture(&owner, &checked)?,
        backup: None,
        identity,
    };
    save(&data, &journal)?;
    drive(&data, &mut journal, global.as_ref(), false).await
}
pub async fn reconcile(data: &Path, retry_identity: bool) -> Result<Value, String> {
    let data = data
        .canonicalize()
        .map_err(|_| "Selected dataset unavailable")?;
    let mut journal = read(&data)?;
    let global = windows_install::default_guard(journal.cleanup.owner.development)?;
    let _installation = files::installation_lock(&data)?;
    drive(&data, &mut journal, global.as_ref(), retry_identity).await
}
async fn drive(
    data: &Path,
    journal: &mut Journal,
    global: Option<&discovery::Guard>,
    retry: bool,
) -> Result<Value, String> {
    let owner = journal.cleanup.owner.clone();
    let current =
        binding::read(data)?.ok_or("Installed ownership metadata missing; nothing was unbound")?;
    journal.matches(&current)?;
    if retry && owner.development {
        return Err("Identity retry does not apply to developer uninstall".into());
    }
    if retry && journal.phase == "complete" {
        // Persist the new explicit attempt before moving a tombstone back to
        // removing. A crash cannot turn it into an automatic replay.
        journal.phase = "identity-removing".into();
        save(data, journal)?;
    }
    if journal.phase == "complete" {
        if current.phase != "uninstalled" {
            return Err("Ownership was reactivated; completed removal was not replayed".into());
        }
        let _owner = crate::instance::acquire_lock(data)
            .map_err(|_| "Executor still owns retained data; uninstall is not confirmed")?;
        let _legacy = recovery::legacy_lock(data)?;
        let receipt = recovery::validate(data)?;
        if receipt.database_id != owner.database_id {
            return Err("Retained dataset identity changed".into());
        }
        protect(data, &receipt, &owner)?;
        let definition = windows_task::Definition::for_binding(&owner)?;
        windows_scheduler::quiesce(&definition)?;
        windows_scheduler::remove_stopped(&definition)?;
        if let Some(identity) = &journal.identity {
            if !identity::removal_is_absent(identity)? {
                return Err(
                    "Identity reappeared after completed removal; no request was replayed".into(),
                );
            }
            discovery::remove(global.ok_or("User-wide removal guard required")?, &owner)?;
            let links = binding::launcher_plan(data, &owner)?
                .ok_or("Installed launcher removal proof missing")?;
            crate::platform::windows_shortcuts::remove(&links, &owner)?;
            crate::platform::windows_programs::remove(&owner)?;
        }
        return Ok(result(journal));
    }
    let definition = windows_task::Definition::for_binding(&owner)?;
    windows_scheduler::quiesce(&definition)?;
    if current.phase == "ready" {
        crate::control::lifecycle::stop(data).await?;
    }
    let _owner = crate::instance::acquire_lock(data)
        .map_err(|_| "Executor stop is unconfirmed; uninstall remains pending")?;
    let _legacy = recovery::legacy_lock(data)?;
    let receipt = recovery::validate(data)?;
    if receipt.database_id != owner.database_id {
        return Err("Retained database differs from uninstall owner".into());
    }
    protect(data, &receipt, &owner)?;
    if journal.backup.is_none() {
        journal.backup = Some(recovery::snapshot_locked(data)?);
        save(data, journal)?;
    }
    let backup = journal
        .backup
        .as_ref()
        .ok_or("Current uninstall backup missing")?;
    recovery::path(backup, false)?;
    let manifest = private_files::read(&backup.join("manifest.json"), 2 * 1024 * 1024)?
        .ok_or("Uninstall backup manifest missing")?;
    let manifest: Value =
        serde_json::from_slice(&manifest).map_err(|_| "Uninstall backup manifest is incomplete")?;
    if manifest["schema"] != 1
        || manifest["files"]["oris.sqlite"]
            .as_str()
            .is_none_or(|hash| hash.len() != 64)
    {
        return Err("Uninstall backup database proof is incomplete".into());
    }
    files::owned_path(&backup.join("oris.sqlite"), false)?;
    let mut removing = owner.clone();
    removing.phase = "removing".into();
    binding::store(data, &removing)?;
    if journal.phase == "staged" {
        journal.phase = "stopped".into();
        save(data, journal)?;
    }
    windows_scheduler::remove_stopped(&definition)?;
    if let Some(plan) = &journal.identity.clone() {
        let checked = package::inspect(&owner.package, false)?;
        owner.same_package(&checked)?;
        identity::validate_removal(plan, &owner.package, &checked)?;
        let allow = journal.may_request_removal(retry);
        journal.phase = "identity-removing".into();
        save(data, journal)?;
        match identity::remove(plan, &owner.package, &checked, allow) {
            identity::Attempt::Ready => {
                journal.phase = "identity-removed".into();
                save(data, journal)?;
            }
            identity::Attempt::Failed(message) => {
                journal.phase = "identity-failed".into();
                save(data, journal)?;
                return Err(message);
            }
            identity::Attempt::Unknown(message) => return Err(message),
        }
        discovery::remove(global.ok_or("User-wide uninstall guard required")?, &owner)?;
        let links = binding::launcher_plan(data, &owner)?
            .ok_or("Installed launcher removal proof missing")?;
        crate::platform::windows_shortcuts::remove(&links, &owner)?;
        crate::platform::windows_programs::remove(&owner)?;
    }
    let launch = data.join("control/launch.json");
    if let Some(bytes) = private_files::read(&launch, 65536)? {
        let spec: crate::platform::launch::LaunchSpec =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid retained launch metadata")?;
        if spec != owner.spec() {
            return Err("Launch metadata changed; no unrelated launch file was removed".into());
        }
        private_files::remove(&launch, &bytes)?;
    }
    let mut uninstalled = owner;
    uninstalled.phase = "uninstalled".into();
    binding::store(data, &uninstalled)?;
    journal.phase = "complete".into();
    save(data, journal)?;
    Ok(result(journal))
}
fn result(journal: &Journal) -> Value {
    json!({"uninstalled":journal.phase=="complete","data_preserved":true,"data_dir":journal.cleanup.owner.data_dir,"backup":journal.backup,
        "package":journal.cleanup.owner.package,"package_cleanup_pending":journal.cleanup.owner.package.exists(),
        "native_acceptance":"unverified"})
}
fn key(package: &Path) -> String {
    package
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', r"\")
        .to_uppercase()
}
fn plan_file(data: &Path, package: &Path) -> PathBuf {
    data.join("control").join(format!(
        "code-cleanup-{:x}.json",
        Sha256::digest(key(package).as_bytes())
    ))
}
pub fn cleanup(data: &Path, selected: &Path) -> Result<Value, String> {
    files::validate(selected)?;
    let data = data
        .canonicalize()
        .map_err(|_| "Selected dataset unavailable")?;
    if windows_install::publication_pending(&data)? {
        return Err("Finish publication before removing referenced code".into());
    }
    let current = binding::read(&data)?.ok_or("Selected retained ownership missing")?;
    let global = windows_install::default_guard(current.development)?;
    let _installation = files::installation_lock(&data)?;
    let _owner = crate::instance::acquire_lock(&data)
        .map_err(|_| "Stop the selected executor before code cleanup")?;
    let _legacy = recovery::legacy_lock(&data)?;
    let selected = if selected.exists() {
        selected
            .canonicalize()
            .map_err(|_| "Code cleanup directory unavailable")?
    } else {
        selected.to_owned()
    };
    let record = plan_file(&data, &selected);
    let plan: Cleanup = if let Some(bytes) = private_files::read(&record, 2 * 1024 * 1024)? {
        serde_json::from_slice(&bytes).map_err(|_| "Invalid recorded code cleanup proof")?
    } else {
        let uninstall = private_files::read(&data.join(RECORD), 2 * 1024 * 1024)?
            .map(|bytes| {
                serde_json::from_slice::<Journal>(&bytes).map_err(|_| "Invalid uninstall proof")
            })
            .transpose()?;
        let plan = if let Some(journal) =
            uninstall.filter(|j| key(&j.cleanup.owner.package) == key(&selected))
        {
            journal.validate()?;
            if journal.phase != "complete" {
                return Err("Finish uninstall before removing its code".into());
            }
            journal.cleanup
        } else {
            let owner = binding::retired_for_cleanup(&data, &selected)?;
            let checked = package::inspect(&owner.package, owner.development)?;
            capture(&owner, &checked)?
        };
        let bytes =
            serde_json::to_vec_pretty(&plan).map_err(|_| "Cannot encode code cleanup proof")?;
        if bytes.len() > 2 * 1024 * 1024 {
            return Err("Code cleanup proof exceeds its bound".into());
        }
        private_files::write(&record, &bytes, None)?;
        plan
    };
    plan.validate()?;
    let package = &plan.owner.package;
    if plan.owner.data_dir != data
        || plan.owner.user_sid != current.user_sid
        || key(package) != key(&selected)
        || plan.owner.development != current.development
        || current.phase != "uninstalled" && current.package == *package
    {
        return Err("Cleanup target differs from retired ownership or is still current".into());
    }
    if package.exists() && selected != *package {
        return Err("Supply the exact existing package path for cleanup".into());
    }
    let executing = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|_| "Running CLI path unavailable")?;
    if executing.starts_with(package) {
        return Err("Run cleanup from a separate verified CLI outside the selected package".into());
    }
    let receipt = recovery::validate(&data)?;
    if receipt.database_id != current.database_id {
        return Err("Current retained data identity changed".into());
    }
    protect(&data, &receipt, &plan.owner)?;
    if let Some(global) = global.as_ref() {
        if discovery::uses_package(global, package)? || identity::package_is_registered(package)? {
            return Err(
                "Selected package is still the registered/default owner; code retained".into(),
            );
        }
    }
    let definition = windows_task::Definition::for_binding(&plan.owner)?;
    windows_scheduler::quiesce(&definition)?;
    windows_scheduler::remove_stopped(&definition)?;
    if !package.exists() {
        return Ok(json!({"package_removed":true,"already_absent":true,"data_preserved":true}));
    }
    files::owned_path(package, true)?;
    let actual = package::inventory(package)?;
    plan.remaining(&actual)?;
    // Hold all existing executable images before deleting any file. A live GUI,
    // Service or CLI prevents cleanup; no process is terminated by this command.
    let mut images = Vec::new();
    for name in ["oris-service.exe", "oris.exe", "oris-desktop.exe"] {
        if actual.contains(name) {
            images.push(Fence::acquire_for_cleanup(
                &package.join(name),
                &plan.files[name].sha256,
            )?);
        }
    }
    for (name, entry) in &plan.files {
        if matches!(
            name.as_str(),
            "oris-service.exe" | "oris.exe" | "oris-desktop.exe"
        ) {
            continue;
        }
        files::remove_hashed_code(&package.join(name), &entry.sha256, entry.bytes)?;
    }
    for image in images {
        image.remove()?;
    }
    let mut directories = BTreeSet::new();
    for name in plan.files.keys() {
        let mut parent = Path::new(name).parent();
        while let Some(path) = parent {
            if path.as_os_str().is_empty() {
                break;
            }
            directories.insert(package.join(path));
            parent = path.parent();
        }
    }
    let mut directories = directories.into_iter().collect::<Vec<_>>();
    directories.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
    for directory in directories {
        if directory.exists() {
            files::owned_path(&directory, true)?;
            fs::remove_dir(&directory)
                .map_err(|_| "Code directory is not empty; retained unknown contents")?;
        }
    }
    files::owned_path(package, true)?;
    fs::remove_dir(package)
        .map_err(|_| "Code root is not empty or is busy; cleanup remains pending")?;
    Ok(json!({"package_removed":true,"data_preserved":true,"cleanup_proof":record}))
}
fn message(text: &str, flags: u32) -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;
    let title: Vec<u16> = "ORIS".encode_utf16().chain(Some(0)).collect();
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), flags) }
}
pub fn launch_ui() -> Result<(), String> {
    let result = launch_ui_inner();
    if result.is_err() {
        message("ORIS removal could not start. Your data is kept. Check the installation before retrying.",
        windows_sys::Win32::UI::WindowsAndMessaging::MB_OK|windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR);
    }
    result
}
fn launch_ui_inner() -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO};
    let data = discovery::default_directory("service")?;
    let owner = binding::load(&data)?;
    if owner.development {
        return Err("User uninstall entry requires production ownership".into());
    }
    if message(
        "Remove ORIS? Your messages, settings and credentials will be kept.",
        MB_YESNO | MB_ICONQUESTION,
    ) != IDYES
    {
        return Ok(());
    }
    let checked = package::inspect(&owner.package, false)?;
    owner.same_package(&checked)?;
    let helper = discovery::local_data_directory()?
        .join("ORISService")
        .join("removal-helpers")
        .join(uuid::Uuid::new_v4().to_string());
    files::directory(&helper)?;
    let mut copied = std::collections::BTreeMap::new();
    for (name, entry) in &checked.manifest.files {
        if !(name == "oris.exe"
            || name == "oris.runtime.json"
            || !name.contains('/') && name.ends_with(".dll"))
        {
            continue;
        }
        let destination = helper.join(name);
        fs::copy(owner.package.join(name), &destination)
            .map_err(|_| "Cannot stage private uninstall helper")?;
        files::protect_copy(&destination)?;
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&destination)
            .map_err(|_| "Uninstall helper unavailable")?;
        use std::io::Read;
        let mut hash = Sha256::new();
        let mut buffer = [0u8; 65536];
        let mut size = 0u64;
        loop {
            let count = file
                .read(&mut buffer)
                .map_err(|_| "Cannot verify helper copy")?;
            if count == 0 {
                break;
            }
            size += count as u64;
            if size > entry.bytes {
                return Err("Uninstall helper grew during copy".into());
            }
            hash.update(&buffer[..count]);
        }
        if size != entry.bytes || format!("{:x}", hash.finalize()) != entry.sha256 {
            return Err("Uninstall helper digest differs from sealed code".into());
        }
        file.sync_all()
            .map_err(|_| "Cannot persist uninstall helper")?;
        copied.insert(name.clone(), entry.clone());
    }
    if !copied.contains_key("oris.exe") {
        return Err("Verified CLI helper was not staged".into());
    }
    private_files::write(&helper.join("removal-helper.json"),&serde_json::to_vec_pretty(&json!({
        "schema":1,"owner":owner,"data_dir":data,"files":copied,"purpose":"uninstall-recovery-helper"}))
        .map_err(|_|"Cannot encode removal helper proof")?,None)?;
    let mut command = std::process::Command::new(helper.join("oris.exe"));
    crate::platform::launch::clean_environment(&mut command);
    let logs = data.join("logs");
    files::directory(&logs)?;
    let log = files::append(&logs.join("uninstall-helper.log"))?;
    let output = log
        .try_clone()
        .map_err(|_| "Cannot retain uninstall diagnostics")?;
    command
        .args(["--data-dir"])
        .arg(&data)
        .args(["service", "uninstall-ui", "--launcher-pid"])
        .arg(std::process::id().to_string())
        .current_dir(&helper)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::from(output))
        .stderr(std::process::Stdio::from(log));
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x08000000);
    command
        .spawn()
        .map_err(|_| "Cannot launch independent uninstall helper")?;
    // The packaged primary must exit before the un-packaged CLI removes identity.
    Ok(())
}
fn wait_launcher(owner: &binding::Binding, pid: u32) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_INVALID_PARAMETER},
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    };
    let handle = unsafe { OpenProcess(0x00100000 | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return if unsafe { GetLastError() } == ERROR_INVALID_PARAMETER {
            Ok(())
        } else {
            Err("Launcher exit cannot be confirmed".into())
        };
    }
    struct Process(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for Process {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    let handle = Process(handle);
    let mut path = vec![0u16; 32768];
    let mut size = path.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut size) } == 0 {
        return Err("Launcher image cannot be confirmed".into());
    }
    let path = PathBuf::from(
        String::from_utf16(&path[..size as usize]).map_err(|_| "Invalid launcher image path")?,
    )
    .canonicalize()
    .map_err(|_| "Launcher image is unavailable")?;
    if path != owner.package.join("oris-service.exe") {
        return Err("Uninstall helper was not started by the bound primary".into());
    }
    if unsafe { WaitForSingleObject(handle.0, 20000) } != 0 {
        return Err("Primary launcher is still active; no identity was removed".into());
    }
    Ok(())
}
pub async fn uninstall_ui(data: &Path, parent: Option<u32>) -> Result<Value, String> {
    let result = uninstall_ui_inner(data, parent).await;
    if result.is_err() {
        message("ORIS removal could not finish. Your data is kept. Check the installation logs before retrying.",
        windows_sys::Win32::UI::WindowsAndMessaging::MB_OK|windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR);
    }
    result
}
async fn uninstall_ui_inner(data: &Path, parent: Option<u32>) -> Result<Value, String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDRETRY, MB_ICONINFORMATION, MB_OK, MB_RETRYCANCEL,
    };
    let owner = binding::read(data)?.ok_or("Installed owner is unavailable")?;
    if owner.development {
        return Err("Interactive uninstall requires production ownership".into());
    }
    windows_install::default_guard(false).map(drop)?;
    if let Some(pid) = parent {
        wait_launcher(&owner, pid)?;
    }
    apply(data).await?;
    loop {
        match cleanup(data,&owner.package) {
            Ok(_)=>{message("ORIS was removed. Your messages, settings and credentials were kept.",MB_OK|MB_ICONINFORMATION);return Ok(json!({"removed":true,"package_cleanup_pending":false,"data_preserved":true}));},
            Err(error)=>if message("Close all ORIS windows, then choose Retry to remove the remaining program files. Your data is kept.",MB_RETRYCANCEL|MB_ICONINFORMATION)!=IDRETRY {
                let _=error;return Ok(json!({"removed":true,"package_cleanup_pending":true,"data_preserved":true}));
            },
        }
    }
}
