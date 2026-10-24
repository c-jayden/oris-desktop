// config.toml owns editable configuration; SQLite owns durable revision clocks
// and the runtime source/auth index.
use super::{env_file::EnvStore, private_files};
use crate::domain::model::{Settings, Source};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

#[derive(Clone, Serialize, Deserialize)]
struct Document {
    #[serde(default = "schema_version")]
    schema_version: u32,
    #[serde(default)]
    client_theme_pending: bool,
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    mail_ai_default_migrated: bool,
    #[serde(default, serialize_with = "serialize_sources")]
    sources: Vec<Source>,
}
fn schema_version() -> u32 {
    1
}
fn serialize_sources<S: serde::Serializer>(
    sources: &[Source],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut values = Vec::with_capacity(sources.len());
    for source in sources {
        let mut value = toml::Value::try_from(source).map_err(serde::ser::Error::custom)?;
        if let Some(table) = value.as_table_mut() {
            table.remove("revision");
        }
        values.push(value);
    }
    values.serialize(serializer)
}

#[derive(Clone)]
pub struct Checkpoint {
    document: Document,
    bytes: Vec<u8>,
}
#[derive(Default, Serialize, Deserialize)]
struct Security {
    #[serde(default)]
    history_password_hash: Option<String>,
    #[serde(default)]
    source_token_hashes: std::collections::BTreeMap<String, String>,
}
fn decode_security(bytes: &[u8]) -> Result<Security, String> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| "security.json 无效；为保护历史访问已停止操作")?;
    if value.get("history_password_hash").is_none() || value.get("source_token_hashes").is_none() {
        return Err("security.json 缺少保护字段；未重置历史访问或令牌".into());
    }
    serde_json::from_value(value).map_err(|_| "security.json 字段类型无效".into())
}
pub struct SecurityCheckpoint {
    bytes: Vec<u8>,
    after: Vec<u8>,
}

pub struct ConfigFiles {
    root: PathBuf,
    state: Mutex<Checkpoint>,
    security: Mutex<()>,
    pub env: Arc<EnvStore>,
    blocked: AtomicBool,
    pub(crate) revision_key: String,
}

pub fn token_variable(id: &str) -> String {
    format!(
        "ORIS_SOURCE_{}_TOKEN",
        id.chars()
            .map(|c| if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            })
            .collect::<String>()
    )
}

pub(crate) fn normalize_sources(sources: &mut [Source]) {
    for source in sources {
        if source.kind == "webhook" && source.config.get("token_env").is_none() {
            if source.id == "codex-hook" {
                source.config["token_env"] = serde_json::json!("ORIS_CODEX_HOOK_TOKEN");
                source.config["token_mode"] = serde_json::json!("reference");
            } else {
                source.config["token_env"] = serde_json::json!(token_variable(&source.id));
            }
        }
        if source.kind == "mail" {
            let credential = source
                .config
                .get("credential_id")
                .and_then(serde_json::Value::as_str)
                .filter(|v| !v.is_empty())
                .unwrap_or(&source.id);
            let managed = crate::storage::secrets::environment_name(&format!("mail:{credential}"))
                .unwrap_or_default();
            let reference = source
                .config
                .get("secret_env")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let mode = source
                .config
                .get("credential_mode")
                .and_then(serde_json::Value::as_str);
            if reference.is_empty() || reference == managed || mode == Some("managed") {
                source.config["secret_env"] = serde_json::json!(managed);
                source.config["credential_mode"] = serde_json::json!("managed");
            } else {
                source.config["credential_mode"] = serde_json::json!("reference");
            }
        }
    }
}

