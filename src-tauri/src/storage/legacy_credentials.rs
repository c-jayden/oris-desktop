// Keychain is consulted only by this explicit, one-pass migration boundary.
use super::{env_file::EnvStore, private_files, secrets};
use crate::domain::model::Source;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Mutex,
};

static CONTROL: Mutex<()> = Mutex::new(());
#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    attempted: bool,
    #[serde(default)]
    items: BTreeMap<String, String>,
    #[serde(default)]
    targets: BTreeMap<String, String>,
    #[serde(default)]
    hook_attempted: bool,
    #[serde(default)]
    hook_error: bool,
}
fn read(root: &Path) -> Result<State, String> {
    match private_files::read(&root.join("legacy-credentials.json"), 1024 * 1024)? {
        Some(bytes) => {
            serde_json::from_slice(&bytes).map_err(|_| "旧凭据迁移记录无效；未覆盖".into())
        }
        None => Ok(State::default()),
    }
}
fn save(root: &Path, state: &State) -> Result<(), String> {
    private_files::put(
        &root.join("legacy-credentials.json"),
        &serde_json::to_vec_pretty(state).map_err(|_| "无法编码迁移记录")?,
    )
}
fn is_pending(value: &str) -> bool {
    matches!(value, "pending" | "failed" | "attempting")
}
fn unresolved(root: &Path, env: &EnvStore, state: &State, name: &str) -> bool {
    if !state.items.get(name).is_some_and(|v| is_pending(v)) {
        return false;
    }
    if name == "identity:owner" {
        return private_files::read(&root.join("identity/owner.bin"), 8192)
            .map(|v| v.is_none())
            .unwrap_or(true);
    }
    let variable = state
        .targets
        .get(name)
        .cloned()
        .or_else(|| secrets::environment_name(name));
    variable.is_none_or(|key| env.origin(&key).is_none())
}

pub fn pending(name: &str) -> bool {
    super::paths::mac_data_dir()
        .and_then(|root| {
            read(&root).and_then(|state| {
                super::env_file::global().map(|env| unresolved(&root, env, &state, name))
            })
        })
        .unwrap_or(true)
}
pub fn status(sources: &[Source]) -> serde_json::Value {
    match super::paths::mac_data_dir().and_then(|root| read(&root).map(|state| (root, state))) {
        Ok((root, state)) => match super::env_file::global() {
            Ok(env) => status_at(&root, env, &state, sources),
            Err(_) => {
                serde_json::json!({"attempted":state.attempted,"pending":0,"error":"迁移状态暂不可读"})
            }
        },
        Err(_) => serde_json::json!({"attempted":true,"pending":0,"error":"迁移记录暂不可读"}),
    }
}
fn status_at(root: &Path, env: &EnvStore, state: &State, sources: &[Source]) -> serde_json::Value {
    let names = current_names(sources);
    let hook = state.hook_error && env.origin("ORIS_CODEX_HOOK_TOKEN").is_none();
    let mut status = serde_json::json!({"attempted":state.attempted,"pending":state.items.keys().filter(|name|names.contains(*name)&&unresolved(root,env,state,name)).count()+usize::from(hook)});
    if hook {
        status["error"] = serde_json::json!("旧 Hook 配置需要检查，当前有效凭据仍保留");
    }
    status
}
pub fn mark_replaced(name: &str) {
    let result = (|| {
        let _guard = CONTROL.lock().map_err(|_| "迁移正在进行")?;
        let root = super::paths::mac_data_dir()?;
        let mut state = read(&root)?;
        state.items.insert(name.into(), "file_present".into());
        save(&root, &state)
    })();
    if result.is_err() {
        log::warn!("LEGACY_MIGRATION_MARK_FAILED; file value remains authoritative");
    }
}

