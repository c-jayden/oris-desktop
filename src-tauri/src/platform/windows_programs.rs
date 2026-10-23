//! Exact current-user Add/Remove Programs ownership, never a product-name scan.
use super::{windows_binding::Binding, windows_startup::RunValue};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};
pub type Values = BTreeMap<String, RunValue>;
#[cfg(windows)]
pub const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ORIS Desktop";
pub fn allowed(name: &str) -> bool {
    matches!(
        name,
        "" | "CurrentUser"
            | "AllUsers"
            | "MainBinaryName"
            | "DisplayName"
            | "DisplayIcon"
            | "DisplayVersion"
            | "Publisher"
            | "InstallLocation"
            | "UninstallString"
            | "NoModify"
            | "NoRepair"
            | "EstimatedSize"
            | "URLInfoAbout"
            | "URLUpdateInfo"
            | "HelpLink"
            | "ORISInstallationId"
            | "ORISDatabaseId"
            | "ORISManifestSHA256"
    )
}
fn string(value: &str) -> RunValue {
    RunValue {
        kind: 1,
        bytes: value
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect(),
    }
}
fn text(value: &RunValue) -> Result<String, String> {
    if value.kind != 1
        || value.bytes.len() > 32768
        || value.bytes.len() < 2
        || !value.bytes.len().is_multiple_of(2)
    {
        return Err("Uninstall entry must be a bounded REG_SZ".into());
    }
    let mut wide = value
        .bytes
        .chunks_exact(2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .collect::<Vec<_>>();
    if wide.pop() != Some(0) || wide.contains(&0) {
        return Err("Invalid uninstall entry termination".into());
    }
    String::from_utf16(&wide).map_err(|_| "Invalid uninstall entry Unicode".into())
}
fn quoted(path: &Path) -> Result<String, String> {
    let value = path.to_str().ok_or("Uninstall path must be Unicode")?;
    let value = value.strip_prefix(r"\\?\").unwrap_or(value);
    if value.contains(['"', '%']) || value.chars().any(char::is_control) {
        return Err("Uninstall command cannot contain expansion/control".into());
    }
    Ok(format!("\"{value}\""))
}
pub fn for_binding(owner: &Binding) -> Result<Values, String> {
    owner.metadata()?;
    if owner.development {
        return Err("Developer fixtures cannot claim uninstall registration".into());
    }
    let mut values = Values::new();
    for (name, value) in [
        ("DisplayName", "ORIS Desktop".into()),
        ("Publisher", "Jayden H".into()),
        ("DisplayVersion", owner.version.clone()),
        ("MainBinaryName", "oris-service.exe".into()),
        ("InstallLocation", quoted(&owner.package)?),
        (
            "DisplayIcon",
            quoted(&owner.package.join("oris-desktop.exe"))?,
        ),
        (
            "UninstallString",
            format!(
                "{} --uninstall",
                quoted(&owner.package.join("oris-service.exe"))?
            ),
        ),
        ("ORISInstallationId", owner.installation_id.clone()),
        ("ORISDatabaseId", owner.database_id.clone()),
        ("ORISManifestSHA256", owner.manifest_sha256.clone()),
    ] {
        values.insert(name.into(), string(&value));
    }
    for name in ["NoModify", "NoRepair"] {
        values.insert(
            name.into(),
            RunValue {
                kind: 4,
                bytes: 1u32.to_le_bytes().to_vec(),
            },
        );
    }
    Ok(values)
}
fn validate_values(values: &Values) -> Result<(), String> {
    if values.len() > 32
        || values.keys().any(|name| !allowed(name))
        || values.values().any(|value| value.bytes.len() > 32768)
        || values.values().map(|v| v.bytes.len()).sum::<usize>() > 128 * 1024
    {
        return Err("Unknown/oversized uninstall metadata; no registration was adopted".into());
    }
    Ok(())
}
pub fn legacy_owner(values: &Values, executable: &Path) -> Result<(), String> {
    validate_values(values)?;
    let parent = executable
        .parent()
        .ok_or("Legacy executable parent missing")?;
    let required = [
        ("DisplayName", "ORIS Desktop".to_string()),
        ("Publisher", "Jayden H".to_string()),
        (
            "MainBinaryName",
            executable
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or("Legacy filename invalid")?
                .to_string(),
        ),
        ("InstallLocation", quoted(parent)?),
        ("UninstallString", quoted(&parent.join("uninstall.exe"))?),
    ];
    for (name, expected) in required {
        let actual = text(
            values
                .get(name)
                .ok_or("Legacy uninstall ownership field missing")?,
        )?;
        if !actual.eq_ignore_ascii_case(&expected) {
            return Err(
                "Legacy uninstall entry does not belong to the selected executable/root".into(),
            );
        }
    }
    let version = text(
        values
            .get("DisplayVersion")
            .ok_or("Legacy uninstall version missing")?,
    )?;
    if version.is_empty() || version.len() > 128 || version.chars().any(char::is_control) {
        return Err("Legacy uninstall version invalid".into());
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema: u32,
    pub user_sid: String,
    pub before: Option<Values>,
    pub next: Values,
}
impl Plan {
    pub fn matches(&self, owner: &Binding) -> Result<(), String> {
        if self.schema != 1 || self.user_sid != owner.user_sid || self.next != for_binding(owner)? {
            return Err("Uninstall registration plan differs from installed owner".into());
        }
        if let Some(before) = &self.before {
            validate_values(before)?;
        }
        validate_values(&self.next)
    }
    pub fn replace(&self, current: Option<&Values>) -> Result<bool, String> {
        if current == Some(&self.next) {
            return Ok(false);
        }
        if current == self.before.as_ref() {
            return Ok(true);
        }
        Err("Uninstall registration changed after capture; no foreign entry replaced".into())
    }
}
#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{capture, publish, remove};
#[cfg(test)]
mod tests {
    use super::*;
    fn owner() -> Binding {
        let root = std::path::PathBuf::from(if cfg!(windows) {
            r"C:\fixture"
        } else {
            "/fixture"
        });
        Binding {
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
            catalog_sha256: "b".repeat(64),
            signer_sha256: Some("c".repeat(64)),
            development: false,
            workers: true,
            supervised: true,
        }
    }
    #[test]
    fn new_uninstall_command_targets_primary_and_is_bound_to_the_installation() {
        let owner = owner();
        let values = for_binding(&owner).unwrap();
        assert!(text(&values["UninstallString"])
            .unwrap()
            .ends_with("oris-service.exe\" --uninstall"));
        assert_eq!(
            text(&values["ORISInstallationId"]).unwrap(),
            owner.installation_id
        );
        let mut changed = owner;
        changed.development = true;
        assert!(for_binding(&changed).is_err());
    }
    #[test]
    fn registration_recovery_does_not_adopt_a_different_owner() {
        let owner = owner();
        let plan = Plan {
            schema: 1,
            user_sid: owner.user_sid.clone(),
            before: None,
            next: for_binding(&owner).unwrap(),
        };
        plan.matches(&owner).unwrap();
        assert!(plan.replace(None).unwrap());
        assert!(!plan.replace(Some(&plan.next)).unwrap());
        let mut foreign = plan.next.clone();
        foreign.insert("UninstallString".into(), string("other.exe"));
        assert!(plan.replace(Some(&foreign)).is_err());
    }
    #[test]
    fn legacy_root_and_command_must_match_not_only_product_name() {
        let owner = owner();
        let executable = owner.package.join("oris-desktop.exe");
        let mut values = for_binding(&owner).unwrap();
        values.insert("MainBinaryName".into(), string("oris-desktop.exe"));
        values.insert(
            "UninstallString".into(),
            string(&quoted(&owner.package.join("uninstall.exe")).unwrap()),
        );
        legacy_owner(&values, &executable).unwrap();
        values.insert("UninstallString".into(), string("\"other.exe\" /S"));
        assert!(legacy_owner(&values, &executable).is_err());
        values.insert("UnknownLicense".into(), string("private"));
        assert!(validate_values(&values).is_err());
    }
}
