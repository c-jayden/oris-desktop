//! Resumable exact-owner removal. Data, credentials, ledgers and backups remain
//! in place; deleting verified code is a separate explicit command.
use super::{
    windows_binding::Binding,
    windows_identity::Removal,
    windows_package::{self, Entry},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cleanup {
    pub owner: Binding,
    pub files: BTreeMap<String, Entry>,
}
impl Cleanup {
    pub fn validate(&self) -> Result<(), String> {
        self.owner.metadata()?;
        if self.owner.phase != "ready"
            || self.files.len() > 1026
            || [
                "oris-service.exe",
                "oris.exe",
                "oris-desktop.exe",
                "service-package.json",
            ]
            .iter()
            .any(|name| !self.files.contains_key(*name))
        {
            return Err("Code cleanup requires the captured complete installed owner".into());
        }
        let mut total = 0u64;
        for (name, entry) in &self.files {
            windows_package::relative(name)?;
            if entry.bytes > 512 * 1024 * 1024
                || entry.sha256.len() != 64
                || !entry
                    .sha256
                    .bytes()
                    .all(|v| v.is_ascii_digit() || matches!(v, b'a'..=b'f'))
            {
                return Err("Invalid cleanup digest/size proof".into());
            }
            total = total
                .checked_add(entry.bytes)
                .ok_or("Cleanup size overflow")?;
        }
        if total > 3 * 1024 * 1024 * 1024
            || self.files["service-package.json"].sha256 != self.owner.manifest_sha256
            || !self.owner.development
                && self
                    .files
                    .get("service-package.cat")
                    .is_none_or(|entry| entry.sha256 != self.owner.catalog_sha256)
        {
            return Err("Code cleanup differs from sealed ownership".into());
        }
        Ok(())
    }
    pub fn remaining(&self, actual: &BTreeSet<String>) -> Result<(), String> {
        self.validate()?;
        if actual.iter().any(|name| !self.files.contains_key(name)) {
            return Err("Unknown files remain in the package; none were swept recursively".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub schema: u32,
    pub phase: String,
    pub cleanup: Cleanup,
    pub backup: Option<PathBuf>,
    pub identity: Option<Removal>,
}
impl Journal {
    pub fn validate(&self) -> Result<(), String> {
        self.cleanup.validate()?;
        if self.schema != 1
            || !matches!(
                self.phase.as_str(),
                "staged"
                    | "stopped"
                    | "identity-removing"
                    | "identity-failed"
                    | "identity-removed"
                    | "complete"
            )
        {
            return Err("Invalid uninstall journal phase".into());
        }
        if let Some(backup) = &self.backup {
            if !backup.is_absolute()
                || !backup.starts_with(self.cleanup.owner.data_dir.join("backups"))
            {
                return Err("Uninstall backup differs from selected data".into());
            }
        } else if self.phase != "staged" {
            return Err("Stopped uninstall requires a current backup".into());
        }
        if let Some(identity) = &self.identity {
            identity.validate()?;
            if self.cleanup.owner.development
                || identity.user_sid != self.cleanup.owner.user_sid
                || identity.owner.external_location != self.cleanup.owner.package
                || Some(&identity.signer_sha256) != self.cleanup.owner.signer_sha256.as_ref()
            {
                return Err("Uninstall identity differs from captured owner".into());
            }
        } else if !self.cleanup.owner.development {
            return Err("Production uninstall requires exact identity proof".into());
        }
        Ok(())
    }
    pub fn matches(&self, current: &Binding) -> Result<(), String> {
        self.validate()?;
        let mut current = current.clone();
        if !matches!(current.phase.as_str(), "ready" | "removing" | "uninstalled") {
            return Err("Finish installation recovery before uninstall".into());
        }
        current.phase = "ready".into();
        if current != self.cleanup.owner {
            return Err(
                "Uninstall journal describes another owner; current installation retained".into(),
            );
        }
        Ok(())
    }
    pub fn may_request_removal(&self, explicit_retry: bool) -> bool {
        explicit_retry || matches!(self.phase.as_str(), "stopped" | "identity-failed")
    }
}
pub fn retained_outside(protected: &[PathBuf], removed: &Path) -> Result<(), String> {
    fn key(path: &Path) -> String {
        path.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', r"\")
            .trim_end_matches('\\')
            .to_uppercase()
    }
    let removed = key(removed);
    if protected.iter().any(|path| {
        let path = key(path);
        path == removed
            || path.starts_with(&(removed.clone() + r"\"))
            || removed.starts_with(&(path + r"\"))
    }) {
        return Err(
            "Retained data/backup/legacy credentials overlap OS package data or code cleanup"
                .into(),
        );
    }
    Ok(())
}

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{apply, cleanup, launch_ui, reconcile, uninstall_ui};

#[cfg(test)]
mod tests {
    use super::*;
    fn journal() -> Journal {
        let root = PathBuf::from(if cfg!(windows) {
            r"C:\fixture"
        } else {
            "/fixture"
        });
        let owner = Binding {
            schema: 1,
            installation_id: uuid::Uuid::new_v4().to_string(),
            phase: "ready".into(),
            user_sid: "S-1-5-21-123".into(),
            data_dir: root.join("data"),
            package: root.join("code"),
            database_id: uuid::Uuid::new_v4().to_string(),
            build_id: "fixture".into(),
            version: "1.0.0".into(),
            manifest_sha256: "a".repeat(64),
            catalog_sha256: String::new(),
            signer_sha256: None,
            development: true,
            supervised: true,
            workers: false,
        };
        let files = [
            "oris-service.exe",
            "oris.exe",
            "oris-desktop.exe",
            "service-package.json",
        ]
        .into_iter()
        .map(|name| {
            (
                name.into(),
                Entry {
                    sha256: "a".repeat(64),
                    bytes: 1,
                },
            )
        })
        .collect();
        Journal {
            schema: 1,
            phase: "staged".into(),
            cleanup: Cleanup { owner, files },
            backup: None,
            identity: None,
        }
    }
    #[test]
    fn resumed_uninstall_never_adopts_a_reinstalled_or_different_owner() {
        let journal = journal();
        let mut current = journal.cleanup.owner.clone();
        for phase in ["ready", "removing", "uninstalled"] {
            current.phase = phase.into();
            journal.matches(&current).unwrap();
        }
        current.installation_id = uuid::Uuid::new_v4().to_string();
        assert!(journal.matches(&current).is_err());
        current = journal.cleanup.owner.clone();
        current.phase = "changing".into();
        assert!(journal.matches(&current).is_err());
    }
    #[test]
    fn unknown_removal_is_observed_before_retry_and_uninstall_needs_a_backup() {
        let mut journal = journal();
        journal.phase = "stopped".into();
        assert!(journal.validate().is_err());
        journal.backup = Some(journal.cleanup.owner.data_dir.join("backups/current"));
        journal.validate().unwrap();
        assert!(journal.may_request_removal(false));
        journal.phase = "identity-removing".into();
        assert!(!journal.may_request_removal(false));
        assert!(journal.may_request_removal(true));
        journal.phase = "identity-removed".into();
        assert!(!journal.may_request_removal(false));
    }
    #[test]
    fn partial_cleanup_accepts_only_captured_paths_and_rejects_escape_or_new_files() {
        let mut journal = journal();
        let known = ["oris.exe".into()].into_iter().collect();
        journal.cleanup.remaining(&known).unwrap();
        assert!(journal
            .cleanup
            .remaining(&["user-notes.txt".into()].into_iter().collect())
            .is_err());
        journal.cleanup.files.insert(
            "../data/oris.sqlite".into(),
            Entry {
                sha256: "a".repeat(64),
                bytes: 1,
            },
        );
        assert!(journal.cleanup.validate().is_err());
    }
    #[test]
    fn retained_paths_cannot_overlap_removed_storage_in_either_direction() {
        let root = PathBuf::from(if cfg!(windows) {
            r"C:\fixture"
        } else {
            "/fixture"
        });
        let removed = root.join("Packages");
        retained_outside(&[root.join("data")], &removed).unwrap();
        assert!(retained_outside(&[removed.join("family/LocalState")], &removed).is_err());
        assert!(retained_outside(std::slice::from_ref(&root), &removed).is_err());
        retained_outside(&[root.join("PackagesBackup")], &removed).unwrap();
    }
}