fn migrate_item(
    root: &Path,
    env: &EnvStore,
    name: &str,
    state: &mut State,
    reader: impl FnOnce() -> Result<Option<Vec<u8>>, String>,
) -> Result<(), String> {
    let existing = if name == "identity:owner" {
        private_files::read(&root.join("identity/owner.bin"), 8192)?.is_some()
    } else {
        let key = state
            .targets
            .get(name)
            .cloned()
            .or_else(|| secrets::environment_name(name))
            .ok_or("未知旧凭据类型")?;
        env.origin(&key).is_some()
    };
    if existing {
        state.items.insert(name.into(), "file_present".into());
        return save(root, state);
    }
    state.items.insert(name.into(), "attempting".into());
    save(root, state)?;
    let result = (|| {
        match reader()? {
            None => {
                state.items.insert(name.into(), "missing".into());
            }
            Some(mut bytes) => {
                let written = (|| {
                    if name == "identity:owner" {
                        crate::platform::face::validate_profile_bytes(&bytes)?;
                        let path = root.join("identity/owner.bin");
                        if private_files::read(&path, 8192)?.is_none() {
                            private_files::write(&path, &bytes, None)?;
                        }
                        Ok(())
                    } else {
                        let value =
                            std::str::from_utf8(&bytes).map_err(|_| "旧凭据不是有效文本")?;
                        let key = state
                            .targets
                            .get(name)
                            .cloned()
                            .or_else(|| secrets::environment_name(name))
                            .ok_or("未知旧凭据类型")?;
                        env.insert_missing(&key, value).map(|_| ())
                    }
                })();
                bytes.fill(0);
                written?;
                state.items.insert(name.into(), "migrated".into());
            }
        }
        Ok(())
    })();
    if result.is_err() {
        state.items.insert(name.into(), "failed".into());
    }
    save(root, state)?;
    result
}

fn native_read(name: &str, allow_ui: bool) -> Result<Option<Vec<u8>>, String> {
    if name == "identity:owner" {
        crate::platform::face::read_legacy_owner_bytes(allow_ui)
    } else {
        secrets::read_legacy_keychain(name, allow_ui).map(|value| value.map(String::into_bytes))
    }
}

