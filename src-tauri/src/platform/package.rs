//! A signed package is inspected before installation or launch. This module
//! never executes its programs, opens business storage, or changes the machine.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const HOST_ID: &str = "com.jaydenh.oris.release";
pub const CLIENT_ID: &str = "com.jaydenh.oris.release.client";
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub layout: String,
    pub contract: u32,
    #[serde(default)]
    pub installation_contract: u32,
    pub identifier: String,
    pub client_identifier: String,
    pub build_id: String,
    pub version: String,
    pub development: bool,
    pub service: String,
    pub cli: String,
    pub client: String,
    pub resources: String,
    pub supported_database_schemas: Vec<u32>,
}
impl Manifest {
    fn validate(&self, development: bool) -> Result<(), String> {
        if self.schema != 1
            || self.contract != 1
            || self.installation_contract != 1
            || self.layout != "user-session-service"
            || self.identifier != HOST_ID
            || self.client_identifier != CLIENT_ID
            || self.service != "Contents/MacOS/oris-service"
            || self.cli != "Contents/MacOS/oris"
            || self.client != "Contents/Helpers/ORISClient.app"
            || self.resources != "Contents/Resources"
        {
            return Err("Unsupported Service package identity, layout or contract".into());
        }
        if self.build_id.is_empty()
            || self.version.is_empty()
            || self.build_id.len() > 128
            || self.version.len() > 128
            || self.build_id.chars().any(char::is_control)
            || self.version.chars().any(char::is_control)
        {
            return Err("Invalid package build identity".into());
        }
        if !development && (self.development || self.build_id == "development") {
            return Err("Development packages cannot be installed as a production release".into());
        }
        if self.supported_database_schemas.is_empty()
            || self
                .supported_database_schemas
                .iter()
                .any(|version| !(1..=6).contains(version))
        {
            return Err("Unsupported package database contract".into());
        }
        Ok(())
    }
}

pub(crate) fn checked_path(path: &Path, directory: bool) -> Result<(), String> {
    if !path.is_absolute() || path.canonicalize().map_err(|_| "Package path is missing")? != path {
        return Err("Package paths must be canonical absolute paths".into());
    }
    let mut ancestor = Some(path);
    while let Some(part) = ancestor {
        if fs::symlink_metadata(part)
            .map_err(|_| "Cannot inspect package path")?
            .file_type()
            .is_symlink()
        {
            return Err("Package paths cannot follow symbolic links".into());
        }
        ancestor = part.parent();
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| "Cannot inspect package path")?;
    if directory && !metadata.is_dir() || !directory && !metadata.is_file() {
        return Err("Package file type is invalid".into());
    }
    Ok(())
}
fn bundle(path: &Path, identifier: &str, executable: Option<&str>) -> Result<PathBuf, String> {
    checked_path(path, true)?;
    let info = path.join("Contents/Info.plist");
    checked_path(&info, false)?;
    if fs::metadata(&info)
        .map_err(|_| "Cannot inspect package metadata")?
        .len()
        > 256 * 1024
    {
        return Err("Package metadata exceeds its limit".into());
    }
    let value = plist::Value::from_file(&info).map_err(|_| "Cannot decode package metadata")?;
    let dictionary = value.as_dictionary().ok_or("Invalid package metadata")?;
    if dictionary
        .get("CFBundleIdentifier")
        .and_then(plist::Value::as_string)
        != Some(identifier)
    {
        return Err("Package bundle identifier does not match its contract".into());
    }
    let binary = dictionary
        .get("CFBundleExecutable")
        .and_then(plist::Value::as_string)
        .ok_or("Package executable is missing")?;
    if Path::new(binary).components().count() != 1
        || Path::new(binary)
            .file_name()
            .and_then(|value| value.to_str())
            != Some(binary)
        || executable.is_some_and(|expected| expected != binary)
    {
        return Err("Invalid package executable name".into());
    }
    let binary = path.join("Contents/MacOS").join(binary);
    checked_path(&binary, false)?;
    Ok(binary)
}
fn signature(path: &Path, identifier: &str, development: bool) -> Result<(), String> {
    let mut command = Command::new("/usr/bin/codesign");
    super::launch::clean_environment(&mut command);
    let requirement = format!(
        "=identifier \"{identifier}\"{}",
        if development {
            ""
        } else {
            " and anchor apple generic"
        }
    );
    let mut child = command
        .args(["--verify", "--strict", "--deep", "--test-requirement"])
        .arg(requirement)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cannot verify package signature")?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err("Package signature or sealed resources are invalid".into())
                }
            }
            Ok(None) => {}
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Cannot inspect package signature verifier".into());
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Package signature verification timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn inspect(path: &Path, development: bool) -> Result<Manifest, String> {
    checked_path(path, true)?;
    if path.extension().and_then(|value| value.to_str()) != Some("app") {
        return Err("Expected a Service app bundle".into());
    }
    bundle(path, HOST_ID, Some("oris-service"))?;
    let manifest = path.join("Contents/Resources/service-package.json");
    checked_path(&manifest, false)?;
    if fs::metadata(&manifest)
        .map_err(|_| "Cannot inspect package manifest")?
        .len()
        > 16384
    {
        return Err("Package manifest exceeds its limit".into());
    }
    let value: Manifest =
        serde_json::from_slice(&fs::read(manifest).map_err(|_| "Cannot read package manifest")?)
            .map_err(|_| "Cannot decode package manifest")?;
    value.validate(development)?;
    bundle(&path.join(&value.client), CLIENT_ID, None)?;
    checked_path(&path.join(&value.cli), false)?;
    for resource in ["models", "native"] {
        checked_path(&path.join(&value.resources).join(resource), true)?;
    }
    signature(path, HOST_ID, development)?;
    signature(&path.join(&value.client), CLIENT_ID, development)?;
    Ok(value)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SigningIdentity {
    pub team_id: Option<String>,
    pub code_hash: String,
}
pub fn identity(path: &Path) -> Result<SigningIdentity, String> {
    use std::os::unix::ffi::OsStrExt;
    let path =
        std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| "Invalid signing path")?;
    let value = unsafe {
        super::native::ffi::take_json(super::native::ffi::oris_package_signer(path.as_ptr()))
    }
    .map_err(|_| "Signing metadata unavailable")?;
    if value.get("error").is_some() {
        return Err("Signing metadata unavailable".into());
    }
    let team = if value["team_id"].is_null() {
        None
    } else {
        let team = value["team_id"].as_str().ok_or("Invalid signing team")?;
        if team.len() != 10
            || !team
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        {
            return Err("Invalid signing team".into());
        }
        Some(team.to_owned())
    };
    let hash = value["code_hash"]
        .as_str()
        .ok_or("Signing code hash unavailable")?;
    if !(40..=64).contains(&hash.len()) || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid signing code hash".into());
    }
    Ok(SigningIdentity {
        team_id: team,
        code_hash: hash.into(),
    })
}
pub fn signer(path: &Path) -> Result<Option<String>, String> {
    identity(path).map(|identity| identity.team_id)
}

