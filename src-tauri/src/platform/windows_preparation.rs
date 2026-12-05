//! Production data preparation is not development ownership or permission to
//! execute workers. A signed install still has to publish its ready binding.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepared {
    pub schema: u32,
    pub preparation_id: String,
    pub user_sid: String,
    pub data_dir: PathBuf,
    pub phase: String,
    pub database_id: Option<String>,
    pub signer_sha256: String,
}
impl Prepared {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != 1
            || uuid::Uuid::parse_str(&self.preparation_id).is_err()
            || !self.data_dir.is_absolute()
            || !self.user_sid.starts_with("S-1-")
            || self.user_sid.len() > 184
            || !self.user_sid[2..]
                .bytes()
                .all(|v| v.is_ascii_digit() || v == b'-')
            || self.signer_sha256.len() != 64
            || !self
                .signer_sha256
                .bytes()
                .all(|v| v.is_ascii_digit() || matches!(v, b'a'..=b'f'))
            || !matches!(self.phase.as_str(), "preparing" | "prepared")
            || self
                .database_id
                .as_ref()
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
            || self.phase == "prepared" && self.database_id.is_none()
        {
            return Err("Invalid offline production data preparation identity".into());
        }
        Ok(())
    }
    pub fn for_install(
        &self,
        data: &Path,
        user: &str,
        signer: &str,
        database: &str,
    ) -> Result<(), String> {
        self.validate()?;
        if self.phase != "prepared"
            || self.data_dir != data
            || self.user_sid != user
            || self.signer_sha256 != signer
            || self.database_id.as_deref() != Some(database)
        {
            return Err(
                "Prepared production data differs from selected user/signer/database".into(),
            );
        }
        Ok(())
    }
}
#[cfg(windows)]
mod native {
    use super::*;
    use crate::{
        platform::{windows_binding, windows_discovery, windows_files as files, windows_security},
        storage::{db::Database, env_file::EnvStore, private_files, recovery},
    };
    const MARKER: &str = "control/windows-preparation.json";
    pub fn read(data: &Path) -> Result<Option<Prepared>, String> {
        let Some(bytes) = files::read(&data.join(MARKER), 32768)? else {
            return Ok(None);
        };
        let value: Prepared = serde_json::from_slice(&bytes)
            .map_err(|_| "Invalid production data preparation marker")?;
        value.validate()?;
        if value.user_sid != windows_security::current_identity()?.user_sid
            || value.data_dir
                != data
                    .canonicalize()
                    .map_err(|_| "Prepared directory unavailable")?
        {
            return Err("Prepared data belongs to another user/directory".into());
        }
        Ok(Some(value))
    }
    fn store(data: &Path, value: &Prepared) -> Result<(), String> {
        value.validate()?;
        let bytes =
            serde_json::to_vec_pretty(value).map_err(|_| "Cannot encode data preparation")?;
        if bytes.len() > 32768 {
            return Err("Preparation marker exceeds its reader bound".into());
        }
        private_files::put(&data.join(MARKER), &bytes)
    }
    pub fn claim(data: &Path, signer: &str) -> Result<(), String> {
        files::owned_path(data, true)?;
        if std::fs::read_dir(data)
            .map_err(|_| "Cannot inspect preparation stage")?
            .next()
            .is_some()
        {
            return Err("Production preparation only claims a new empty stage".into());
        }
        let value = Prepared {
            schema: 1,
            preparation_id: uuid::Uuid::new_v4().to_string(),
            user_sid: windows_security::current_identity()?.user_sid,
            data_dir: data
                .canonicalize()
                .map_err(|_| "Preparation stage unavailable")?,
            phase: "preparing".into(),
            database_id: None,
            signer_sha256: signer.into(),
        };
        store(data, &value)
    }
    pub async fn prepare_retained(data: &Path, signer: &str) -> Result<(), String> {
        let _install = files::installation_lock(data)?;
        if let Some(value) = read(data)? {
            if value.signer_sha256 != signer {
                return Err("Prepared signer changed".into());
            }
            if value.phase == "prepared" {
                return Ok(());
            }
        } else {
            crate::control::lifecycle::stop(data).await?;
            let _owner =
                crate::instance::acquire_lock(data).map_err(|_| "Stop ORIS before upgrading")?;
            if !super::super::windows_runtime::owned_user_state(data)? {
                return Err("User dataset changed before upgrade".into());
            }
            files::owned_path(&data.join("oris.sqlite"), false)?;
            let value = Prepared {
                schema: 1,
                preparation_id: uuid::Uuid::new_v4().to_string(),
                user_sid: windows_security::current_identity()?.user_sid,
                data_dir: data.canonicalize().map_err(|e| e.to_string())?,
                phase: "preparing".into(),
                database_id: None,
                signer_sha256: signer.into(),
            };
            store(data, &value)?;
        }
        // This checkpoints and backs up the same database before recording its identity.
        recovery::prepare(data).await?;
        finish(data)
    }
    pub fn finish(data: &Path) -> Result<(), String> {
        let mut value = read(data)?.ok_or("Production preparation marker missing")?;
        let receipt = recovery::validate(data)?;
        value.database_id = Some(receipt.database_id);
        value.phase = "prepared".into();
        store(data, &value)
    }
    pub fn offline(data: &Path) -> Result<Option<PathBuf>, String> {
        if read(data)?.is_some() {
            files::owned_path(data, true)?;
            return Ok(Some(
                data.canonicalize()
                    .map_err(|_| "Prepared path unavailable")?,
            ));
        }
        if let Some(binding) = windows_binding::read(data)? {
            if !binding.development {
                return Ok(Some(binding.data_dir));
            }
        }
        Ok(None)
    }
    pub fn for_install(data: &Path, signer: &str) -> Result<PathBuf, String> {
        if let Some(binding) = windows_binding::read(data)? {
            if binding.development || !matches!(binding.phase.as_str(), "ready" | "uninstalled") {
                return Err("Production install requires ready/retained production ownership or explicit legacy migration".into());
            }
            if binding.signer_sha256.as_deref() != Some(signer) {
                return Err("Production signer transition requires explicit migration".into());
            }
            return Ok(binding.data_dir);
        }
        let prepared =
            read(data)?.ok_or("Production data requires explicit offline preparation/migration")?;
        let receipt = recovery::receipt(data)?.ok_or("Prepared data receipt missing")?;
        let canonical = data
            .canonicalize()
            .map_err(|_| "Prepared path unavailable")?;
        prepared.for_install(
            &canonical,
            &windows_security::current_identity()?.user_sid,
            signer,
            &receipt.database_id,
        )?;
        Ok(canonical)
    }
    pub fn destination(target: &Path) -> Result<PathBuf, String> {
        files::validate(target)?;
        let parent = target.parent().ok_or("Production data parent missing")?;
        files::owned_path(parent, true)?;
        let target = parent
            .canonicalize()
            .map_err(|_| "Production data parent unavailable")?
            .join(target.file_name().ok_or("Production data name missing")?);
        crate::platform::windows_uninstall::retained_outside(
            std::slice::from_ref(&target),
            &windows_discovery::local_data_directory()?.join("Packages"),
        )?;
        if target.exists() {
            return Err("Production data publication requires a new directory".into());
        }
        Ok(target)
    }
    pub fn publish(stage: &Path, target: &Path) -> Result<(), String> {
        let mut value = read(stage)?.ok_or("Prepared stage identity missing")?;
        if value.phase != "prepared" {
            return Err("Preparation has not closed/audited the database".into());
        }
        let target = destination(target)?;
        value.data_dir = target.clone();
        store(stage, &value)?;
        crate::platform::windows_runtime::publish_exclusive(stage, &target)
    }
    pub async fn initialize(target: &Path, signer: &str) -> Result<PathBuf, String> {
        let target = destination(target)?;
        let stage = target
            .parent()
            .ok_or("Data parent missing")?
            .join(format!(".oris-windows-new-{}", uuid::Uuid::new_v4()));
        files::directory(&stage)?;
        claim(&stage, signer)?;
        // A failed actor close/preparation is retained, not deleted under a live
        // DB worker. No Service/Core, native host, device or source is started.
        let outcome: Result<PathBuf, String> = async {
            let db = Database::open(&stage.join("oris.sqlite"))?
                .with_files(&stage, EnvStore::open(&stage, Default::default())?)
                .await?;
            db.close().await?;
            recovery::prepare(&stage).await?;
            finish(&stage)?;
            publish(&stage, &target)?;
            Ok(target)
        }
        .await;
        outcome.map_err(|error| {
            format!(
                "Offline initialization failed; inspect retained private stage {}: {error}",
                stage.display()
            )
        })
    }
    #[cfg(test)]
    mod tests {
        #[tokio::test]
        #[ignore = "requires actual Windows DPAPI/SQLite/filesystem linkage; uses only a retained private fixture and a non-trust fixture signer"]
        async fn private_prepared_data_cannot_start_until_installed_binding_exists() {
            let parent = tempfile::tempdir().unwrap().keep();
            let data = super::initialize(&parent.join("data"), &"a".repeat(64))
                .await
                .unwrap_or_else(|_| {
                    panic!(
                        "Native preparation failed; retained private fixture: {}",
                        parent.display()
                    )
                });
            let marker = super::read(&data).unwrap().unwrap();
            let receipt = crate::storage::recovery::validate(&data).unwrap();
            assert_eq!(
                marker.database_id.as_deref(),
                Some(receipt.database_id.as_str())
            );
            assert!(crate::platform::windows_runtime::preflight(&data).is_err());
            super::for_install(&data, &"a".repeat(64)).unwrap();
            assert!(super::for_install(&data, &"b".repeat(64)).is_err());
            assert!(!data.join("control/windows-development.json").exists());
            // Successful initialization confirmed both database workers closed.
            std::fs::remove_dir_all(parent).unwrap();
        }
    }
}
#[cfg(windows)]
pub use native::{
    claim, destination, finish, for_install, initialize, offline, prepare_retained, publish, read,
};
#[cfg(test)]
mod tests {
    use super::*;
    fn prepared() -> Prepared {
        Prepared {
            schema: 1,
            preparation_id: uuid::Uuid::new_v4().to_string(),
            user_sid: "S-1-5-21-123".into(),
            data_dir: PathBuf::from(if cfg!(windows) {
                r"C:\fixture\data"
            } else {
                "/fixture/data"
            }),
            phase: "prepared".into(),
            database_id: Some(uuid::Uuid::new_v4().to_string()),
            signer_sha256: "a".repeat(64),
        }
    }
    #[test]
    fn offline_preparation_is_scoped_to_its_user_signer_path_and_database() {
        let value = prepared();
        let id = value.database_id.as_deref().unwrap();
        value
            .for_install(&value.data_dir, &value.user_sid, &value.signer_sha256, id)
            .unwrap();
        assert!(value
            .for_install(&value.data_dir, "S-1-5-21-999", &value.signer_sha256, id)
            .is_err());
        assert!(value
            .for_install(&value.data_dir, &value.user_sid, &"b".repeat(64), id)
            .is_err());
        assert!(value
            .for_install(
                &value.data_dir.join("other"),
                &value.user_sid,
                &value.signer_sha256,
                id
            )
            .is_err());
        assert!(value
            .for_install(
                &value.data_dir,
                &value.user_sid,
                &value.signer_sha256,
                &uuid::Uuid::new_v4().to_string()
            )
            .is_err());
    }
    #[test]
    fn preparing_marker_never_authorizes_installed_execution() {
        let mut value = prepared();
        value.phase = "preparing".into();
        value.database_id = None;
        value.validate().unwrap();
        assert!(value
            .for_install(
                &value.data_dir,
                &value.user_sid,
                &value.signer_sha256,
                "unknown"
            )
            .is_err());
        value.phase = "prepared".into();
        assert!(value.validate().is_err());
    }
}
