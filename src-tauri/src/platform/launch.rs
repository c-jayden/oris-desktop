//! Explicit installation/launch configuration shared by the session host and CLI.
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchSpec {
    pub data_dir: PathBuf,
    pub resources: PathBuf,
    pub service_binary: PathBuf,
    pub gui_app: Option<PathBuf>,
    pub installed: bool,
}
impl LaunchSpec {
    pub fn validate(&self) -> Result<(), String> {
        for path in [&self.data_dir, &self.resources, &self.service_binary] {
            if !path.is_absolute() {
                return Err("Launch paths must be absolute".into());
            }
        }
        #[cfg(windows)]
        {
            for path in [&self.data_dir, &self.resources, &self.service_binary] {
                super::windows_files::validate(path)?;
            }
            if let Some(path) = &self.gui_app {
                super::windows_files::validate(path)?;
            }
        }
        let extension = if cfg!(windows) { "exe" } else { "app" };
        if self.gui_app.as_ref().is_some_and(|path| {
            !path.is_absolute() || path.extension().and_then(|s| s.to_str()) != Some(extension)
        }) {
            return Err("GUI must be an explicitly configured platform client".into());
        }
        Ok(())
    }
    pub fn arguments(&self) -> Vec<std::ffi::OsString> {
        let mut args = vec![
            "--data-dir".into(),
            self.data_dir.as_os_str().into(),
            "--resources".into(),
            self.resources.as_os_str().into(),
            "--background".into(),
        ];
        if let Some(path) = &self.gui_app {
            args.extend(["--gui-app".into(), path.as_os_str().into()]);
        }
        args
    }
    pub fn command(&self) -> Result<Command, String> {
        self.validate()?;
        #[cfg(all(windows, feature = "isolated-release"))]
        super::windows_runtime::verify_role(&self.service_binary, "service")?;
        let mut command = Command::new(&self.service_binary);
        command.args(self.arguments());
        clean_environment(&mut command);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command
                .creation_flags(0x00000200 | 0x01000000 | 0x08000000)
                .current_dir(
                    self.service_binary
                        .parent()
                        .ok_or("Executable directory unavailable")?,
                );
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        Ok(command)
    }
    #[cfg(target_os = "macos")]
    pub fn open_gui(&self) -> Result<(), String> {
        if crate::platform::native::session_blocked() {
            return Err("The user session is locked or inactive".into());
        }
        let app = self
            .gui_app
            .as_ref()
            .ok_or("GUI app path is not configured")?;
        let info = plist::Value::from_file(app.join("Contents/Info.plist"))
            .map_err(|_| "GUI bundle metadata unavailable")?;
        let identifier = info
            .as_dictionary()
            .and_then(|value| value.get("CFBundleIdentifier"))
            .and_then(plist::Value::as_string)
            .ok_or("GUI bundle identifier unavailable")?;
        if identifier == crate::instance::IDENTIFIER {
            return Err("Refusing to open the legacy executor as a GUI client".into());
        }
        let mut command = Command::new("/usr/bin/open");
        clean_environment(&mut command);
        command
            .arg("-a")
            .arg(app)
            .arg("--env")
            .arg(format!("ORIS_SERVICE_DATA_DIR={}", self.data_dir.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if !command
            .status()
            .map_err(|_| "Cannot open GUI client")?
            .success()
        {
            return Err("GUI client could not be opened".into());
        }
        Ok(())
    }
    #[cfg(all(windows, feature = "isolated-release"))]
    pub fn open_gui(&self) -> Result<(), String> {
        if super::native::session_blocked() {
            return Err("User session is locked or inactive".into());
        }
        let binary = self
            .gui_app
            .as_ref()
            .ok_or("GUI client path is not configured")?;
        super::windows_runtime::verify_role(binary, "client")?;
        let mut command = Command::new(binary);
        clean_environment(&mut command);
        command
            .env("ORIS_SERVICE_DATA_DIR", &self.data_dir)
            .current_dir(binary.parent().ok_or("Client directory unavailable")?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x00000200 | 0x01000000 | 0x08000000);
        command.spawn().map_err(|_| {
            "Cannot launch independent client; inspect the native runtime/container"
        })?;
        Ok(())
    }
    #[cfg(all(windows, not(feature = "isolated-release")))]
    pub fn open_gui(&self) -> Result<(), String> {
        Err("Independent Windows clients require the standalone build".into())
    }
}

pub fn clean_environment(command: &mut Command) {
    const OS_ENV: &[&str] = &[
        "HOME",
        "USER",
        "LOGNAME",
        "PATH",
        "SHELL",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "LC_MESSAGES",
        "LC_TIME",
        "LC_NUMERIC",
        "__CF_USER_TEXT_ENCODING",
        "SystemRoot",
        "WINDIR",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "COMSPEC",
        "TEMP",
        "TMP",
    ];
    command.env_clear();
    for key in OS_ENV {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
}

/// Forward strictly allowlisted temporary process overrides (`EnvStore::filter_process_overrides`)
/// onto a service command after `clean_environment`. Only invoked for explicit CLI `service start`
/// / `restart` so GUI, installer, and supervisor launches remain isolated from ambient env vars.
pub fn forward_process_overrides<I, K, V>(command: &mut Command, vars: I)
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    for (key, value) in crate::storage::env_file::EnvStore::filter_process_overrides(vars) {
        command.env(key, value);
    }
}

#[allow(dead_code)]
pub fn forward_supported_process_overrides(command: &mut Command) {
    forward_process_overrides(command, std::env::vars());
}
pub fn sibling_service() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|_| "Executable location unavailable")?;
    Ok(executable
        .parent()
        .ok_or("Executable directory unavailable")?
        .join(if cfg!(windows) {
            "oris-service.exe"
        } else {
            "oris-service"
        }))
}