fn validate(document: &Document) -> Result<(), String> {
    if document.schema_version != 1 {
        return Err("config.toml 版本不受支持；未修改文件".into());
    }
    crate::storage::config::validate(&document.settings)?;
    if document.sources.iter().filter(|s| s.kind == "sms").count() > 1 {
        return Err("只能配置一个本机短信来源".into());
    }
    let mut ids = std::collections::HashSet::new();
    let mut variables = std::collections::HashSet::new();
    if document.sources.len() > 1000 {
        return Err("来源数量超出限制".into());
    }
    for source in &document.sources {
        crate::domain::notification_policy::validate_config(source)?;
        if source.id.is_empty()
            || source.id.len() > 128
            || !source
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || !ids.insert(&source.id)
            || !matches!(
                source.kind.as_str(),
                "local" | "mail" | "webhook" | "notification" | "sms"
            )
            || !source.config.is_object()
        {
            return Err("config.toml 来源标识、类型或配置无效；未修改文件".into());
        }
        if matches!(source.kind.as_str(), "mail" | "webhook") {
            let key = if source.kind == "mail" {
                "secret_env"
            } else {
                "token_env"
            };
            if let Some(variable) = source
                .config
                .get(key)
                .and_then(serde_json::Value::as_str)
                .filter(|v| !v.is_empty())
            {
                if !variable.starts_with("ORIS_")
                    || !variable
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    || (source
                        .config
                        .get(if source.kind == "mail" {
                            "credential_mode"
                        } else {
                            "token_mode"
                        })
                        .and_then(serde_json::Value::as_str)
                        != Some("reference")
                        && !variables.insert(variable))
                {
                    return Err("来源变量引用无效或重复；未保存".into());
                }
            }
        }
        if ["password", "token", "api_key", "authorization"]
            .iter()
            .any(|key| source.config.get(*key).is_some())
        {
            return Err("来源秘密不能直接写入 config.toml，请使用 .env 变量引用".into());
        }
    }
    Ok(())
}

fn encode(document: &Document) -> Result<Vec<u8>, String> {
    validate(document)?;
    let bytes = toml::to_string_pretty(document)
        .map(String::into_bytes)
        .map_err(|_| "无法编码 config.toml；配置包含不支持的类型")?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("config.toml 超出大小限制；未保存".into());
    }
    Ok(bytes)
}

