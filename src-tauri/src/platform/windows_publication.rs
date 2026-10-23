//! Immutable install intent survives code-copy and binding publication crashes.
use super::{windows_binding::Binding, windows_package::Verified};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
pub fn mode(
    development: bool,
    workers: bool,
    runtime_contract: u32,
    package: &Verified,
) -> Result<(), String> {
    if !package.manifest.supported_database_schemas.contains(&6) {
        return Err("Package cannot run the current prepared database schema; choose compatible rollback or forward repair".into());
    }
    if development != package.manifest.development {
        return Err("Requested installation mode differs from the verified package".into());
    }
    if development {
        if workers {
            return Err("Development installed fixtures require disabled workers".into());
        }
    } else if runtime_contract != 1
        || package.manifest.installation_contract != 1
        || !workers
        || !package.release_payload_verified
        || package.signer_sha256.is_none()
    {
        return Err("Production installation requires supported runtime, signed contract and supervised workers".into());
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    pub schema: u32,
    pub operation_id: String,
    pub phase: String,
    pub user_sid: String,
    pub data_dir: PathBuf,
    pub database_id: String,
    pub source: PathBuf,
    pub target: PathBuf,
    pub manifest_sha256: String,
    pub catalog_sha256: String,
    pub signer_sha256: Option<String>,
    pub development: bool,
    pub workers: bool,
    pub rollback: bool,
    pub build_id: String,
    pub version: String,
}
impl Publication {
    pub fn validate(&self) -> Result<(), String> {
        let binding = Binding {
            schema: 1,
            installation_id: self.operation_id.clone(),
            phase: "changing".into(),
            user_sid: self.user_sid.clone(),
            data_dir: self.data_dir.clone(),
            package: self.target.clone(),
            database_id: self.database_id.clone(),
            build_id: self.build_id.clone(),
            version: self.version.clone(),
            manifest_sha256: self.manifest_sha256.clone(),
            catalog_sha256: self.catalog_sha256.clone(),
            signer_sha256: self.signer_sha256.clone(),
            development: self.development,
            supervised: true,
            workers: self.workers,
        };
        binding.metadata()?;
        if self.schema != 1
            || !matches!(
                self.phase.as_str(),
                "planned" | "copied" | "binding-staged" | "ready"
            )
            || !self.source.is_absolute()
            || self.source.starts_with(&self.target)
            || self.target.starts_with(&self.source)
            || self.source.starts_with(&self.data_dir)
            || self.data_dir.starts_with(&self.source)
            || self.development && self.workers
        {
            return Err("Invalid immutable Windows publication intent".into());
        }
        Ok(())
    }
    pub fn package_matches(&self, package: &Verified) -> Result<(), String> {
        self.validate()?;
        if self.manifest_sha256 != package.manifest_sha256
            || self.catalog_sha256 != package.catalog_sha256
            || self.signer_sha256 != package.signer_sha256
            || self.development != package.manifest.development
            || self.build_id != package.manifest.build_id
            || self.version != package.manifest.version
        {
            return Err(
                "Publication package changed; restore/reconcile the recorded artifact".into(),
            );
        }
        Ok(())
    }
    pub fn same_request(&self, request: &Self) -> Result<(), String> {
        self.validate()?;
        request.validate()?;
        let mut compare = request.clone();
        compare.operation_id = self.operation_id.clone();
        compare.phase = self.phase.clone();
        if compare != *self {
            return Err("Another publication is pending; recover its exact request first".into());
        }
        Ok(())
    }
    #[cfg(windows)]
    pub fn binding_matches(&self, binding: &Binding) -> Result<(), String> {
        self.validate()?;
        if binding.data_dir != self.data_dir
            || binding.database_id != self.database_id
            || binding.user_sid != self.user_sid
            || binding.package != self.target
            || binding.manifest_sha256 != self.manifest_sha256
            || binding.catalog_sha256 != self.catalog_sha256
            || binding.signer_sha256 != self.signer_sha256
            || binding.development != self.development
            || binding.workers != self.workers
            || binding.build_id != self.build_id
            || binding.version != self.version
        {
            return Err("Installed binding differs from immutable publication intent".into());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows_package::{Identity, Manifest};
    fn package(development: bool) -> Verified {
        Verified {
            manifest: Manifest {
                schema: 1,
                layout: "windows-user-session-service".into(),
                contract: 1,
                installation_contract: if development { 0 } else { 1 },
                identifier: "com.jaydenh.oris.release".into(),
                client_identifier: "com.jaydenh.oris.release.client".into(),
                version: "1.0.0".into(),
                build_id: "fixture".into(),
                development,
                signer_sha256: if development {
                    None
                } else {
                    Some("c".repeat(64))
                },
                service: "oris-service.exe".into(),
                cli: "oris.exe".into(),
                client: "oris-desktop.exe".into(),
                resources: "resources".into(),
                identity: Identity {
                    name: "JaydenH.ORIS".into(),
                    publisher: "CN=Fixture".into(),
                    version: "1.0.0.0".into(),
                    application_id: "OrisDesktop".into(),
                    executable: "oris-service.exe".into(),
                },
                supported_database_schemas: vec![6],
                files: Default::default(),
            },
            manifest_sha256: "a".repeat(64),
            catalog_sha256: if development {
                String::new()
            } else {
                "b".repeat(64)
            },
            signer_sha256: if development {
                None
            } else {
                Some("c".repeat(64))
            },
            release_payload_verified: !development,
        }
    }
    fn intent() -> Publication {
        let root = PathBuf::from(if cfg!(windows) {
            r"C:\fixture"
        } else {
            "/fixture"
        });
        Publication {
            schema: 1,
            operation_id: uuid::Uuid::new_v4().to_string(),
            phase: "planned".into(),
            user_sid: "S-1-5-21-123".into(),
            data_dir: root.join("data"),
            database_id: uuid::Uuid::new_v4().to_string(),
            source: root.join("source"),
            target: root.join("target"),
            manifest_sha256: "a".repeat(64),
            catalog_sha256: String::new(),
            signer_sha256: None,
            development: true,
            workers: false,
            rollback: false,
            build_id: "fixture".into(),
            version: "1.0.0".into(),
        }
    }
    #[test]
    fn actual_runtime_and_package_policy_cannot_be_bypassed_by_development_flags() {
        mode(true, false, 0, &package(true)).unwrap();
        assert!(mode(true, true, 0, &package(true)).is_err());
        assert!(mode(false, true, 0, &package(false)).is_err());
        mode(false, true, 1, &package(false)).unwrap();
        assert!(mode(false, false, 1, &package(false)).is_err());
        assert!(mode(true, false, 1, &package(false)).is_err());
        let mut old = package(false);
        old.manifest.supported_database_schemas = vec![1, 2, 3];
        assert!(mode(false, true, 1, &old).is_err());
    }
    #[test]
    fn interrupted_publication_keeps_exact_dataset_artifact_and_activation_policy() {
        let mut old = intent();
        let mut retry = old.clone();
        retry.operation_id = uuid::Uuid::new_v4().to_string();
        old.phase = "copied".into();
        old.same_request(&retry).unwrap();
        retry.rollback = true;
        assert!(old.same_request(&retry).is_err());
        retry.rollback = false;
        retry.target.set_file_name("foreign");
        assert!(old.same_request(&retry).is_err());
        old.package_matches(&package(true)).unwrap();
        let mut changed = package(true);
        changed.manifest_sha256 = "d".repeat(64);
        assert!(old.package_matches(&changed).is_err());
    }
    #[test]
    fn source_or_code_cannot_overlap_business_data() {
        let mut value = intent();
        value.source = value.data_dir.join("payload");
        assert!(value.validate().is_err());
        value = intent();
        value.target = value.data_dir.join("payload");
        assert!(value.validate().is_err());
    }
}
