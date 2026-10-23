//! Per-user installed ownership. Connection clients read metadata only; the
//! executor validates prepared DB/fence under its owner lock before Core opens.
use super::launch::LaunchSpec;
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(windows)]
const MAX_JOURNAL: u64 = 4 * 1024 * 1024;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub schema: u32,
    pub installation_id: String,
    pub phase: String,
    pub user_sid: String,
    pub data_dir: PathBuf,
    pub package: PathBuf,
    pub database_id: String,
    pub build_id: String,
    pub version: String,
    pub manifest_sha256: String,
    pub catalog_sha256: String,
    pub signer_sha256: Option<String>,
    pub development: bool,
    pub supervised: bool,
    pub workers: bool,
}
fn hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|value| value.is_ascii_digit() || matches!(value, b'a'..=b'f'))
}
impl Binding {
    pub fn task_name(&self) -> String {
        format!("ORIS-Service-{}", self.installation_id)
    }
    pub fn spec(&self) -> LaunchSpec {
        LaunchSpec {
            data_dir: self.data_dir.clone(),
            resources: self.package.join("resources"),
            service_binary: self.package.join("oris-service.exe"),
            gui_app: Some(self.package.join("oris-desktop.exe")),
            installed: true,
        }
    }
    pub fn metadata(&self) -> Result<(), String> {
        if self.schema != 1
            || !matches!(
                self.phase.as_str(),
                "changing" | "ready" | "removing" | "uninstalled"
            )
            || uuid::Uuid::parse_str(&self.installation_id).is_err()
            || uuid::Uuid::parse_str(&self.database_id).is_err()
            || !self.data_dir.is_absolute()
            || !self.package.is_absolute()
            || self.data_dir.starts_with(&self.package)
            || self.package.starts_with(&self.data_dir)
            || !self.user_sid.starts_with("S-1-")
            || self.user_sid.len() > 184
            || !self.user_sid[2..]
                .bytes()
                .all(|value| value.is_ascii_digit() || value == b'-')
        {
            return Err("Invalid Windows installed ownership metadata".into());
        }
        if self.build_id.is_empty()
            || self.build_id.len() > 128
            || self.version.is_empty()
            || self.version.len() > 128
            || self
                .build_id
                .chars()
                .chain(self.version.chars())
                .any(char::is_control)
            || !hash(&self.manifest_sha256)
            || !self.catalog_sha256.is_empty() && !hash(&self.catalog_sha256)
            || self
                .signer_sha256
                .as_deref()
                .is_some_and(|value| !hash(value))
        {
            return Err("Invalid Windows package binding identity".into());
        }
        if !self.development
            && (!self.supervised
                || !self.workers
                || self.signer_sha256.is_none()
                || !hash(&self.catalog_sha256)
                || self.build_id == "development")
        {
            return Err("Production Windows ownership requires signed supervised workers".into());
        }
        Ok(())
    }
    #[cfg(windows)]
    pub fn same_package(&self, package: &super::windows_package::Verified) -> Result<(), String> {
        let manifest = &package.manifest;
        if manifest.build_id != self.build_id
            || manifest.version != self.version
            || manifest.development != self.development
            || package.manifest_sha256 != self.manifest_sha256
            || package.catalog_sha256 != self.catalog_sha256
            || package.signer_sha256 != self.signer_sha256
            || (!self.development && !package.release_payload_verified)
        {
            return Err("Windows installed package build/inventory/signer changed; reconcile before startup".into());
        }
        Ok(())
    }
}
#[cfg(windows)]
pub fn read(data: &Path) -> Result<Option<Binding>, String> {
    use crate::storage::private_files;
    super::windows_files::validate(data)?;
    let Some(bytes) = private_files::read(&data.join("control/windows-deployment.json"), 32768)?
    else {
        return Ok(None);
    };
    let binding: Binding =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid Windows installation binding")?;
    binding.metadata()?;
    if binding.data_dir
        != data
            .canonicalize()
            .map_err(|_| "Installed Windows data path unavailable")?
        || binding.user_sid != super::windows_security::current_identity()?.user_sid
    {
        return Err("Windows installed ownership differs from this user/dataset".into());
    }
    if binding.development {
        super::windows_runtime::validate_development_path(data)?;
    }
    if matches!(binding.phase.as_str(), "removing" | "uninstalled") {
        super::windows_files::validate(&binding.package)?;
        return Ok(Some(binding));
    }
    super::windows_files::inspect_directory(&binding.package)?;
    if binding
        .package
        .canonicalize()
        .map_err(|_| "Installed package unavailable")?
        != binding.package
    {
        return Err("Installed Windows package must be canonical".into());
    }
    Ok(Some(binding))
}
#[cfg(windows)]
pub fn load(data: &Path) -> Result<Binding, String> {
    if super::windows_install::publication_pending(data)? {
        return Err(
            "Installation publication is pending; reconcile before client/host activation".into(),
        );
    }
    let binding = read(data)?.ok_or("Windows installation is not bound")?;
    if binding.phase != "ready" {
        return Err("Windows installation recovery required; executor remains stopped".into());
    }
    let receipt =
        crate::storage::recovery::receipt(data)?.ok_or("Windows prepared-data receipt required")?;
    if receipt.schema != 1
        || receipt.contract != 1
        || receipt.phase != "ready"
        || receipt.database_id != binding.database_id
    {
        return Err("Windows prepared data differs from installed ownership".into());
    }
    let checked = super::windows_package::inspect(&binding.package, binding.development)?;
    binding.same_package(&checked)?;
    if !binding.development {
        super::windows_identity::validate_installed(&binding.package, &checked)?;
    }
    Ok(binding)
}
#[cfg(windows)]
pub fn store(data: &Path, binding: &Binding) -> Result<(), String> {
    binding.metadata()?;
    if binding.data_dir != data
        || binding.user_sid != super::windows_security::current_identity()?.user_sid
    {
        return Err("Cannot publish another Windows user's ownership".into());
    }
    let bytes =
        serde_json::to_vec_pretty(binding).map_err(|_| "Cannot encode Windows ownership")?;
    if bytes.len() > 32768 {
        return Err("Windows ownership exceeds the supported metadata bound".into());
    }
    crate::storage::private_files::put(&data.join("control/windows-deployment.json"), &bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn fixture() -> Binding {
        Binding {
            schema: 1,
            installation_id: uuid::Uuid::new_v4().to_string(),
            phase: "changing".into(),
            user_sid: "S-1-5-21-123".into(),
            data_dir: PathBuf::from(if cfg!(windows) {
                r"C:\fixture\data"
            } else {
                "/fixture/data"
            }),
            package: PathBuf::from(if cfg!(windows) {
                r"C:\fixture\package"
            } else {
                "/fixture/package"
            }),
            database_id: uuid::Uuid::new_v4().to_string(),
            build_id: "fixture".into(),
            version: "0.1.0".into(),
            manifest_sha256: "a".repeat(64),
            catalog_sha256: String::new(),
            signer_sha256: None,
            development: true,
            supervised: true,
            workers: false,
        }
    }
    #[test]
    fn binding_scope_and_production_policy_cannot_be_claimed_by_flags() {
        let mut binding = fixture();
        binding.metadata().unwrap();
        let name = binding.task_name();
        binding.installation_id = uuid::Uuid::new_v4().to_string();
        assert_ne!(name, binding.task_name());
        binding.development = false;
        assert!(binding.metadata().is_err());
        binding.signer_sha256 = Some("b".repeat(64));
        binding.catalog_sha256 = "c".repeat(64);
        binding.workers = true;
        binding.metadata().unwrap();
        binding.phase = "copied".into();
        assert!(binding.metadata().is_err());
    }
    #[test]
    fn overlapping_data_and_package_or_invalid_sids_are_rejected() {
        let mut binding = fixture();
        binding.package = binding.data_dir.join("package");
        assert!(binding.metadata().is_err());
        let mut binding = fixture();
        binding.user_sid = "S-1-5;other".into();
        assert!(binding.metadata().is_err());
    }
    #[test]
    fn journal_recovers_only_the_exact_previous_owner_before_binding_publication() {
        let mut previous = fixture();
        previous.phase = "ready".into();
        let next = fixture();
        let mut journal = Journal {
            schema: 1,
            phase: "staged".into(),
            previous: Some(previous.clone()),
            next: next.clone(),
            backup: previous.data_dir.join("backups/fixture"),
            legacy_startup: None,
            identity: None,
            default_entry: None,
            shortcuts: None,
            programs: None,
            legacy_helper: None,
        };
        assert_eq!(
            journal.resume(Some(&previous)).unwrap(),
            (next.clone(), true)
        );
        let mut unrelated = previous.clone();
        unrelated.manifest_sha256 = "d".repeat(64);
        assert!(journal.resume(Some(&unrelated)).is_err());
        assert!(journal.resume(None).is_err());
        journal.phase = "tasks-prepared".into();
        assert!(journal.resume(Some(&previous)).is_err());
        let mut ready = next.clone();
        ready.phase = "ready".into();
        assert_eq!(journal.resume(Some(&ready)).unwrap(), (ready, false));
        journal.phase = "staged".into();
        journal.previous = None;
        assert_eq!(journal.resume(None).unwrap(), (next, true));
    }
    #[test]
    fn identity_deployment_is_not_reissued_after_unknown_or_confirmed_success() {
        let mut journal = Journal {
            schema: 1,
            phase: "staged".into(),
            previous: None,
            next: fixture(),
            backup: PathBuf::from("unused"),
            legacy_startup: None,
            identity: None,
            default_entry: None,
            shortcuts: None,
            programs: None,
            legacy_helper: None,
        };
        assert!(journal.may_request_identity(false));
        for phase in [
            "identity-registering",
            "identity-ready",
            "tasks-prepared",
            "ready",
        ] {
            journal.phase = phase.into();
            assert!(!journal.may_request_identity(false), "{phase}");
            assert!(journal.may_request_identity(true));
        }
        journal.phase = "identity-failed".into();
        assert!(journal.may_request_identity(false));
    }
}

#[cfg(windows)]
pub fn stage(
    data: &Path,
    package: &Path,
    development: bool,
    workers: bool,
    rollback: bool,
    default_guard: Option<&super::windows_discovery::Guard>,
) -> Result<Binding, String> {
    let package = package.canonicalize().map_err(|_| "Package unavailable")?;
    let checked = super::windows_package::inspect(&package, development)?;
    let data = if development {
        super::windows_runtime::preflight_for_install(data)?
    } else {
        super::windows_preparation::for_install(
            data,
            checked
                .signer_sha256
                .as_deref()
                .ok_or("Production signer missing")?,
        )?
    };
    let _owner = crate::instance::acquire_lock(&data)
        .map_err(|_| "Stop the executor before staging installed ownership")?;
    let legacy = crate::storage::recovery::legacy_lock(&data)?;
    let receipt = crate::storage::recovery::validate(&data)?;
    if checked.manifest.development != development
        || (!development && !checked.release_payload_verified)
    {
        return Err("Package cannot claim requested installed trust mode".into());
    }
    if development && workers {
        return Err("Development owner staging requires disabled workers".into());
    }
    if let Some(previous) = read(&data)? {
        if !matches!(previous.phase.as_str(), "ready" | "uninstalled") {
            return Err("Windows ownership recovery required before another stage".into());
        }
        if previous.signer_sha256 != checked.signer_sha256 {
            return Err(
                "Windows package signer changed; explicit signer transition required".into(),
            );
        }
    }
    let binding = Binding {
        schema: 1,
        installation_id: uuid::Uuid::new_v4().to_string(),
        phase: "changing".into(),
        user_sid: super::windows_security::current_identity()?.user_sid,
        data_dir: data.clone(),
        package,
        database_id: receipt.database_id,
        build_id: checked.manifest.build_id.clone(),
        version: checked.manifest.version.clone(),
        manifest_sha256: checked.manifest_sha256.clone(),
        catalog_sha256: checked.catalog_sha256.clone(),
        signer_sha256: checked.signer_sha256.clone(),
        development,
        supervised: true,
        workers,
    };
    let previous = read(&data)?;
    let shortcuts = if development {
        None
    } else {
        Some(super::windows_shortcuts::capture(
            &binding,
            previous.as_ref(),
            legacy.as_ref().map(|guard| guard.executable()),
        )?)
    };
    let default_entry = if development {
        None
    } else {
        Some(super::windows_discovery::capture(
            default_guard.ok_or("User-wide installation guard required")?,
            previous.as_ref().filter(|owner| owner.phase == "ready"),
            &binding,
        )?)
    };
    let identity = if development {
        None
    } else {
        Some(super::windows_identity::capture(
            &binding.package,
            &checked,
            previous.as_ref().filter(|owner| owner.phase == "ready"),
            legacy.as_ref().map(|guard| guard.executable()),
            rollback,
        )?)
    };
    let legacy_startup = if development {
        None // Developer fixtures never inspect or alter real startup entries.
    } else if let Some(legacy) = &legacy {
        Some(super::windows_startup::capture(legacy.executable())?)
    } else {
        super::windows_startup::require_absent()?;
        None
    };
    let programs = if development {
        None
    } else {
        Some(super::windows_programs::capture(
            &binding,
            previous.as_ref(),
            legacy.as_ref().map(|guard| guard.executable()),
        )?)
    };
    let legacy_helper = if development {
        None
    } else {
        super::windows_legacy_helper::capture(
            &data,
            &binding,
            legacy.as_ref().map(|guard| guard.executable()),
        )?
    };
    let backup = crate::storage::recovery::snapshot_locked(&data)?;
    save_journal(
        &data,
        &Journal {
            schema: 1,
            phase: "staged".into(),
            previous: previous.clone(),
            next: binding.clone(),
            backup,
            legacy_startup,
            identity,
            default_entry,
            shortcuts,
            programs,
            legacy_helper,
        },
    )?;
    store(&data, &binding)?;
    if let Some(previous) = previous {
        super::windows_scheduler::quiesce(&super::windows_task::Definition::for_binding(
            &previous,
        )?)?;
    }
    Ok(binding)
}
#[cfg(windows)]
pub fn retired_for_cleanup(data: &Path, package: &Path) -> Result<Binding, String> {
    let journal = journal(data)?;
    if journal.phase != "ready" {
        return Err("Finish installation recovery before retired cleanup".into());
    }
    let mut current = read(data)?.ok_or("Current ownership metadata missing")?;
    if !matches!(current.phase.as_str(), "ready" | "uninstalled") {
        return Err("An owner transition is still pending".into());
    }
    current.phase = "ready".into();
    if current != journal.next {
        return Err("Installation journal no longer describes this owner".into());
    }
    let mut previous = journal
        .previous
        .ok_or("No recorded retired owner for code cleanup")?;
    if previous.package != package
        || previous.data_dir != data
        || previous.user_sid != current.user_sid
    {
        return Err("Selected package is not the recorded retired owner".into());
    }
    previous.phase = "ready".into();
    previous.metadata()?;
    Ok(previous)
}
#[cfg(windows)]
pub fn status(data: &Path) -> Result<serde_json::Value, String> {
    let Some(binding) = read(data)? else {
        return Ok(serde_json::json!({"bound":false,"installed":false}));
    };
    let task =
        super::windows_scheduler::status(&super::windows_task::Definition::for_binding(&binding)?)?;
    Ok(
        serde_json::json!({"bound":true,"binding":binding,"task":task,"native_acceptance":"unverified"}),
    )
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub schema: u32,
    pub phase: String,
    pub previous: Option<Binding>,
    pub next: Binding,
    pub backup: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_startup: Option<super::windows_startup::Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::windows_identity::Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_entry: Option<super::windows_discovery::Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<super::windows_shortcuts::Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub programs: Option<super::windows_programs::Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_helper: Option<super::windows_legacy_helper::Plan>,
}
impl Journal {
    fn may_request_identity(&self, explicit_retry: bool) -> bool {
        explicit_retry || matches!(self.phase.as_str(), "staged" | "identity-failed")
    }
    fn resume(&self, current: Option<&Binding>) -> Result<(Binding, bool), String> {
        if let Some(current) = current {
            let mut comparison = current.clone();
            comparison.phase = self.next.phase.clone();
            if comparison == self.next {
                return Ok((current.clone(), false));
            }
        }
        // The journal is published before the changing binding. A crash in
        // between may leave exactly the recorded previous owner (or no owner
        // on a first install). Never adopt an unrelated or later-phase owner.
        if self.phase == "staged" && current == self.previous.as_ref() {
            return Ok((self.next.clone(), true));
        }
        Err("Windows owner fields differ from the immutable journal".into())
    }
}
#[cfg(windows)]
fn journal(data: &Path) -> Result<Journal, String> {
    let bytes = crate::storage::private_files::read(
        &data.join("control/windows-install-journal.json"),
        MAX_JOURNAL,
    )?
    .ok_or("Windows install journal missing")?;
    let journal: Journal =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid Windows install journal")?;
    if journal.schema != 1
        || !matches!(
            journal.phase.as_str(),
            "staged"
                | "identity-registering"
                | "identity-failed"
                | "identity-ready"
                | "tasks-prepared"
                | "ready"
        )
        || journal.next.data_dir != data
    {
        return Err("Windows install journal identity/phase changed".into());
    }
    journal.next.metadata()?;
    if let Some(shortcuts) = &journal.shortcuts {
        shortcuts.matches(&journal.next)?;
    }
    if let Some(programs) = &journal.programs {
        programs.matches(&journal.next)?;
    }
    if let Some(helper) = &journal.legacy_helper {
        helper.matches(&journal.next)?;
    }
    if let Some(default) = &journal.default_entry {
        default.validate()?;
        if journal.next.development
            || default.next != super::windows_discovery::Entry::from_binding(&journal.next)?
        {
            return Err("Installed default transition differs from staged ownership".into());
        }
    }
    if let Some(identity) = &journal.identity {
        identity.validate()?;
        if journal.next.development
            || identity.user_sid != journal.next.user_sid
            || identity.next.external_location != journal.next.package
            || journal.next.signer_sha256.as_ref() != Some(&identity.signer_sha256)
        {
            return Err("Identity transition differs from installed ownership".into());
        }
    }
    if let Some(startup) = &journal.legacy_startup {
        startup.validate()?;
        if journal.next.development || startup.user_sid != journal.next.user_sid {
            return Err("Legacy startup is outside this installation's user/trust mode".into());
        }
    }
    if !journal.backup.is_absolute() || !journal.backup.starts_with(data.join("backups")) {
        return Err("Windows journal backup does not belong to this dataset".into());
    }
    if let Some(previous) = &journal.previous {
        previous.metadata()?;
        if previous.data_dir != data || previous.user_sid != journal.next.user_sid {
            return Err("Windows prior owner differs from staged user/dataset".into());
        }
    }
    Ok(journal)
}
#[cfg(windows)]
fn save_journal(data: &Path, journal: &Journal) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(journal)
        .map_err(|_| "Cannot encode Windows installation journal")?;
    if bytes.len() as u64 > MAX_JOURNAL {
        return Err("Windows installation journal exceeds its supported metadata bound".into());
    }
    crate::storage::private_files::put(&data.join("control/windows-install-journal.json"), &bytes)
}
#[cfg(windows)]
pub fn staged_development(data: &Path) -> Result<bool, String> {
    Ok(journal(data)?.next.development)
}
#[cfg(windows)]
pub fn launcher_plan(
    data: &Path,
    owner: &Binding,
) -> Result<Option<super::windows_shortcuts::Plan>, String> {
    let journal = journal(data)?;
    let mut expected = owner.clone();
    expected.phase = journal.next.phase.clone();
    if expected != journal.next {
        return Err("Launcher journal belongs to another installed owner".into());
    }
    if let Some(plan) = &journal.shortcuts {
        plan.matches(owner)?;
    }
    Ok(journal.shortcuts)
}
#[cfg(windows)]
pub fn staged_for_publication(
    data: &Path,
    publication: &super::windows_publication::Publication,
) -> Result<bool, String> {
    if crate::storage::private_files::read(
        &data.join("control/windows-install-journal.json"),
        MAX_JOURNAL,
    )?
    .is_none()
    {
        return Ok(false);
    }
    let journal = journal(data)?;
    if publication.binding_matches(&journal.next).is_ok() {
        return Ok(true);
    }
    if journal.phase == "ready" {
        return Ok(false);
    }
    Err("Another binding transition is pending; it was not replaced".into())
}
#[cfg(windows)]
pub fn commit_stopped(
    data: &Path,
    default_guard: Option<&super::windows_discovery::Guard>,
) -> Result<Binding, String> {
    commit_stopped_with_identity_retry(data, false, default_guard)
}
#[cfg(windows)]
pub fn commit_stopped_with_identity_retry(
    data: &Path,
    retry_identity: bool,
    default_guard: Option<&super::windows_discovery::Guard>,
) -> Result<Binding, String> {
    let _owner = crate::instance::acquire_lock(data)
        .map_err(|_| "Executor is still running; installation remains stopped")?;
    let mut journal = journal(data)?;
    let (current, publish_changing) = journal.resume(read(data)?.as_ref())?;
    crate::storage::recovery::path(&journal.backup, false)?;
    if crate::storage::private_files::read(&journal.backup.join("manifest.json"), 2 * 1024 * 1024)?
        .is_none()
    {
        return Err("Windows cutover backup manifest missing".into());
    }
    let legacy = crate::storage::recovery::legacy_lock(data)?;
    let receipt = crate::storage::recovery::validate(data)?;
    if receipt.database_id != current.database_id {
        return Err("Prepared database differs from installation journal".into());
    }
    let package = super::windows_package::inspect(&current.package, current.development)?;
    current.same_package(&package)?;
    if !current.development
        && package.manifest.installation_contract
            != crate::runtime_identity("service")["installation_contract"]
    {
        return Err("This Windows build cannot publish production installed ownership yet".into());
    }
    if retry_identity && current.development {
        return Err("Explicit identity retry applies only to a production transition".into());
    }
    if !current.development {
        default_guard.ok_or("User-wide installation guard required")?;
        let default = journal
            .default_entry
            .as_ref()
            .ok_or("Production installed default journal required")?;
        if default.next != super::windows_discovery::Entry::from_binding(&current)? {
            return Err("Installed default target differs from current cutover".into());
        }
        let identity = journal
            .identity
            .as_ref()
            .ok_or("Production identity transition journal required")?;
        super::windows_identity::validate_target(identity, &current.package, &package)?;
        journal
            .shortcuts
            .as_ref()
            .ok_or("Production launcher recovery plan required")?
            .matches(&current)?;
        journal
            .programs
            .as_ref()
            .ok_or("Production uninstall entry plan required")?
            .matches(&current)?;
    }
    if publish_changing {
        store(data, &current)?;
    }
    if let Some(previous) = &journal.previous {
        let definition = super::windows_task::Definition::for_binding(previous)?;
        super::windows_scheduler::quiesce(&definition)?;
    }
    let _legacy_uninstaller = if let Some(helper) = &journal.legacy_helper {
        super::windows_legacy_helper::publish(
            data,
            helper,
            &current,
            legacy
                .as_ref()
                .ok_or("Legacy helper requires held image/data fence")?
                .executable(),
        )?
    } else {
        None
    };
    if !current.development {
        if let Some(startup) = &journal.legacy_startup {
            let fence = legacy
                .as_ref()
                .ok_or("Legacy startup requires the prepared image/data fence")?;
            super::windows_startup::remove_under_legacy_lock(startup, fence.executable())?;
        }
        super::windows_startup::require_absent()?;
        super::windows_programs::publish(
            journal
                .programs
                .as_ref()
                .ok_or("Production uninstall entry plan missing")?,
            &current,
        )?;
        let allow_request = journal.may_request_identity(retry_identity);
        journal.phase = "identity-registering".into();
        save_journal(data, &journal)?;
        let identity = journal
            .identity
            .as_ref()
            .ok_or("Identity transition missing")?;
        match super::windows_identity::apply(identity, &current.package, &package, allow_request) {
            super::windows_identity::Attempt::Ready => {
                journal.phase = "identity-ready".into();
                save_journal(data, &journal)?;
            }
            super::windows_identity::Attempt::Failed(message) => {
                journal.phase = "identity-failed".into();
                save_journal(data, &journal)?;
                return Err(message);
            }
            super::windows_identity::Attempt::Unknown(message) => return Err(message),
        }
    }
    let definition = super::windows_task::Definition::for_binding(&current)?;
    // No-start is the commit primitive. Enabling/running happens only after the
    // data/legacy locks are dropped and the ready owner is durably published.
    let config = crate::storage::private_files::read(&data.join("config.toml"), 2 * 1024 * 1024)?
        .ok_or("Prepared Windows configuration missing")?;
    let config: toml::Value = toml::from_str(
        std::str::from_utf8(&config).map_err(|_| "Prepared configuration is not UTF-8")?,
    )
    .map_err(|_| "Invalid prepared configuration")?;
    let login = config
        .get("settings")
        .and_then(|value| value.get("autostart"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    super::windows_scheduler::prepare(&definition, login)?;
    super::windows_scheduler::set_login(&definition, login)?;
    super::windows_scheduler::quiesce(&definition)?;
    journal.phase = "tasks-prepared".into();
    save_journal(data, &journal)?;
    if !current.development {
        super::windows_shortcuts::publish(
            journal
                .shortcuts
                .as_ref()
                .ok_or("Production launcher journal required")?,
            &current,
        )?;
    }
    let mut ready = current;
    ready.phase = "ready".into();
    crate::storage::private_files::put(
        &data.join("control/launch.json"),
        &serde_json::to_vec_pretty(&ready.spec())
            .map_err(|_| "Cannot encode bound launch metadata")?,
    )?;
    if !ready.development {
        super::windows_discovery::publish(
            default_guard.ok_or("User-wide installation guard missing")?,
            journal
                .default_entry
                .as_ref()
                .ok_or("Installed default transition missing")?,
            &ready,
        )?;
    }
    // The index may point at a changing owner while publication is interrupted;
    // readers refuse that state. Publish ready only after both metadata paths
    // agree, so an explicit data-dir start cannot bypass incomplete discovery.
    store(data, &ready)?;
    journal.next = ready.clone();
    journal.phase = "ready".into();
    save_journal(data, &journal)?;
    Ok(ready)
}
