//! Exact per-user launcher links. No shortcut search/Resolve, shared-folder ACL
//! rewrite, arbitrary shell command or silent adoption of a customized target.
use super::windows_binding::Binding;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::PathBuf};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub target: PathBuf,
    pub arguments: String,
    pub directory: PathBuf,
    pub description: String,
}
impl Spec {
    pub fn for_binding(binding: &Binding) -> Result<Self, String> {
        binding.metadata()?;
        if binding.development {
            return Err("Developer fixtures cannot claim user launcher links".into());
        }
        Ok(Self {
            target: binding.spec().service_binary,
            arguments: String::new(),
            directory: binding.package.clone(),
            description: format!(
                "ORIS:{}:{}:{}",
                binding.installation_id, binding.database_id, binding.manifest_sha256
            ),
        })
    }
    pub fn legacy_target(&self, executable: &std::path::Path) -> bool {
        self.target == executable && self.arguments.is_empty()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub slot: String,
    pub before: Option<Vec<u8>>,
    pub next: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema: u32,
    pub user_sid: String,
    pub installation_id: String,
    pub database_id: String,
    pub manifest_sha256: String,
    pub spec: Spec,
    pub links: Vec<Link>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Keep,
    Replace,
}
impl Link {
    pub fn change(&self, current: Option<&[u8]>, is_next: bool) -> Result<Change, String> {
        if is_next && current.is_some() {
            return Ok(Change::Keep);
        }
        if current == self.before.as_deref() {
            return Ok(Change::Replace);
        }
        Err("Launcher link changed after capture; no user shortcut was overwritten".into())
    }
}
impl Plan {
    pub fn matches(&self, binding: &Binding) -> Result<(), String> {
        if self.schema != 1
            || self.user_sid != binding.user_sid
            || self.installation_id != binding.installation_id
            || self.database_id != binding.database_id
            || self.manifest_sha256 != binding.manifest_sha256
            || self.spec != Spec::for_binding(binding)?
            || self.links.is_empty()
            || self.links.len() > 3
        {
            return Err("Launcher plan differs from installed ownership".into());
        }
        let mut slots = BTreeSet::new();
        for link in &self.links {
            if !matches!(
                link.slot.as_str(),
                "programs" | "programs-folder" | "desktop"
            ) || !slots.insert(&link.slot)
                || link.next.is_empty()
                || link.next.len() > 65536
                || link
                    .before
                    .as_ref()
                    .is_some_and(|v| v.is_empty() || v.len() > 65536)
            {
                return Err("Invalid bounded launcher link slot/bytes".into());
            }
        }
        if !slots.contains(&"programs".to_string())
            && !slots.contains(&"programs-folder".to_string())
        {
            return Err("Installed launcher requires an owned Start menu entry".into());
        }
        Ok(())
    }
}
#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{capture, publish, remove};

#[cfg(test)]
mod tests {
    use super::*;
    fn binding() -> Binding {
        let root = PathBuf::from(if cfg!(windows) {
            r"C:\fixture"
        } else {
            "/fixture"
        });
        Binding {
            schema: 1,
            installation_id: uuid::Uuid::new_v4().to_string(),
            phase: "changing".into(),
            user_sid: "S-1-5-21-123".into(),
            data_dir: root.join("data"),
            package: root.join("package"),
            database_id: uuid::Uuid::new_v4().to_string(),
            build_id: "fixture".into(),
            version: "1.0.0".into(),
            manifest_sha256: "a".repeat(64),
            catalog_sha256: "b".repeat(64),
            signer_sha256: Some("c".repeat(64)),
            development: false,
            workers: true,
            supervised: true,
        }
    }
    #[test]
    fn links_target_only_the_bound_primary_and_keep_recovery_identity() {
        let binding = binding();
        let spec = Spec::for_binding(&binding).unwrap();
        assert_eq!(spec.target, binding.package.join("oris-service.exe"));
        assert!(spec.arguments.is_empty());
        let plan = Plan {
            schema: 1,
            user_sid: binding.user_sid.clone(),
            installation_id: binding.installation_id.clone(),
            database_id: binding.database_id.clone(),
            manifest_sha256: binding.manifest_sha256.clone(),
            spec,
            links: vec![Link {
                slot: "programs".into(),
                before: None,
                next: vec![1],
            }],
        };
        plan.matches(&binding).unwrap();
        let mut changed = binding.clone();
        changed.installation_id = uuid::Uuid::new_v4().to_string();
        assert!(plan.matches(&changed).is_err());
        changed = binding;
        changed.development = true;
        assert!(Spec::for_binding(&changed).is_err());
    }
    #[test]
    fn partial_publication_is_idempotent_but_a_customized_or_missing_old_link_is_not_adopted() {
        let link = Link {
            slot: "programs".into(),
            before: Some(vec![1, 2]),
            next: vec![3, 4],
        };
        assert_eq!(link.change(Some(&[1, 2]), false).unwrap(), Change::Replace);
        assert_eq!(link.change(Some(&[3, 4]), true).unwrap(), Change::Keep);
        assert!(link.change(Some(&[9]), false).is_err());
        assert!(link.change(None, false).is_err());
        let fresh = Link {
            slot: "programs".into(),
            before: None,
            next: vec![3],
        };
        assert_eq!(fresh.change(None, false).unwrap(), Change::Replace);
    }
    #[test]
    fn an_old_executable_prefix_or_extra_arguments_do_not_prove_legacy_ownership() {
        let binding = binding();
        let mut spec = Spec::for_binding(&binding).unwrap();
        assert!(spec.legacy_target(&spec.target));
        spec.arguments = "--other-data".into();
        assert!(!spec.legacy_target(&spec.target));
        spec.arguments.clear();
        assert!(!spec.legacy_target(&binding.package.join("oris.exe")));
    }
}
