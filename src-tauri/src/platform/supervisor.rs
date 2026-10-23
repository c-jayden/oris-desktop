//! Per-user login registration. This never edits unrelated agents or stops the
//! currently running executor merely because login startup was disabled.
#[cfg(target_os = "macos")]
pub(super) mod mac {
    use super::super::launch::LaunchSpec;
    use std::{
        collections::BTreeMap,
        fs,
        io::{Read, Write},
        os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        path::{Path, PathBuf},
    };
    pub fn label() -> String {
        format!("{}.service", crate::instance::IDENTIFIER)
    }
    pub fn definition(spec: &LaunchSpec) -> Result<Vec<u8>, String> {
        definition_named(spec, &label(), true)
    }
    pub(crate) fn definition_named(
        spec: &LaunchSpec,
        job: &str,
        workers: bool,
    ) -> Result<Vec<u8>, String> {
        spec.validate()?;
        let mut value = BTreeMap::new();
        value.insert("Label", plist::Value::String(job.into()));
        let mut service_arguments = spec.arguments();
        if !workers {
            service_arguments.push("--no-workers".into());
        }
        let arguments = std::iter::once(spec.service_binary.as_os_str())
            .chain(service_arguments.iter().map(|s| s.as_os_str()))
            .map(|value| plist::Value::String(value.to_string_lossy().into_owned()))
            .collect();
        value.insert("ProgramArguments", plist::Value::Array(arguments));
        value.insert("RunAtLoad", plist::Value::Boolean(true));
        value.insert(
            "KeepAlive",
            plist::Value::Dictionary(
                [(String::from("SuccessfulExit"), plist::Value::Boolean(false))]
                    .into_iter()
                    .collect(),
            ),
        );
        value.insert("ThrottleInterval", plist::Value::Integer(10.into()));
        value.insert("ProcessType", plist::Value::String("Interactive".into()));
        value.insert("ExitTimeOut", plist::Value::Integer(20.into()));
        value.insert(
            "LimitLoadToSessionType",
            plist::Value::String("Aqua".into()),
        );
        value.insert(
            "StandardOutPath",
            plist::Value::String(
                spec.data_dir
                    .join("logs/service-stdout.log")
                    .to_string_lossy()
                    .into_owned(),
            ),
        );
        value.insert(
            "StandardErrorPath",
            plist::Value::String(
                spec.data_dir
                    .join("logs/service-stderr.log")
                    .to_string_lossy()
                    .into_owned(),
            ),
        );
        let mut bytes = Vec::new();
        plist::Value::Dictionary(value.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
            .to_writer_xml(&mut bytes)
            .map_err(|_| "Cannot encode LaunchAgent")?;
        Ok(bytes)
    }
    fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
        let mut file = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("Cannot read managed login item".into()),
        };
        let metadata = file
            .metadata()
            .map_err(|_| "Cannot inspect managed login item")?;
        if !metadata.is_file()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.len() > 64 * 1024
        {
            return Err("Unsafe managed login item".into());
        }
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take(64 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Cannot read managed login item")?;
        if bytes.len() > 64 * 1024 {
            return Err("Login item exceeds limit".into());
        }
        Ok(Some(bytes))
    }
    pub fn set_at(spec: &LaunchSpec, home: &Path, enabled: bool) -> Result<(), String> {
        set_named(spec, home, enabled, &label(), &definition(spec)?)
    }
    pub(crate) fn set_named(
        _spec: &LaunchSpec,
        home: &Path,
        enabled: bool,
        job: &str,
        definition: &[u8],
    ) -> Result<(), String> {
        let home_metadata =
            fs::symlink_metadata(home).map_err(|_| "Login home directory is unavailable")?;
        if !home.is_absolute()
            || !home_metadata.is_dir()
            || home_metadata.file_type().is_symlink()
            || home_metadata.uid() != unsafe { libc::geteuid() }
        {
            return Err("Unsafe login home directory".into());
        }
        if let Ok(metadata) = fs::symlink_metadata(home.join("Library")) {
            if !metadata.is_dir()
                || metadata.file_type().is_symlink()
                || metadata.uid() != unsafe { libc::geteuid() }
            {
                return Err("Unsafe login Library directory".into());
            }
        }
        let directory = home.join("Library/LaunchAgents");
        if !enabled && !directory.exists() {
            return Ok(());
        }
        if !directory.exists() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&directory)
                .map_err(|_| "Cannot create login-item directory")?;
        }
        let metadata =
            fs::symlink_metadata(&directory).map_err(|_| "Cannot inspect login-item directory")?;
        if !metadata.is_dir()
            || metadata.file_type().is_symlink()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o022 != 0
        {
            return Err("Unsafe login-item directory".into());
        }
        let path = directory.join(format!("{}.plist", label()));
        let previous = read(&path)?;
        if let Some(bytes) = &previous {
            let existing = plist::Value::from_reader_xml(bytes.as_slice())
                .map_err(|_| "Existing login item is not a managed ORIS definition")?;
            let expected = plist::Value::from_reader_xml(definition)
                .map_err(|_| "Invalid managed login definition")?;
            let owned = existing == expected
                && existing.as_dictionary().is_some_and(|dict| {
                    dict.get("Label").and_then(plist::Value::as_string) == Some(job)
                });
            if !owned {
                return Err("Existing login item differs; use the installer migration plan".into());
            }
        }
        if !enabled {
            if let Some(previous) = previous {
                if read(&path)?.as_ref() != Some(&previous) {
                    return Err("Login item changed; not removed".into());
                }
                fs::remove_file(path).map_err(|_| "Cannot remove ORIS login item")?;
            }
            return Ok(());
        }
        let temporary = directory.join(format!(".oris-agent-{}", uuid::Uuid::new_v4()));
        let bytes = definition;
        let result: Result<(), String> = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&temporary)
                .map_err(|_| "Cannot create login item")?;
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| "Cannot persist login item")?;
            if read(&path)? != previous {
                return Err("Login item changed; not overwritten".into());
            }
            fs::rename(&temporary, &path).map_err(|_| "Cannot publish login item")?;
            fs::File::open(&directory)
                .and_then(|file| file.sync_all())
                .map_err(|_| "Cannot sync login-item directory".to_owned())
        })(); // no process termination or bootstrap here
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
    pub fn set(spec: &LaunchSpec, enabled: bool) -> Result<(), String> {
        if !spec.installed {
            return Err("Login startup requires the installed Service package".into());
        }
        #[cfg(feature = "isolated-release")]
        {
            let binding = super::super::deployment::load(&spec.data_dir)?;
            if binding.spec() != *spec || !binding.supervised {
                return Err("Login startup requires the bound supervisor".into());
            }
            let bytes = definition_named(spec, &binding.label(), binding.workers)?;
            set_named(spec, &binding.login_home, enabled, &binding.label(), &bytes)
        }
        #[cfg(not(feature = "isolated-release"))]
        {
            let _ = enabled;
            Err("Installed Service supervision is unavailable in this build".into())
        }
    }
    pub fn target() -> String {
        format!("gui/{}/{}", unsafe { libc::geteuid() }, label())
    }
    pub fn agent_path(home: &Path) -> PathBuf {
        home.join("Library/LaunchAgents")
            .join(format!("{}.plist", label()))
    }
}
#[cfg(target_os = "macos")]
pub use mac::*;

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::platform::launch::LaunchSpec;
    #[test]
    fn agent_targets_only_service_and_explicit_successful_stop_is_not_restarted() {
        let root = tempfile::tempdir().unwrap();
        let spec = LaunchSpec {
            data_dir: root.path().join("data"),
            resources: root.path().join("resources"),
            service_binary: root.path().join("oris-service"),
            gui_app: None,
            installed: false,
        };
        let value = plist::Value::from_reader_xml(definition(&spec).unwrap().as_slice()).unwrap();
        let dict = value.as_dictionary().unwrap();
        assert_eq!(
            dict["KeepAlive"].as_dictionary().unwrap()["SuccessfulExit"].as_boolean(),
            Some(false)
        );
        assert!(dict["ProgramArguments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value.as_string() == Some("--background")));
        set_at(&spec, root.path(), true).unwrap();
        assert!(agent_path(root.path()).exists());
        set_at(&spec, root.path(), false).unwrap();
        assert!(!agent_path(root.path()).exists());
        assert!(set(&spec, true).is_err());
    }
}

#[cfg(all(windows, feature = "isolated-release"))]
pub fn set(spec: &super::launch::LaunchSpec, enabled: bool) -> Result<(), String> {
    let binding = super::windows_binding::load(&spec.data_dir)?;
    if binding.spec() != *spec || !binding.supervised {
        return Err("Windows login startup requires the bound supervised owner".into());
    }
    super::windows_scheduler::set_login(
        &super::windows_task::Definition::for_binding(&binding)?,
        enabled,
    )
}
#[cfg(all(windows, not(feature = "isolated-release")))]
pub fn set(_spec: &super::launch::LaunchSpec, _enabled: bool) -> Result<(), String> {
    Err("Standalone Windows supervision required".into())
}
