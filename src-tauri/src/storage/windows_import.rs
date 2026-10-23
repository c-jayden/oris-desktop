//! Explicit offline legacy conversion. No implicit global fallback on startup.
use super::{env_file, private_files, secrets};
use crate::domain::model::Source;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub schema: u8,
    pub phase: String,
    pub imported_values: usize,
    pub preserved_current_environment: bool,
    pub imported_identity: bool,
    pub missing: Vec<String>,
}
struct Secret(Vec<u8>);
impl Drop for Secret {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}
fn variable(value: &str) -> bool {
    value.starts_with("ORIS_")
        && value.len() <= 240
        && value
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || value == b'_')
}
fn plan(
    sources: &[Source],
    plain: &str,
    mut read: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>,
) -> Result<(String, usize, Vec<String>), String> {
    let (_, existing) = env_file::legacy_document(plain, &BTreeMap::new())?;
    let mut targets = vec![
        ("minimax".to_owned(), "ORIS_MINIMAX_API_KEY".to_owned()),
        ("summary".to_owned(), "ORIS_SUMMARY_API_KEY".to_owned()),
    ];
    for source in sources.iter().filter(|source| source.kind == "mail") {
        let credential = source.config["credential_id"]
            .as_str()
            .filter(|value| !value.is_empty())
            .unwrap_or(&source.id);
        let name = format!("mail:{credential}");
        let fallback = secrets::environment_name(&name).ok_or("Invalid legacy mail credential")?;
        let target = source.config["secret_env"]
            .as_str()
            .filter(|value| !value.is_empty())
            .unwrap_or(&fallback)
            .to_owned();
        if !variable(&target) {
            return Err("Invalid legacy source credential reference".into());
        }
        targets.push((name, target));
    }
    let mut additions = BTreeMap::new();
    let mut missing = vec![];
    let mut cache = BTreeMap::<String, Option<Secret>>::new();
    for (name, target) in targets {
        // An existing empty assignment is an intentional deletion; never consult
        // the old store to restore it. Current process environment is not read.
        if existing.contains_key(&target) {
            continue;
        }
        if !cache.contains_key(&name) {
            cache.insert(name.clone(), read(&name)?.map(Secret));
        }
        let Some(value) = cache.get(&name).and_then(Option::as_ref) else {
            missing.push(name);
            continue;
        };
        let value = std::str::from_utf8(&value.0)
            .map_err(|_| "Legacy credential text is invalid; contents redacted")?;
        if value.len() > 32768 || value.contains('\0') {
            return Err("Invalid legacy credential size/format; contents redacted".into());
        }
        if additions
            .get(&target)
            .is_some_and(|previous| previous != value)
        {
            return Err("Legacy sources disagree on a shared credential reference; explicit repair required".into());
        }
        additions.insert(target, value.to_owned());
    }
    let count = additions.len();
    let (document, _) = env_file::legacy_document(plain, &additions)?;
    Ok((document, count, missing))
}
fn apply(
    root: &Path,
    sources: &[Source],
    mut reader: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>,
    seal_env: impl Fn(&[u8]) -> Result<Vec<u8>, String>,
    seal_identity: impl Fn(&[u8]) -> Result<Vec<u8>, String>,
    validate_identity: impl Fn(&[u8]) -> Result<(), String>,
) -> Result<Summary, String> {
    let marker = root.join("control/windows-legacy-import.json");
    if let Some(bytes) = private_files::read(&marker, 65536)? {
        let state: Summary =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid Windows import journal")?;
        if state.schema != 1 {
            return Err("Unsupported Windows import journal".into());
        }
        if state.phase == "ready" {
            if private_files::read(&root.join(".env.dpapi"), 2 * 1024 * 1024)?.is_none() {
                return Err(
                    "Imported environment is missing; old values will not be resurrected".into(),
                );
            }
            return Ok(state);
        }
        // A crashed import is never silently retried against a changed global
        // store. The staging migration can be rebuilt from its preserved source.
        return Err("Interrupted Windows credential import requires staging reconciliation".into());
    }
    let environment = root.join(".env.dpapi");
    let identity = root.join("identity/owner.dpapi");
    let current = private_files::read(&environment, 2 * 1024 * 1024)?;
    let plain = if current.is_none() {
        private_files::read(&root.join(".env"), 1024 * 1024)?
    } else {
        None
    };
    let original = std::str::from_utf8(plain.as_deref().unwrap_or_default())
        .map_err(|_| "Legacy environment is not UTF-8; contents redacted")?;
    let hook_path = root.join("codex-hook.json");
    let mut hook = None;
    let mut original_document = original.to_owned();
    if current.is_none() {
        hook = private_files::read(&hook_path, 65536)?;
        let (_, existing) = env_file::legacy_document(original, &BTreeMap::new())?;
        if !existing.contains_key("ORIS_CODEX_HOOK_TOKEN") {
            if let Some(bytes) = &hook {
                let value: serde_json::Value = serde_json::from_slice(bytes)
                    .map_err(|_| "Legacy hook configuration is invalid; token redacted")?;
                let token = value["token"].as_str().ok_or("Legacy hook token missing")?;
                if token.len() < 32 || token.len() > 256 || token.chars().any(char::is_control) {
                    return Err("Legacy hook token format invalid; token redacted".into());
                }
                original_document = env_file::legacy_document(
                    original,
                    &BTreeMap::from([("ORIS_CODEX_HOOK_TOKEN".into(), token.into())]),
                )?
                .0;
            }
        }
    }
    let (document, count, missing) = if current.is_none() {
        plan(sources, &original_document, &mut reader)?
    } else {
        (String::new(), 0, vec![])
    };
    let existing_identity = private_files::read(&identity, 65536)?;
    let profile = if existing_identity.is_none() {
        reader("identity:owner")?.map(Secret)
    } else {
        None
    };
    if let Some(profile) = &profile {
        validate_identity(&profile.0)?;
    }
    let encrypted = if current.is_none() {
        Some(seal_env(document.as_bytes())?)
    } else {
        None
    };
    let encrypted_identity = profile
        .as_ref()
        .map(|profile| seal_identity(&profile.0))
        .transpose()?;
    let mut state = Summary {
        schema: 1,
        phase: "preparing".into(),
        imported_values: count,
        preserved_current_environment: current.is_some(),
        imported_identity: encrypted_identity.is_some(),
        missing,
    };
    private_files::write(
        &marker,
        &serde_json::to_vec(&state).map_err(|_| "Cannot encode Windows import journal")?,
        None,
    )?;
    let result = (|| {
        if let Some(bytes) = &encrypted {
            private_files::write(&environment, bytes, None)?;
        }
        if let Some(bytes) = &encrypted_identity {
            private_files::write(&identity, bytes, None)?;
        }
        // The original source/consistent backup is preserved. Only the fresh
        // staging copy loses plaintext after its encrypted replacement exists.
        if let Some(bytes) = &plain {
            private_files::remove(&root.join(".env"), bytes)?;
        }
        if let Some(bytes) = &hook {
            private_files::remove(&hook_path, bytes)?;
        }
        state.phase = "ready".into();
        private_files::put(
            &marker,
            &serde_json::to_vec(&state).map_err(|_| "Cannot encode Windows import outcome")?,
        )?;
        Ok(state)
    })();
    if result.is_err() {
        if let Some(bytes) = &encrypted_identity {
            let _ = private_files::remove(&identity, bytes);
        }
        if let Some(bytes) = &encrypted {
            let _ = private_files::remove(&environment, bytes);
        }
        if let Some(bytes) = &plain {
            if private_files::read(&root.join(".env"), 1024 * 1024)
                .ok()
                .flatten()
                .is_none()
            {
                let _ = private_files::write(&root.join(".env"), bytes, None);
            }
        }
        if let Some(bytes) = &hook {
            if private_files::read(&hook_path, 65536)
                .ok()
                .flatten()
                .is_none()
            {
                let _ = private_files::write(&hook_path, bytes, None);
            }
        }
        // Never remove a value changed by someone else. A preparing marker keeps
        // runtime stopped rather than pretending rollback/recovery succeeded.
    }
    result
}
#[cfg(windows)]
pub fn import(
    root: &Path,
    sources: &[Source],
    legacy_credentials: &Path,
) -> Result<Summary, String> {
    use crate::platform::{face, windows_credentials as credentials};
    apply(
        root,
        sources,
        |name| credentials::read_legacy_at(legacy_credentials, name),
        credentials::seal_environment,
        credentials::seal_identity,
        face::validate_profile_bytes,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn source(id: &str, key: &str) -> Source {
        Source {
            revision: 0,
            id: id.into(),
            name: "Synthetic".into(),
            kind: "mail".into(),
            enabled: false,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({"secret_env":key}),
            created_at: 1,
        }
    }
    fn seal(bytes: &[u8]) -> Result<Vec<u8>, String> {
        let mut value = b"fixture ciphertext:".to_vec();
        value.extend(bytes.iter().map(|value| value ^ 0xA5));
        Ok(value)
    }
    #[test]
    fn explicit_hook_conversion_encrypts_the_staged_token_and_retains_a_plain_tombstone() {
        let root = tempfile::tempdir().unwrap();
        let token = "synthetic-hook-token-at-least-32-characters";
        private_files::write(
            &root.path().join("codex-hook.json"),
            &serde_json::to_vec(&serde_json::json!({"token":token})).unwrap(),
            None,
        )
        .unwrap();
        apply(root.path(), &[], |_| Ok(None), seal, seal, |_| Ok(())).unwrap();
        assert!(!root.path().join("codex-hook.json").exists());
        let encrypted = std::fs::read(root.path().join(".env.dpapi")).unwrap();
        let clear: Vec<u8> = encrypted[b"fixture ciphertext:".len()..]
            .iter()
            .map(|value| value ^ 0xA5)
            .collect();
        assert!(String::from_utf8(clear)
            .unwrap()
            .contains("ORIS_CODEX_HOOK_TOKEN"));
        let root = tempfile::tempdir().unwrap();
        private_files::write(
            &root.path().join(".env"),
            b"ORIS_CODEX_HOOK_TOKEN=''\n",
            None,
        )
        .unwrap();
        private_files::write(
            &root.path().join("codex-hook.json"),
            b"invalid old config must not be read",
            None,
        )
        .unwrap();
        apply(root.path(), &[], |_| Ok(None), seal, seal, |_| Ok(())).unwrap();
        assert!(!root.path().join("codex-hook.json").exists());
    }
    #[test]
    fn existing_and_empty_values_win_without_reading_their_legacy_credentials() {
        let sources = vec![source("one", "ORIS_SHARED")];
        let (document, count, _) = plan(
            &sources,
            "ORIS_MINIMAX_API_KEY=''\nORIS_SUMMARY_API_KEY=current\nORIS_SHARED=''\n",
            |_| panic!("Existing values must not read the legacy store"),
        )
        .unwrap();
        assert_eq!(count, 0);
        assert!(document.contains("ORIS_SHARED=''"));
    }
    #[test]
    fn shared_references_with_different_old_values_fail_before_any_write() {
        let sources = vec![source("one", "ORIS_SHARED"), source("two", "ORIS_SHARED")];
        let result = plan(&sources, "", |name| {
            Ok(if name.starts_with("mail:") {
                Some(name.as_bytes().to_vec())
            } else {
                None
            })
        });
        assert!(result.unwrap_err().contains("disagree"));
    }
    #[test]
    fn explicit_import_is_encrypted_once_and_never_resurrects_a_later_deletion() {
        let root = tempfile::tempdir().unwrap();
        private_files::write(
            &root.path().join(".env"),
            b"ORIS_MINIMAX_API_KEY=''\n",
            None,
        )
        .unwrap();
        let state = apply(
            root.path(),
            &[],
            |name| {
                Ok(if name == "summary" {
                    Some(b"synthetic-value".to_vec())
                } else {
                    None
                })
            },
            seal,
            seal,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(state.imported_values, 1);
        assert!(!root.path().join(".env").exists());
        let ciphertext = std::fs::read(root.path().join(".env.dpapi")).unwrap();
        assert!(!ciphertext
            .windows(15)
            .any(|value| value == b"synthetic-value"));
        let again = apply(
            root.path(),
            &[],
            |_| panic!("Completed import must not retry"),
            seal,
            seal,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(again.phase, "ready");
        std::fs::remove_file(root.path().join(".env.dpapi")).unwrap();
        assert!(apply(
            root.path(),
            &[],
            |_| panic!("Missing new store must not reimport"),
            seal,
            seal,
            |_| Ok(())
        )
        .is_err());
    }
    #[test]
    fn current_encrypted_environment_and_identity_tombstone_suppress_global_reads() {
        let root = tempfile::tempdir().unwrap();
        private_files::write(&root.path().join(".env.dpapi"), b"current", None).unwrap();
        private_files::write(
            &root.path().join("identity/owner.dpapi"),
            b"forgotten",
            None,
        )
        .unwrap();
        let state = apply(
            root.path(),
            &[],
            |_| panic!("Current files must win"),
            seal,
            seal,
            |_| Ok(()),
        )
        .unwrap();
        assert!(state.preserved_current_environment);
        assert!(!state.imported_identity);
        assert_eq!(
            std::fs::read(root.path().join(".env.dpapi")).unwrap(),
            b"current"
        );
    }
    #[test]
    fn read_or_identity_failure_leaves_target_values_unpublished() {
        let root = tempfile::tempdir().unwrap();
        assert!(apply(
            root.path(),
            &[],
            |_| Err("synthetic denial".into()),
            seal,
            seal,
            |_| Ok(())
        )
        .is_err());
        assert!(!root.path().join(".env.dpapi").exists());
        assert!(apply(
            root.path(),
            &[],
            |name| Ok(if name == "identity:owner" {
                Some(b"invalid-profile".to_vec())
            } else {
                None
            }),
            seal,
            seal,
            |_| Err("invalid identity".into())
        )
        .is_err());
        assert!(!root.path().join(".env.dpapi").exists());
    }
}