/// Only connection/launch metadata is read here; business storage remains closed.
pub fn read_spec(directory: &Path) -> Result<LaunchSpec, String> {
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    {
        let bytes =
            crate::storage::private_files::read(&directory.join("control/launch.json"), 64 * 1024)?
                .ok_or("No explicit launch configuration; supply --resources")?;
        let spec: LaunchSpec =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid launch metadata")?;
        spec.validate()?;
        if spec.data_dir
            != directory
                .canonicalize()
                .map_err(|_| "Cannot resolve data directory")?
        {
            return Err("Launch metadata does not match this data directory".into());
        }
        if spec.installed && super::deployment::load(directory)?.spec() != spec {
            return Err("Installed launch metadata changed; reconcile before starting".into());
        }
        Ok(spec)
    }
    #[cfg(all(windows, feature = "isolated-release"))]
    {
        let directory = super::windows_runtime::preflight(directory)?;
        let bytes =
            crate::storage::private_files::read(&directory.join("control/launch.json"), 65536)?
                .ok_or("No explicit launch configuration; supply --resources")?;
        let spec: LaunchSpec =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid launch metadata")?;
        spec.validate()?;
        if spec.data_dir != directory {
            return Err("Windows launch metadata differs from its dataset".into());
        }
        if spec.installed && super::windows_binding::load(&directory)?.spec() != spec {
            return Err("Windows installed launch metadata changed".into());
        }
        Ok(spec)
    }
    #[cfg(not(all(any(target_os = "macos", windows), feature = "isolated-release")))]
    {
        let _ = directory;
        Err("Launch metadata reader is unavailable for this build".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arguments_do_not_depend_on_cwd_or_provider_environment() {
        let root = PathBuf::from(if cfg!(windows) {
            r"C:\fixture"
        } else {
            "/fixture"
        });
        let spec = LaunchSpec {
            data_dir: root.join("data with spaces"),
            resources: root.join("resources"),
            service_binary: root.join(if cfg!(windows) {
                "oris-service.exe"
            } else {
                "ORIS.app/Contents/MacOS/oris-service"
            }),
            gui_app: Some(root.join(if cfg!(windows) {
                "ORISClient.exe"
            } else {
                "ORIS.app/Contents/Helpers/ORISClient.app"
            })),
            installed: false,
        };
        spec.validate().unwrap();
        let args = spec.arguments();
        assert_eq!(args[1], spec.data_dir.as_os_str());
        assert!(args.iter().any(|value| value == "--background"));
        #[cfg(not(windows))]
        let command = spec.command().unwrap();
        #[cfg(windows)]
        let command = {
            assert!(spec.command().is_err());
            let mut command = Command::new(&spec.service_binary);
            clean_environment(&mut command);
            command
        };
        assert!(command
            .get_envs()
            .all(|(key, _)| !key.to_string_lossy().starts_with("ORIS_")));
        let mut invalid = spec;
        invalid.resources = "relative".into();
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn forward_process_overrides_forwards_only_allowlisted_vars_leaving_spec_command_clean() {
        let mut command = Command::new("oris-service");
        clean_environment(&mut command);
        forward_process_overrides(
            &mut command,
            [
                (
                    "ORIS_CALENDAR_ICS_URL",
                    "https://temp-b.example.com/private/token/basic.ics",
                ),
                ("ORIS_SUMMARY_API_KEY", "sk-temp-override"),
                ("ORIS_UNKNOWN_FLAG", "must-drop"),
                ("UNRELATED_SECRET", "must-drop"),
                ("ORIS_MINIMAX_API_KEY", "bad\nnewline"),
                ("ORIS_OPENAI_TTS_API_KEY", "   "),
            ],
        );
        let envs: std::collections::BTreeMap<String, String> = command
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert_eq!(
            envs.get("ORIS_CALENDAR_ICS_URL").map(String::as_str),
            Some("https://temp-b.example.com/private/token/basic.ics")
        );
        assert_eq!(
            envs.get("ORIS_SUMMARY_API_KEY").map(String::as_str),
            Some("sk-temp-override")
        );
        assert!(!envs.contains_key("ORIS_UNKNOWN_FLAG"));
        assert!(!envs.contains_key("UNRELATED_SECRET"));
        assert!(!envs.contains_key("ORIS_MINIMAX_API_KEY"));
        assert!(!envs.contains_key("ORIS_OPENAI_TTS_API_KEY"));
    }
}
