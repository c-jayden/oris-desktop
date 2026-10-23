//! Narrow handoff of the pinned old GUI identity helper. Never execute it or
//! replace an unknown user script; retain raw bytes for forward recovery.
#[cfg(windows)]
use super::windows_binding::Binding;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
const OLD_SHA256: &str = "02bb66e9465418a1b63c86e82da46b32e16b88d3e427e31b85419b3563ec9c92";
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn normalized(bytes: &[u8]) -> Result<String, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| "Legacy helper encoding is unsupported")?;
    Ok(digest(text.replace("\r\n", "\n").as_bytes()))
}
fn adopt(bytes: &[u8], approved: Option<&str>, replacement: &[u8]) -> Result<(), String> {
    if bytes.len() > 65536 || replacement.len() > 65536 {
        return Err("Legacy helper exceeds its bound".into());
    }
    if bytes == replacement
        || approved == Some(digest(bytes).as_str())
        || normalized(bytes)? == OLD_SHA256
    {
        return Ok(());
    }
    Err(
        "Unknown/customized deployed helper was not replaced; review its exact version first"
            .into(),
    )
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub user_sid: String,
    pub database_id: String,
    pub legacy_executable: PathBuf,
    pub legacy_sha256: String,
    pub path: PathBuf,
    pub before: Vec<u8>,
    pub next: Vec<u8>,
    pub uninstaller_sha256: Option<String>,
}
impl Plan {
    #[cfg(windows)]
    pub fn matches(&self, owner: &Binding) -> Result<(), String> {
        if owner.development
            || self.user_sid != owner.user_sid
            || self.database_id != owner.database_id
            || self.path
                != self
                    .legacy_executable
                    .parent()
                    .ok_or("Legacy root missing")?
                    .join("windows/register-identity.ps1")
            || self.legacy_sha256.len() != 64
            || self.before.is_empty()
            || self.next.is_empty()
            || self.before.len() > 65536
            || self.next.len() > 65536
            || self
                .uninstaller_sha256
                .as_ref()
                .is_some_and(|v| v.len() != 64)
        {
            return Err("Deployed helper handoff differs from selected legacy owner".into());
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(windows)]
struct Approved {
    schema: u32,
    user_sid: String,
    database_id: String,
    path: PathBuf,
    legacy_sha256: String,
    helper_sha256: String,
}
#[cfg(windows)]
mod native {
    use super::*;
    use crate::{
        platform::{windows_files as files, windows_legacy::Fence, windows_security},
        storage::private_files,
    };
    const RECORD: &str = "control/windows-legacy-helper.json";
    const SAFE: &[u8] = include_bytes!("../../native/windows/register-identity.ps1");
    pub fn capture(
        data: &std::path::Path,
        owner: &Binding,
        legacy: Option<&Fence>,
    ) -> Result<Option<Plan>, String> {
        let Some(legacy) = legacy else {
            return Ok(None);
        };
        let root = legacy
            .executable
            .parent()
            .ok_or("Legacy executable root missing")?;
        let path = root.join("windows/register-identity.ps1");
        let Some(before) = files::read_shared_metadata(&path, 65536)? else {
            return Ok(None);
        };
        let approved = private_files::read(&data.join(RECORD), 32768)?
            .map(|bytes| {
                serde_json::from_slice::<Approved>(&bytes)
                    .map_err(|_| "Invalid previous helper handoff record")
            })
            .transpose()?;
        if let Some(record) = &approved {
            if record.schema != 1
                || record.user_sid != owner.user_sid
                || record.database_id != owner.database_id
                || record.path != path
                || record.legacy_sha256 != legacy.sha256
            {
                return Err("Previous helper approval belongs to another source/dataset".into());
            }
        }
        adopt(
            &before,
            approved.as_ref().map(|v| v.helper_sha256.as_str()),
            SAFE,
        )?;
        let uninstaller = root.join("uninstall.exe");
        let uninstaller_sha256 = if uninstaller.exists() {
            Some(Fence::acquire(&uninstaller, None)?.sha256.clone())
        } else {
            None
        };
        let plan = Plan {
            user_sid: owner.user_sid.clone(),
            database_id: owner.database_id.clone(),
            legacy_executable: legacy.executable.clone(),
            legacy_sha256: legacy.sha256.clone(),
            path,
            before,
            next: SAFE.to_vec(),
            uninstaller_sha256,
        };
        plan.matches(owner)?;
        Ok(Some(plan))
    }
    pub fn publish(
        data: &std::path::Path,
        plan: &Plan,
        owner: &Binding,
        legacy: &Fence,
    ) -> Result<Option<Fence>, String> {
        plan.matches(owner)?;
        if plan.user_sid != windows_security::current_identity()?.user_sid
            || plan.legacy_executable != legacy.executable
            || plan.legacy_sha256 != legacy.sha256
            || plan.next != SAFE
        {
            return Err("Helper journal no longer matches held legacy image/current guard".into());
        }
        let uninstaller = legacy
            .executable
            .parent()
            .ok_or("Legacy root missing")?
            .join("uninstall.exe");
        let _uninstaller = if let Some(hash) = &plan.uninstaller_sha256 {
            Some(Fence::acquire(&uninstaller, Some(hash))?)
        } else {
            if uninstaller.exists() {
                return Err("Legacy uninstaller appeared after staging; handoff refused".into());
            }
            None
        };
        let current = files::read_shared_metadata(&plan.path, 65536)?
            .ok_or("Captured old helper disappeared")?;
        if current != plan.next {
            if current != plan.before {
                return Err("Deployed helper changed during handoff; no overwrite occurred".into());
            }
            files::replace_shared_metadata(&plan.path, &plan.next, Some(&plan.before))?;
        }
        let approved = Approved {
            schema: 1,
            user_sid: plan.user_sid.clone(),
            database_id: plan.database_id.clone(),
            path: plan.path.clone(),
            legacy_sha256: plan.legacy_sha256.clone(),
            helper_sha256: digest(&plan.next),
        };
        private_files::put(
            &data.join(RECORD),
            &serde_json::to_vec_pretty(&approved).map_err(|_| "Cannot record helper handoff")?,
        )?;
        Ok(_uninstaller)
    }
}
#[cfg(windows)]
pub use native::{capture, publish};
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_scripts_are_never_adopted_by_filename_or_product_name() {
        assert!(adopt(b"custom user script", None, b"new guard").is_err());
        adopt(
            b"approved old guard",
            Some(&digest(b"approved old guard")),
            b"new guard",
        )
        .unwrap();
        adopt(b"new guard", None, b"new guard").unwrap();
        assert!(adopt(
            b"changed guard",
            Some(&digest(b"approved old guard")),
            b"new guard"
        )
        .is_err());
    }
    #[test]
    fn line_endings_and_bom_do_not_change_known_template_identity() {
        assert_eq!(
            normalized(b"line\nnext\n").unwrap(),
            normalized(b"\xef\xbb\xbfline\r\nnext\r\n").unwrap()
        );
        assert!(normalized(&[255]).is_err());
    }
}