impl ConfigFiles {
    pub fn open(
        root: &Path,
        settings: Settings,
        mut sources: Vec<Source>,
        history_hash: Option<String>,
        token_hashes: std::collections::BTreeMap<String, String>,
        env: Arc<EnvStore>,
    ) -> Result<Arc<Self>, String> {
        private_files::directory(root)?;
        let path = root.join("config.toml");
        let initialized = private_files::read(&root.join("files-initialized"), 16)?.is_some();
        if initialized
            && (private_files::read(&path, 8 * 1024 * 1024)?.is_none()
                || private_files::read(&root.join("security.json"), 1024 * 1024)?.is_none())
        {
            return Err("已迁移的配置或保护文件缺失；未从旧数据库重建，请恢复备份".into());
        }

        let (mut document, mut bytes) = match private_files::read(&path, 8 * 1024 * 1024)? {
            Some(bytes) => {
                let text = std::str::from_utf8(&bytes).map_err(|_| "config.toml 必须为 UTF-8")?;
                let raw: toml::Value = toml::from_str(text)
                    .map_err(|_| "config.toml 语法无效；未修改文件，内容已隐藏")?;
                if raw.get("sources").is_none() && sources.iter().any(|s| s.id != "local-ui") {
                    return Err("已有 config.toml 未包含 sources，但旧数据库有来源；请先备份并明确保留哪份配置".into());
                }
                let document: Document = raw
                    .try_into()
                    .map_err(|_| "config.toml 字段类型无效；未修改文件")?;
                validate(&document)?;
                (document, bytes)
            }
            None => {
                normalize_sources(&mut sources);
                let document = Document {
                    schema_version: 1,
                    client_theme_pending: true,
                    mail_ai_default_migrated: false,
                    settings,
                    sources,
                };
                let bytes = encode(&document)?;
                private_files::write(&path, &bytes, None)?;
                (document, bytes)
            }
        };
        // Legacy false values came from the old default. Migrate exactly once;
        // subsequent explicit opt-outs remain authoritative.
        if !document.mail_ai_default_migrated {
            for source in &mut document.sources {
                if source.kind == "mail" {
                    source.summary_enabled = true;
                }
            }
            document.mail_ai_default_migrated = true;
            let migrated = encode(&document)?;
            private_files::write(&path, &migrated, Some(&bytes))?;
            bytes = migrated;
        }
        let security_path = root.join("security.json");
        if private_files::read(&security_path, 1024 * 1024)?.is_none() {
            let data = serde_json::to_vec_pretty(&Security {
                history_password_hash: history_hash,
                source_token_hashes: token_hashes,
            })
            .map_err(|_| "无法编码保护配置")?;
            private_files::write(&security_path, &data, None)?;
        }
        // Never turn a corrupt protection file into an unlocked client.
        decode_security(&private_files::read(&security_path, 1024 * 1024)?.ok_or("保护配置缺失")?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [&path, &security_path] {
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))
                    .map_err(|_| "无法限制配置文件权限")?;
            }
        }
        if !initialized {
            private_files::write(&root.join("files-initialized"), b"1\n", None)?;
        }
        let key_path = root.join("revision.key");
        let revision_key = match private_files::read(&key_path, 256)? {
            Some(bytes) => String::from_utf8(bytes).map_err(|_| "Invalid revision key")?,
            None => {
                let key = super::db::new_token();
                private_files::write(&key_path, key.as_bytes(), None)?;
                key
            }
        };
        if revision_key.len() < 32
            || revision_key.len() > 256
            || revision_key.chars().any(char::is_control)
        {
            return Err("Invalid revision key".into());
        }
        Ok(Arc::new(Self {
            revision_key,
            root: root.into(),
            state: Mutex::new(Checkpoint { document, bytes }),
            security: Mutex::new(()),
            env,
            blocked: AtomicBool::new(false),
        }))
    }
    pub fn healthy(&self) -> bool {
        !self.blocked.load(Ordering::SeqCst)
    }
    pub fn block(&self) {
        self.blocked.store(true, Ordering::SeqCst);
    }
    pub fn checkpoint(&self) -> Result<Checkpoint, String> {
        self.state
            .lock()
            .map(|s| s.clone())
            .map_err(|_| "配置状态不可用".into())
    }
    pub fn settings(&self) -> Result<Settings, String> {
        Ok(self.checkpoint()?.document.settings)
    }
    pub fn sources(&self) -> Result<Vec<Source>, String> {
        Ok(self.checkpoint()?.document.sources)
    }
    fn change(&self, edit: impl FnOnce(&mut Document)) -> Result<(), String> {
        if !self.healthy() {
            return Err("配置与运行索引尚未同步，请重新启动后检查".into());
        }
        let mut state = self.state.lock().map_err(|_| "配置状态不可用")?;
        let mut next = state.document.clone();
        edit(&mut next);
        let bytes = encode(&next)?;
        private_files::write(&self.root.join("config.toml"), &bytes, Some(&state.bytes))?;
        *state = Checkpoint {
            document: next,
            bytes,
        };
        Ok(())
    }
    pub fn restore(&self, checkpoint: Checkpoint) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| "配置状态不可用")?;
        let result = private_files::write(
            &self.root.join("config.toml"),
            &checkpoint.bytes,
            Some(&state.bytes),
        );
        if result.is_err() {
            self.block();
        }
        result?;
        *state = checkpoint;
        Ok(())
    }
    #[cfg(test)]
    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        self.save_settings_intent(settings, false)
    }
    pub fn save_settings_intent(
        &self,
        settings: &Settings,
        finish_legacy_theme: bool,
    ) -> Result<(), String> {
        self.change(|doc| {
            if finish_legacy_theme || doc.settings.theme != settings.theme {
                doc.client_theme_pending = false;
            }
            doc.settings = settings.clone();
        })
    }
    pub fn save_source(&self, source: &Source) -> Result<Source, String> {
        let mut source = source.clone();
        normalize_sources(std::slice::from_mut(&mut source));
        if source.kind == "notification" {
            if let Some(bundle) = source
                .config
                .get("bundle_id")
                .and_then(serde_json::Value::as_str)
                .filter(|v| !v.is_empty())
            {
                if self.sources()?.iter().any(|s| {
                    s.id != source.id
                        && s.kind == "notification"
                        && s.config
                            .get("bundle_id")
                            .and_then(serde_json::Value::as_str)
                            == Some(bundle)
                }) {
                    return Err("此通知应用已添加；未重复保存".into());
                }
            }
        }

        self.change(|doc| {
            if let Some(old) = doc.sources.iter_mut().find(|s| s.id == source.id) {
                *old = source.clone();
            } else {
                doc.sources.push(source.clone());
            }
            doc.sources.sort_by(|a, b| a.id.cmp(&b.id));
        })?;
        Ok(source)
    }
    pub fn save_notification_sources(&self, sources: &[Source]) -> Result<(), String> {
        self.change(|doc| {
            for source in sources {
                if let Some(existing) = doc
                    .sources
                    .iter_mut()
                    .find(|existing| existing.id == source.id)
                {
                    *existing = source.clone();
                } else {
                    doc.sources.push(source.clone());
                }
            }
            doc.sources.sort_by(|a, b| a.id.cmp(&b.id));
        })
    }
    pub fn delete_source(&self, id: &str) -> Result<(), String> {
        self.change(|doc| doc.sources.retain(|s| s.id != id))
    }
    pub fn history_hash(&self) -> Result<Option<String>, String> {
        let data = private_files::read(&self.root.join("security.json"), 1024 * 1024)?
            .ok_or("历史保护配置缺失")?;
        let security: Security = decode_security(&data)?;
        Ok(security.history_password_hash)
    }
    pub fn save_history_hash(&self, value: &str) -> Result<(), String> {
        let _lock = self.security.lock().map_err(|_| "历史保护配置正在保存")?;
        let path = self.root.join("security.json");
        let old = private_files::read(&path, 1024 * 1024)?.ok_or("历史保护配置缺失")?;
        let mut state: Security = decode_security(&old)?;
        state.history_password_hash = Some(value.into());
        let bytes = serde_json::to_vec_pretty(&state).map_err(|_| "无法编码保护配置")?;
        private_files::write(&path, &bytes, Some(&old))
    }
    pub fn token_hashes(&self) -> Result<std::collections::BTreeMap<String, String>, String> {
        let data = private_files::read(&self.root.join("security.json"), 1024 * 1024)?
            .ok_or("保护配置缺失")?;
        let security: Security = decode_security(&data)?;
        Ok(security.source_token_hashes)
    }
    pub fn save_token_hash(&self, id: &str, hash: &str) -> Result<SecurityCheckpoint, String> {
        let _lock = self.security.lock().map_err(|_| "保护配置正在保存")?;
        let path = self.root.join("security.json");
        let old = private_files::read(&path, 1024 * 1024)?.ok_or("保护配置缺失")?;
        let mut security: Security = decode_security(&old)?;
        security.source_token_hashes.insert(id.into(), hash.into());
        let next = serde_json::to_vec_pretty(&security).map_err(|_| "无法编码保护配置")?;
        private_files::write(&path, &next, Some(&old))?;
        Ok(SecurityCheckpoint {
            bytes: old,
            after: next,
        })
    }
    pub fn restore_security(&self, old: SecurityCheckpoint) -> Result<(), String> {
        let _lock = self.security.lock().map_err(|_| "保护配置正在保存")?;
        private_files::write(
            &self.root.join("security.json"),
            &old.bytes,
            Some(&old.after),
        )
    }
    pub fn theme_pending(&self) -> bool {
        self.state
            .lock()
            .map(|s| s.document.client_theme_pending)
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn open(root: &Path, settings: Settings) -> Arc<ConfigFiles> {
        ConfigFiles::open(
            root,
            settings,
            vec![],
            None,
            Default::default(),
            EnvStore::open(root, Default::default()).unwrap(),
        )
        .unwrap()
    }
    #[test]
    fn legacy_mail_ai_default_is_upgraded_once_and_later_opt_out_survives() {
        let root = tempfile::tempdir().unwrap();
        let store = open(root.path(), Settings::default());
        let mut mail: Source = serde_json::from_value(serde_json::json!({"id":"fixture-mail","name":"Mail","kind":"mail","enabled":true,"summary_enabled":false,"sensitivity":"normal","config":{},"created_at":1})).unwrap();
        store.save_source(&mail).unwrap();
        let path = root.path().join("config.toml");
        let legacy = std::fs::read_to_string(&path)
            .unwrap()
            .replace("mail_ai_default_migrated = true\n", "");
        std::fs::write(&path, legacy).unwrap();
        let upgraded = open(root.path(), Settings::default());
        assert!(upgraded.sources().unwrap()[0].summary_enabled);
        mail.summary_enabled = false;
        upgraded.save_source(&mail).unwrap();
        assert!(!open(root.path(), Settings::default()).sources().unwrap()[0].summary_enabled);
    }
    #[test]
    fn incomplete_security_documents_do_not_disable_protection() {
        assert!(decode_security(b"{}").is_err());
        assert!(decode_security(br#"{"source_token_hashes":{}}"#).is_err());
        assert!(
            decode_security(br#"{"history_password_hash":null,"source_token_hashes":{}}"#).is_ok()
        );
    }
    #[test]
    fn missing_authoritative_files_never_restore_stale_database_configuration() {
        let root = tempfile::tempdir().unwrap();
        let store = open(root.path(), Settings::default());
        std::fs::remove_file(root.path().join("security.json")).unwrap();
        assert!(ConfigFiles::open(
            root.path(),
            Settings::default(),
            vec![],
            Some("stale-hash".into()),
            Default::default(),
            store.env.clone()
        )
        .is_err());
        assert!(!root.path().join("security.json").exists());
    }
    #[test]
    fn settings_survive_reload_and_existing_configuration_wins_over_database() {
        let root = tempfile::tempdir().unwrap();
        let store = open(root.path(), Settings::default());
        let mut settings = store.settings().unwrap();
        settings.salutation = "Fixture".into();
        settings.shortcuts.check_and_speak = Some("Control+Alt+O".into());
        store.save_settings(&settings).unwrap();
        let loaded = open(root.path(), Settings::default());
        assert_eq!(loaded.settings().unwrap().salutation, "Fixture");
        let mut settings = loaded.settings().unwrap();
        settings.shortcuts.check_and_speak = None;
        loaded.save_settings(&settings).unwrap();
        assert!(open(root.path(), Settings::default())
            .settings()
            .unwrap()
            .shortcuts
            .check_and_speak
            .is_none());
    }
    #[test]
    fn external_edits_are_not_overwritten_and_security_removal_is_not_resurrected() {
        let root = tempfile::tempdir().unwrap();
        let store = open(root.path(), Settings::default());
        let path = root.path().join("config.toml");
        let external = std::fs::read_to_string(&path).unwrap() + "\n# user edit\n";
        std::fs::write(&path, &external).unwrap();
        assert!(store.save_settings(&Settings::default()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), external);
        store.save_history_hash("").unwrap();
        let reopened = ConfigFiles::open(
            root.path(),
            Settings::default(),
            vec![],
            Some("old-hash".into()),
            Default::default(),
            store.env.clone(),
        )
        .unwrap();
        assert_eq!(reopened.history_hash().unwrap().as_deref(), Some(""));
    }
}