pub fn predecessor(path: &Path, development: bool) -> Result<Option<String>, String> {
    if path
        .join("Contents/Resources/service-package.json")
        .exists()
    {
        inspect(path, development)?;
    } else {
        bundle(path, HOST_ID, Some("oris-desktop"))?;
        signature(path, HOST_ID, development)?;
    }
    signer(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest() -> Manifest {
        serde_json::from_value(serde_json::json!({"schema":1,"layout":"user-session-service","contract":1,"installation_contract":1,"identifier":HOST_ID,"client_identifier":CLIENT_ID,"build_id":"fixture","version":"0.1.0","development":false,"service":"Contents/MacOS/oris-service","cli":"Contents/MacOS/oris","client":"Contents/Helpers/ORISClient.app","resources":"Contents/Resources","supported_database_schemas":[6]})).unwrap()
    }
    #[test]
    fn incompatible_or_development_predecessors_cannot_claim_the_current_contract() {
        let mut value = manifest();
        assert!(value.validate(false).is_ok());
        value.contract = 0;
        assert!(value.validate(true).is_err());
        value.contract = 1;
        value.service = "Contents/MacOS/oris-desktop".into();
        assert!(value.validate(true).is_err());
        let mut value = manifest();
        value.development = true;
        assert!(value.validate(false).is_err());
        assert!(value.validate(true).is_ok());
        value.supported_database_schemas = vec![7];
        assert!(value.validate(true).is_err());
        let mut older = manifest();
        older.installation_contract = 0;
        assert!(older.validate(true).is_err());
    }
    #[test]
    fn package_inspection_refuses_aliases_before_running_any_code() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let app = root.join("Fixture.app");
        fs::create_dir(&app).unwrap();
        let alias = root.join("Alias.app");
        std::os::unix::fs::symlink(app, &alias).unwrap();
        assert!(inspect(&alias, true).unwrap_err().contains("canonical"));
    }
}