pub fn migrate_once(sources: &[Source], explicit_retry: bool) -> Result<(), String> {
    let _guard = CONTROL.lock().map_err(|_| "旧凭据迁移正在进行")?;
    let root = super::paths::mac_data_dir()?;
    let env = super::env_file::global()?;
    migrate_with(&root, env, sources, explicit_retry, native_read)
}
fn current_names(sources: &[Source]) -> BTreeSet<String> {
    ["minimax", "summary", "identity:owner"]
        .into_iter()
        .map(str::to_owned)
        .chain(
            sources
                .iter()
                .filter(|source| source.kind == "mail")
                .map(|source| format!("mail:{}", source.id)),
        )
        .collect()
}
fn migrate_with(
    root: &Path,
    env: &EnvStore,
    sources: &[Source],
    explicit_retry: bool,
    mut reader: impl FnMut(&str, bool) -> Result<Option<Vec<u8>>, String>,
) -> Result<(), String> {
    let mut state = read(root)?;
    let mut first_error = None;
    if !state.hook_attempted || explicit_retry {
        state.hook_attempted = true;
        save(root, &state)?;
        let hook = (|| {
            if env.origin("ORIS_CODEX_HOOK_TOKEN").is_none() {
                if let Some(bytes) = private_files::read(&root.join("codex-hook.json"), 65536)? {
                    let value: serde_json::Value = serde_json::from_slice(&bytes)
                        .map_err(|_| "旧 Hook 配置无效；内容已隐藏")?;
                    if let Some(token) = value.get("token").and_then(serde_json::Value::as_str) {
                        if token.len() < 32
                            || token.len() > 256
                            || token.chars().any(char::is_control)
                        {
                            return Err("旧 Hook 令牌格式无效；未修改".into());
                        }
                        env.insert_missing("ORIS_CODEX_HOOK_TOKEN", token)?;
                    }
                }
            }
            Ok(())
        })();
        state.hook_error = hook.is_err();
        save(root, &state)?;
        if let Err(error) = hook {
            if explicit_retry {
                return Err(error);
            }
            first_error = Some(error);
        }
    }
    let already_attempted = state.attempted;
    let names = current_names(sources);
    for (name, value) in &mut state.items {
        if name.starts_with("mail:") && !names.contains(name) {
            *value = "source_removed".into();
        }
    }
    for name in &names {
        let value = state.items.entry(name.clone()).or_insert("pending".into());
        if value == "source_removed" {
            *value = "pending".into();
        }
    }
    for source in sources.iter().filter(|source| source.kind == "mail") {
        let name = format!("mail:{}", source.id);
        if let Some(reference) = source
            .config
            .get("secret_env")
            .and_then(serde_json::Value::as_str)
            .filter(|reference| !reference.is_empty())
        {
            let previous = state.targets.insert(name.clone(), reference.into());
            if env.origin(reference).is_some() {
                state.items.insert(name, "file_present".into());
            } else if previous.as_deref() != Some(reference) {
                state.items.insert(name, "pending".into());
            }
        }
    }
    // Record newly discovered references, but never repeat a denied/interrupted
    // system read at startup. A pending entry requires an explicit user retry.
    state.attempted = true;
    save(root, &state)?;
    if already_attempted && !explicit_retry {
        return first_error.map_or(Ok(()), Err);
    }
    let names: Vec<_> = state
        .items
        .iter()
        .filter(|(name, v)| names.contains(*name) && is_pending(v))
        .map(|(name, _)| name.clone())
        .collect();
    for name in names {
        if let Err(error) = migrate_item(root, env, &name, &mut state, || {
            reader(&name, explicit_retry)
        }) {
            log::warn!("LEGACY_MIGRATION_PAUSED; remaining items require explicit retry");
            if explicit_retry {
                return Err(error);
            }
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

pub fn retry_one(name: &str) -> Result<(), String> {
    retry_with_reference(name, None)
}

pub fn retry_with_reference(name: &str, reference: Option<&str>) -> Result<(), String> {
    let _guard = CONTROL.lock().map_err(|_| "旧凭据迁移正在进行")?;
    let root = super::paths::mac_data_dir()?;
    let env = super::env_file::global()?;
    let mut state = read(&root)?;
    state.attempted = true;
    if let Some(reference) = reference.filter(|value| !value.is_empty()) {
        state.targets.insert(name.into(), reference.into());
    }
    migrate_item(&root, env, name, &mut state, || native_read(name, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(id: &str, reference: &str) -> Source {
        Source {
            revision: 0,
            id: id.into(),
            name: "Fixture".into(),
            kind: "mail".into(),
            enabled: false,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({"secret_env":reference}),
            created_at: 1,
        }
    }
    #[test]
    fn automatic_migration_is_noninteractive_once_and_explicit_denial_stops_the_pass() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let mut calls = Vec::new();
        assert!(migrate_with(root.path(), &env, &[], false, |name, ui| {
            calls.push(name.to_owned());
            assert!(!ui);
            Err("fixture denied".into())
        })
        .is_err());
        assert_eq!(calls.len(), 3);
        migrate_with(root.path(), &env, &[], false, |_, _| {
            panic!("Startup retried a system read")
        })
        .unwrap();
        assert_eq!(
            status_at(root.path(), &env, &read(root.path()).unwrap(), &[])["pending"],
            3
        );
        let mut retried = Vec::new();
        assert!(migrate_with(root.path(), &env, &[], true, |name, ui| {
            retried.push(name.to_owned());
            assert!(ui);
            Err("fixture denied".into())
        })
        .is_err());
        assert_eq!(retried.len(), 1);
    }
    #[test]
    fn latest_references_are_visible_without_repeating_reads_or_importing_removed_sources() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let old = source("old", "ORIS_OLD_MAIL");
        migrate_with(root.path(), &env, &[old], false, |_, _| Ok(None)).unwrap();
        let current = source("current", "ORIS_CURRENT_MAIL");
        migrate_with(
            root.path(),
            &env,
            std::slice::from_ref(&current),
            false,
            |_, _| panic!("New reference triggered startup retry"),
        )
        .unwrap();
        let state = read(root.path()).unwrap();
        assert_eq!(state.items["mail:old"], "source_removed");
        assert_eq!(state.items["mail:current"], "pending");
        assert_eq!(
            status_at(root.path(), &env, &state, std::slice::from_ref(&current))["pending"],
            1
        );
        migrate_with(root.path(), &env, &[current], true, |name, ui| {
            assert!(ui);
            assert_eq!(name, "mail:current");
            Ok(Some(b"fixture mail value".to_vec()))
        })
        .unwrap();
        assert_eq!(
            env.get("ORIS_CURRENT_MAIL").as_deref(),
            Some("fixture mail value")
        );
        assert!(env.get("ORIS_OLD_MAIL").is_none());
    }
    #[test]
    fn a_tombstone_or_new_value_arriving_during_the_read_wins() {
        for value in ["", "new-current-value"] {
            let root = tempfile::tempdir().unwrap();
            let env = EnvStore::open(root.path(), Default::default()).unwrap();
            let mut state = State::default();
            migrate_item(root.path(), &env, "minimax", &mut state, || {
                env.set("ORIS_MINIMAX_API_KEY", value).unwrap();
                Ok(Some(b"older-keychain-value".to_vec()))
            })
            .unwrap();
            assert_eq!(env.get("ORIS_MINIMAX_API_KEY").as_deref(), Some(value));
        }
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        private_files::put(&root.path().join("identity/owner.bin"), &[]).unwrap();
        let mut state = State::default();
        migrate_item(root.path(), &env, "identity:owner", &mut state, || {
            panic!("Forgotten owner was resurrected")
        })
        .unwrap();
    }
    #[test]
    fn invalid_hook_stays_visible_and_does_not_block_independent_noninteractive_imports() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        private_files::write(
            &root.path().join("codex-hook.json"),
            b"not valid json",
            None,
        )
        .unwrap();
        assert!(migrate_with(root.path(), &env, &[], false, |name, ui| {
            assert!(!ui);
            if name == "summary" {
                Ok(Some(b"fixture-summary".to_vec()))
            } else {
                Ok(None)
            }
        })
        .is_err());
        assert_eq!(
            env.get("ORIS_SUMMARY_API_KEY").as_deref(),
            Some("fixture-summary")
        );
        let state = read(root.path()).unwrap();
        let status = status_at(root.path(), &env, &state, &[]);
        assert_eq!(status["pending"], 1);
        assert!(status["error"].is_string());
        migrate_with(root.path(), &env, &[], false, |_, _| {
            panic!("Invalid hook caused a repeated system read")
        })
        .unwrap();
        env.set("ORIS_CODEX_HOOK_TOKEN", "").unwrap();
        assert_eq!(
            status_at(root.path(), &env, &read(root.path()).unwrap(), &[])["pending"],
            0
        );
    }
    #[test]
    fn migration_does_not_read_or_overwrite_existing_new_secrets() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        env.set("ORIS_MINIMAX_API_KEY", "new-fixture").unwrap();
        let mut state = State::default();
        migrate_item(root.path(), &env, "minimax", &mut state, || {
            panic!("must not read Keychain")
        })
        .unwrap();
        assert_eq!(
            env.get("ORIS_MINIMAX_API_KEY").as_deref(),
            Some("new-fixture")
        );
        env.set("ORIS_MINIMAX_API_KEY", "").unwrap();
        migrate_item(root.path(), &env, "minimax", &mut state, || {
            panic!("must not resurrect cleared secret")
        })
        .unwrap();
    }
    #[test]
    fn denied_migration_is_recorded_without_destroying_old_or_new_data() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let mut state = State {
            attempted: true,
            ..Default::default()
        };
        assert!(
            migrate_item(root.path(), &env, "summary", &mut state, || Err(
                "fixture denial".into()
            ))
            .is_err()
        );
        assert_eq!(read(root.path()).unwrap().items["summary"], "failed");
        assert!(!root.path().join(".env").exists());
        migrate_item(root.path(), &env, "summary", &mut state, || {
            Ok(Some(b"fixture-key".to_vec()))
        })
        .unwrap();
        assert_eq!(
            env.get("ORIS_SUMMARY_API_KEY").as_deref(),
            Some("fixture-key")
        );
    }
}
