//! Private installation metadata. Clients read launch metadata only; the host
//! validates the actual database under its executor locks before opening Core.
use super::{launch::LaunchSpec, package};
use crate::storage::{private_files, recovery};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub schema: u32,
    pub installation_id: String,
    pub phase: String,
    pub data_dir: PathBuf,
    pub app: PathBuf,
    pub login_home: PathBuf,
    pub database_id: String,
    pub build_id: String,
    pub version: String,
    pub team_id: Option<String>,
    pub code_hash: String,
    pub development: bool,
    pub supervised: bool,
    pub workers: bool,
}
impl Binding {
    pub fn label(&self) -> String {
        format!("{}.service.{}", package::HOST_ID, self.installation_id)
    }
    pub fn spec(&self) -> LaunchSpec {
        LaunchSpec {
            data_dir: self.data_dir.clone(),
            resources: self.app.join("Contents/Resources"),
            service_binary: self.app.join("Contents/MacOS/oris-service"),
            gui_app: Some(self.app.join("Contents/Helpers/ORISClient.app")),
            installed: true,
        }
    }
    pub fn imports_legacy_credentials(&self) -> bool {
        self.phase == "ready" && !self.development && self.supervised && self.workers
    }
    pub(crate) fn metadata(&self, directory: &Path) -> Result<(), String> {
        if self.schema != 1
            || !matches!(self.phase.as_str(), "ready" | "changing")
            || uuid::Uuid::parse_str(&self.installation_id).is_err()
            || uuid::Uuid::parse_str(&self.database_id).is_err()
            || self.data_dir != directory
            || !self.app.is_absolute()
            || !self.login_home.is_absolute()
        {
            return Err("Invalid installed Service binding".into());
        }
        if !self.development
            && (!self.supervised
                || !self.workers
                || self.team_id.as_ref().is_none_or(|team| {
                    team.len() != 10
                        || !team
                            .bytes()
                            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
                }))
        {
            return Err(
                "Production installation requires supervised workers and a verified signing team"
                    .into(),
            );
        }
        if !(40..=64).contains(&self.code_hash.len())
            || !self.code_hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("Invalid installed code identity".into());
        }
        let home = crate::storage::paths::account_home()?;
        recovery::path(&self.login_home, false)?;
        if self
            .login_home
            .canonicalize()
            .map_err(|_| "Cannot resolve installed login home")?
            != self.login_home
        {
            return Err("Installed login home must be canonical".into());
        }
        if self.development && (production_data(directory)? || self.login_home == home) {
            return Err(
                "Development installation requires private fixture data and login-home paths"
                    .into(),
            );
        }
        if !self.development && (self.login_home != home || directory != home.join(".oris")) {
            return Err(
                "Production installation must own the account's canonical ORIS paths".into(),
            );
        }
        Ok(())
    }
}
pub fn production_data(directory: &Path) -> Result<bool, String> {
    let home = crate::storage::paths::account_home()?;
    Ok(directory == home.join(".oris")
        || directory
            == home
                .join("Library/Application Support")
                .join(package::HOST_ID))
}
pub fn read(directory: &Path) -> Result<Option<Binding>, String> {
    let path = directory.join("control/deployment.json");
    let Some(bytes) = private_files::read(&path, 16384)? else {
        return Ok(None);
    };
    let metadata =
        fs::symlink_metadata(&path).map_err(|_| "Cannot inspect installation binding")?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
        || metadata.nlink() != 1
    {
        return Err("Unsafe installation binding".into());
    }
    let binding: Binding =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid installation binding")?;
    binding.metadata(directory)?;
    Ok(Some(binding))
}
pub fn load(directory: &Path) -> Result<Binding, String> {
    recovery::path(directory, false)?;
    let binding = read(directory)?.ok_or("Service installation is not bound to this dataset")?;
    if binding.phase != "ready" {
        return Err("Installation recovery required; Service execution remains stopped".into());
    }
    let receipt =
        recovery::receipt(directory)?.ok_or("Installed data preparation receipt is missing")?;
    if receipt.schema != 1
        || receipt.contract != 1
        || receipt.phase != "ready"
        || receipt.database_id != binding.database_id
    {
        return Err("Installed data identity or preparation is invalid".into());
    }
    let manifest = package::inspect(&binding.app, binding.development)?;
    let identity = package::identity(&binding.app)?;
    if manifest.build_id != binding.build_id
        || manifest.version != binding.version
        || identity.team_id != binding.team_id
        || identity.code_hash != binding.code_hash
    {
        return Err("Installed package build or signer changed; reconcile before starting".into());
    }
    binding.spec().validate()?;
    Ok(binding)
}
pub fn store(directory: &Path, binding: &Binding) -> Result<(), String> {
    binding.metadata(directory)?;
    private_files::put(
        &directory.join("control/deployment.json"),
        &serde_json::to_vec_pretty(binding).map_err(|_| "Cannot encode installation binding")?,
    )
}
pub fn package_for_executable(executable: &Path) -> Result<PathBuf, String> {
    let app = executable
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or("Executable is not in a Service package")?;
    if app.extension().and_then(|part| part.to_str()) != Some("app")
        || !matches!(
            executable.file_name().and_then(|part| part.to_str()),
            Some("oris" | "oris-service")
        )
        || executable.parent() != Some(app.join("Contents/MacOS").as_path())
    {
        return Err("Executable is not in a Service package".into());
    }
    Ok(app.to_owned())
}
pub fn default_directory() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|_| "Executable location unavailable")?;
    let package = package_for_executable(&executable)?;
    let directory = crate::storage::paths::home()?.join(".oris");
    let binding = load(&directory)?;
    if binding.app != package {
        return Err(
            "This package is not the installed owner; use an explicit fixture data directory"
                .into(),
        );
    }
    Ok(directory)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_identity_is_durable_and_does_not_target_other_oris_jobs() {
        let root = tempfile::tempdir().unwrap();
        let root_path = root.path().canonicalize().unwrap();
        let binding = Binding {
            schema: 1,
            installation_id: uuid::Uuid::new_v4().to_string(),
            phase: "ready".into(),
            data_dir: root_path.join("data"),
            app: root_path.join("ORIS.app"),
            login_home: root_path.clone(),
            database_id: uuid::Uuid::new_v4().to_string(),
            build_id: "fixture".into(),
            version: "0.1.0".into(),
            team_id: None,
            code_hash: "a".repeat(40),
            development: true,
            supervised: false,
            workers: false,
        };
        binding.metadata(&binding.data_dir).unwrap();
        assert!(binding
            .label()
            .starts_with("com.jaydenh.oris.release.service."));
        assert!(!binding.label().ends_with(".service"));
        let restored: Binding =
            serde_json::from_value(serde_json::to_value(&binding).unwrap()).unwrap();
        assert_eq!(binding.label(), restored.label());
        let mut other = restored;
        other.installation_id = uuid::Uuid::new_v4().to_string();
        assert_ne!(binding.label(), other.label());
        assert!(package_for_executable(Path::new("/fixture/oris-service")).is_err());
        assert!(package_for_executable(Path::new("/fixture/ORIS.app/Contents/MacOS/oris")).is_ok());
    }
    #[test]
    fn login_home_aliases_and_fixture_legacy_reads_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let root_path = root.path().canonicalize().unwrap();
        let home = root_path.join("home");
        fs::create_dir(&home).unwrap();
        let alias = root_path.join("alias");
        std::os::unix::fs::symlink(&home, &alias).unwrap();
        let mut binding = Binding {
            schema: 1,
            installation_id: uuid::Uuid::new_v4().to_string(),
            phase: "ready".into(),
            data_dir: root_path.join("data"),
            app: root_path.join("ORIS.app"),
            login_home: alias,
            database_id: uuid::Uuid::new_v4().to_string(),
            build_id: "fixture".into(),
            version: "0.1.0".into(),
            team_id: None,
            code_hash: "a".repeat(40),
            development: true,
            supervised: true,
            workers: true,
        };
        assert!(binding.metadata(&binding.data_dir).is_err());
        assert!(!binding.imports_legacy_credentials());
        binding.login_home = home;
        binding.metadata(&binding.data_dir).unwrap();
        binding.development = false;
        assert!(binding.imports_legacy_credentials());
        binding.workers = false;
        assert!(!binding.imports_legacy_credentials());
        binding.workers = true;
        binding.phase = "changing".into();
        assert!(!binding.imports_legacy_credentials());
    }
}
