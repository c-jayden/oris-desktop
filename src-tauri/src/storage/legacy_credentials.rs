// Keychain is consulted only by this explicit, one-pass migration boundary.
use std::{collections::BTreeMap, path::Path, sync::Mutex};
use serde::{Deserialize, Serialize};
use crate::domain::model::Source;
use super::{env_file::EnvStore, private_files, secrets};

static CONTROL: Mutex<()> = Mutex::new(());
#[derive(Default, Serialize, Deserialize)]
struct State { #[serde(default)] attempted: bool, #[serde(default)] items: BTreeMap<String, String>, #[serde(default)] targets: BTreeMap<String, String>, #[serde(default)] hook_attempted: bool }
fn read(root: &Path) -> Result<State, String> {
    match private_files::read(&root.join("legacy-credentials.json"), 1024 * 1024)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| "旧凭据迁移记录无效；未覆盖".into()),
        None => Ok(State::default()),
    }
}
fn save(root: &Path, state: &State) -> Result<(), String> {
    private_files::put(&root.join("legacy-credentials.json"), &serde_json::to_vec_pretty(state).map_err(|_| "无法编码迁移记录")?)
}
fn is_pending(value: &str) -> bool { matches!(value, "pending" | "failed" | "attempting") }
fn unresolved(root: &Path, state: &State, name: &str) -> bool {
    if !state.items.get(name).is_some_and(|v| is_pending(v)) { return false; }
    if name == "identity:owner" { return private_files::read(&root.join("identity/owner.bin"), 8192).map(|v| v.is_none()).unwrap_or(true); }
    let variable = state.targets.get(name).cloned().or_else(|| secrets::environment_name(name));
    !variable.is_some_and(|key| super::env_file::global().ok().and_then(|env| env.origin(&key)).is_some())
}

pub fn pending(name: &str) -> bool {
    super::paths::mac_data_dir().and_then(|root| read(&root).map(|state| unresolved(&root, &state, name))).unwrap_or(true)
}
pub fn status() -> serde_json::Value {
    match super::paths::mac_data_dir().and_then(|root| read(&root).map(|state| (root, state))) {
        Ok((root, state)) => serde_json::json!({"attempted":state.attempted,"pending":state.items.keys().filter(|name| unresolved(&root, &state, name)).count()}),
        Err(_) => serde_json::json!({"attempted":true,"pending":0,"error":"迁移记录暂不可读"}),
    }
}
pub fn mark_replaced(name: &str) {
    let result = (|| {
        let _guard = CONTROL.lock().map_err(|_| "迁移正在进行")?;
        let root = super::paths::mac_data_dir()?; let mut state = read(&root)?;
        state.items.insert(name.into(), "file_present".into()); save(&root, &state)
    })();
    if result.is_err() { log::warn!("LEGACY_MIGRATION_MARK_FAILED; file value remains authoritative"); }
}

fn migrate_item(root: &Path, env: &EnvStore, name: &str, state: &mut State,
    reader: impl FnOnce() -> Result<Option<Vec<u8>>, String>) -> Result<(), String> {
    let existing = if name == "identity:owner" {
        private_files::read(&root.join("identity/owner.bin"), 8192)?.is_some()
    } else {
        let key = state.targets.get(name).cloned().or_else(|| secrets::environment_name(name)).ok_or("未知旧凭据类型")?;
        env.origin(&key).is_some()
    };
    if existing { state.items.insert(name.into(), "file_present".into()); return save(root, state); }
    state.items.insert(name.into(), "attempting".into()); save(root, state)?;
    let result = (|| {
        match reader()? {
            None => { state.items.insert(name.into(), "missing".into()); },
            Some(mut bytes) => {
                let written = (|| { if name == "identity:owner" {
                    crate::platform::face::validate_profile_bytes(&bytes)?;
                    let path = root.join("identity/owner.bin");
                    if private_files::read(&path, 8192)?.is_none() { private_files::write(&path, &bytes, None)?; }
                    Ok(())
                } else {
                    let value = std::str::from_utf8(&bytes).map_err(|_| "旧凭据不是有效文本")?;
                    let key = state.targets.get(name).cloned().or_else(|| secrets::environment_name(name)).ok_or("未知旧凭据类型")?;
                    env.insert_missing(&key, value).map(|_| ())
                } })();
                bytes.fill(0); written?;
                state.items.insert(name.into(), "migrated".into());
            },
        }
        Ok(())
    })();
    if result.is_err() { state.items.insert(name.into(), "failed".into()); }
    save(root, state)?;
    result
}

fn native_read(name: &str, allow_ui: bool) -> Result<Option<Vec<u8>>, String> {
    if name == "identity:owner" { crate::platform::face::read_legacy_owner_bytes(allow_ui) }
    else { secrets::read_legacy_keychain(name, allow_ui).map(|value| value.map(String::into_bytes)) }
}

pub fn migrate_once(sources: &[Source], explicit_retry: bool) -> Result<(), String> {
    let _guard = CONTROL.lock().map_err(|_| "旧凭据迁移正在进行")?;
    let root = super::paths::mac_data_dir()?; let env = super::env_file::global()?;
    let mut state = read(&root)?;
    if !state.hook_attempted || explicit_retry {
        state.hook_attempted = true; save(&root, &state)?;
        if env.origin("ORIS_CODEX_HOOK_TOKEN").is_none() {
            if let Some(bytes) = private_files::read(&root.join("codex-hook.json"), 65536)? {
                let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| "旧 Hook 配置无效；内容已隐藏")?;
                if let Some(token) = value.get("token").and_then(serde_json::Value::as_str) {
                    if token.len() < 32 || token.len() > 256 || token.chars().any(char::is_control) { return Err("旧 Hook 令牌格式无效；未修改".into()); }
                    env.insert_missing("ORIS_CODEX_HOOK_TOKEN", token)?;
                }
            }
        }
    }
    if state.attempted && !explicit_retry { return Ok(()); }
    for name in ["minimax", "summary", "identity:owner"].into_iter().map(str::to_owned)
        .chain(sources.iter().filter(|s| s.kind == "mail").map(|s| format!("mail:{}", s.id))) {
        state.items.entry(name).or_insert("pending".into());
    }
    // Write before any system prompt. A cancelled/crashed attempt is never retried by polling.
    state.attempted = true; save(&root, &state)?;
    for source in sources.iter().filter(|s| s.kind == "mail") {
        if let Some(reference) = source.config.get("secret_env").and_then(serde_json::Value::as_str) {
            if !reference.is_empty() {
                state.targets.insert(format!("mail:{}", source.id), reference.into());
                if env.origin(reference).is_some() { state.items.insert(format!("mail:{}", source.id), "file_present".into()); }
            }
        }
    }
    save(&root, &state)?;
    let names: Vec<_> = state.items.iter().filter(|(_, v)| is_pending(v)).map(|(name, _)| name.clone()).collect();
    let mut first_error = None;
    for name in names {
        if let Err(error) = migrate_item(&root, env, &name, &mut state, || native_read(&name, explicit_retry)) {
            log::warn!("LEGACY_MIGRATION_PAUSED; remaining items require explicit retry");
            if explicit_retry { return Err(error); }
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

pub fn retry_one(name: &str) -> Result<(), String> { retry_with_reference(name, None) }

pub fn retry_with_reference(name: &str, reference: Option<&str>) -> Result<(), String> {
    let _guard = CONTROL.lock().map_err(|_| "旧凭据迁移正在进行")?;
    let root = super::paths::mac_data_dir()?; let env = super::env_file::global()?;
    let mut state = read(&root)?; state.attempted = true;
    if let Some(reference) = reference.filter(|value| !value.is_empty()) { state.targets.insert(name.into(), reference.into()); }
    migrate_item(&root, env, name, &mut state, || native_read(name, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_does_not_read_or_overwrite_existing_new_secrets() {
        let root = tempfile::tempdir().unwrap(); let env = EnvStore::open(root.path(), Default::default()).unwrap();
        env.set("ORIS_MINIMAX_API_KEY", "new-fixture").unwrap();
        let mut state = State::default();
        migrate_item(root.path(), &env, "minimax", &mut state, || panic!("must not read Keychain")).unwrap();
        assert_eq!(env.get("ORIS_MINIMAX_API_KEY").as_deref(), Some("new-fixture"));
        env.set("ORIS_MINIMAX_API_KEY", "").unwrap();
        migrate_item(root.path(), &env, "minimax", &mut state, || panic!("must not resurrect cleared secret")).unwrap();
    }
    #[test]
    fn denied_migration_is_recorded_without_destroying_old_or_new_data() {
        let root = tempfile::tempdir().unwrap(); let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let mut state = State { attempted: true, ..Default::default() };
        assert!(migrate_item(root.path(), &env, "summary", &mut state, || Err("fixture denial".into())).is_err());
        assert_eq!(read(root.path()).unwrap().items["summary"], "failed");
        assert!(!root.path().join(".env").exists());
        migrate_item(root.path(), &env, "summary", &mut state, || Ok(Some(b"fixture-key".to_vec()))).unwrap();
        assert_eq!(env.get("ORIS_SUMMARY_API_KEY").as_deref(), Some("fixture-key"));
    }
}
