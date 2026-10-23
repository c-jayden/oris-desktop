// .env is data, never shell code. Keep process overrides separate from file values.
use super::private_files;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

static STORE: OnceLock<Arc<EnvStore>> = OnceLock::new();
pub fn install(store: Arc<EnvStore>) -> Result<(), String> {
    STORE.set(store).map_err(|_| "环境配置已初始化".into())
}
pub fn global() -> Result<&'static Arc<EnvStore>, String> {
    STORE.get().ok_or_else(|| "环境配置尚未初始化".into())
}

pub struct EnvStore {
    path: PathBuf,
    encoding: Encoding,
    process: BTreeMap<String, String>,
    active: Mutex<BTreeMap<String, String>>,
    writes: Mutex<()>,
    pub(crate) leases: Arc<Mutex<BTreeMap<String, usize>>>,
}
// The configuration/DB transaction sees the same value store on both platforms.
// Only its durable encoding differs; rollback always retains original disk bytes.
#[derive(Clone, Copy)]
enum Encoding {
    Plain,
    #[cfg(any(windows, test))]
    Protected {
        seal: fn(&[u8]) -> Result<Vec<u8>, String>,
        open: fn(&[u8]) -> Result<Vec<u8>, String>,
    },
}
impl Encoding {
    fn platform() -> Self {
        #[cfg(windows)]
        {
            Self::Protected {
                seal: crate::platform::windows_credentials::seal_environment,
                open: crate::platform::windows_credentials::open_environment,
            }
        }
        #[cfg(not(windows))]
        {
            Self::Plain
        }
    }
    fn file_name(self) -> &'static str {
        match self {
            Self::Plain => ".env",
            #[cfg(any(windows, test))]
            Self::Protected { .. } => ".env.dpapi",
        }
    }
    fn limit(self) -> u64 {
        match self {
            Self::Plain => 1024 * 1024,
            #[cfg(any(windows, test))]
            Self::Protected { .. } => 2 * 1024 * 1024,
        }
    }
    fn decode(self, bytes: Option<&[u8]>) -> Result<String, String> {
        let Some(bytes) = bytes else {
            return Ok(String::new());
        };
        let clear = match self {
            Self::Plain => bytes.to_vec(),
            #[cfg(any(windows, test))]
            Self::Protected { open, .. } => open(bytes)?,
        };
        if clear.len() > 1024 * 1024 {
            return Err("Environment document exceeds its size bound".into());
        }
        String::from_utf8(clear).map_err(|_| "Environment document must be UTF-8".into())
    }
    fn encode(self, text: &str) -> Result<Vec<u8>, String> {
        if text.len() > 1024 * 1024 {
            return Err("Environment document exceeds its size bound".into());
        }
        let bytes = match self {
            Self::Plain => text.as_bytes().to_vec(),
            #[cfg(any(windows, test))]
            Self::Protected { seal, .. } => seal(text.as_bytes())?,
        };
        if bytes.len() as u64 > self.limit() {
            return Err("Protected environment exceeds its size bound".into());
        }
        Ok(bytes)
    }
}
pub struct CredentialLease {
    counts: Arc<Mutex<BTreeMap<String, usize>>>,
    variable: String,
}
impl Drop for CredentialLease {
    fn drop(&mut self) {
        if let Ok(mut counts) = self.counts.lock() {
            if let Some(count) = counts.get_mut(&self.variable) {
                *count -= 1;
                if *count == 0 {
                    counts.remove(&self.variable);
                }
            }
        }
    }
}
pub struct Undo {
    name: String,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
    active: Option<String>,
}
/// Keep disk publication private to the writer until its database commit.
pub struct Staged<'a> {
    store: &'a EnvStore,
    _guard: std::sync::MutexGuard<'a, ()>,
    undo: Option<Undo>,
    value: Option<String>,
}
impl Staged<'_> {
    pub fn publish(mut self) {
        let undo = self.undo.take().expect("Staged write exists");
        let mut active = self
            .store
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match self.value.take() {
            Some(value) => {
                active.insert(undo.name, value);
            }
            None => {
                active.remove(&undo.name);
            }
        }
    }
    pub fn rollback(mut self) -> Result<(), String> {
        let undo = self.undo.take().expect("Staged write exists");
        restore_disk(self.store, &undo)
    }
}
fn restore_disk(store: &EnvStore, undo: &Undo) -> Result<(), String> {
    match &undo.before {
        Some(before) => private_files::write(&store.path, before, Some(&undo.after)),
        None => private_files::remove(&store.path, &undo.after),
    }
}
impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if let Some(undo) = self.undo.take() {
            if restore_disk(self.store, &undo).is_err() {
                log::error!("STAGED_ENV_ROLLBACK_FAILED; detail=redacted");
            }
        }
    }
}

fn parse(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut result = BTreeMap::new();
    for entry in dotenvy::from_read_iter(text.trim_start_matches('\u{feff}').as_bytes()) {
        let (key, value) = entry.map_err(|_| ".env 语法无效；内容已隐藏，请检查引号和换行")?;
        result.entry(key).or_insert(value);
    }
    Ok(result)
}

fn encode(value: &str) -> Result<String, String> {
    if value.len() > 32768
        || value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("凭据过长或含不支持的控制字符".into());
    }
    let mut encoded = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' => encoded.push_str("\\\\"),
            '"' => encoded.push_str("\\\""),
            '$' => encoded.push_str("\\$"),
            '\n' => encoded.push_str("\\n"),
            // dotenvy's quoted values preserve literal CR/TAB; it has no \\r escape.
            c => encoded.push(c),
        }
    }
    encoded.push('"');
    Ok(encoded)
}

// Find logical assignment records without reformatting unrelated values/comments.
fn records(text: &str) -> Vec<&str> {
    let mut output = vec![];
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    let mut comment = false;
    let mut previous_space = true;
    for (index, c) in text.char_indices() {
        if comment {
            if c == '\n' {
                comment = false;
                output.push(&text[start..index + 1]);
                start = index + 1;
                previous_space = true;
            }
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                }
            }
            Some('"') => {
                if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    quote = None;
                }
            }
            _ => match c {
                '\\' => escaped = true,
                '\'' | '"' => quote = Some(c),
                '#' if previous_space => comment = true,
                '\n' => {
                    output.push(&text[start..index + 1]);
                    start = index + 1;
                }
                _ => {}
            },
        }
        previous_space = c.is_whitespace();
    }
    if start < text.len() {
        output.push(&text[start..]);
    }
    output
}

fn key(record: &str) -> Option<&str> {
    let line = record.trim_start_matches('\u{feff}').trim_start();
    if line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    line.split_once('=').map(|(name, _)| name.trim())
}

fn inline_comment(record: &str) -> Option<&str> {
    let mut quote = None;
    let mut escaped = false;
    let mut previous_space = true;
    for (index, c) in record.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                }
            }
            Some('"') => {
                if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    quote = None;
                }
            }
            _ => match c {
                '\\' => escaped = true,
                '\'' | '"' => quote = Some(c),
                '#' if previous_space => {
                    return Some(record[index..].trim_end_matches(['\r', '\n']))
                }
                _ => {}
            },
        }
        previous_space = c.is_whitespace();
    }
    None
}

fn update(text: &str, name: &str, value: Option<&str>) -> Result<String, String> {
    parse(text)?;
    if !name.starts_with("ORIS_") || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err("受管理变量名无效".into());
    }
    let value = value.map(encode).transpose()?;
    let mut output = String::new();
    let mut inserted = false;
    for record in records(text) {
        if key(record) != Some(name) {
            output.push_str(record);
            continue;
        }
        if !inserted {
            if let Some(value) = &value {
                output.push_str(&format!("{name}={value}"));
                if let Some(comment) = inline_comment(record) {
                    output.push(' ');
                    output.push_str(comment);
                }
                output.push('\n');
            } else if let Some(comment) = inline_comment(record) {
                output.push_str(comment);
                output.push('\n');
            }
            inserted = true;
        } else if let Some(comment) = inline_comment(record) {
            output.push_str(comment);
            output.push('\n');
        }
    }
    if !inserted {
        if let Some(value) = value {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str(&format!("{name}={value}\n"));
        }
    }
    if output.len() > 1024 * 1024 {
        return Err(".env 超出 1 MiB 限制；未保存".into());
    }
    parse(&output)?;
    Ok(output)
}

#[cfg(any(windows, test))]
pub(crate) fn legacy_document(
    text: &str,
    additions: &BTreeMap<String, String>,
) -> Result<(String, BTreeMap<String, String>), String> {
    let mut document = text.to_owned();
    let mut values = parse(text)?;
    for (name, value) in additions {
        if !values.contains_key(name) {
            document = update(&document, name, Some(value))?;
            values.insert(name.clone(), value.clone());
        }
    }
    Ok((document, values))
}

impl EnvStore {
    pub fn open(root: &Path, process: BTreeMap<String, String>) -> Result<Arc<Self>, String> {
        Self::open_encoded(root, process, Encoding::platform())
    }
    fn open_encoded(
        root: &Path,
        process: BTreeMap<String, String>,
        encoding: Encoding,
    ) -> Result<Arc<Self>, String> {
        private_files::directory(root)?;
        #[cfg(windows)]
        if !root.join(".env.dpapi").exists() && std::fs::symlink_metadata(root.join(".env")).is_ok()
        {
            return Err("Legacy plaintext environment requires an explicit Windows migration; nothing imported".into());
        }
        let path = root.join(encoding.file_name());
        let bytes = private_files::read(&path, encoding.limit())?;
        let text = encoding.decode(bytes.as_deref())?;
        let values = parse(&text)?;
        #[cfg(unix)]
        if path.exists() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(|_| "无法限制 .env 权限")?;
        }
        Ok(Arc::new(Self {
            path,
            encoding,
            process,
            active: Mutex::new(values),
            writes: Mutex::new(()),
            leases: Default::default(),
        }))
    }
    #[cfg(any(windows, test))]
    pub fn data_path(&self) -> &Path {
        &self.path
    }
    #[cfg(test)]
    pub(crate) fn fixture_write(root: &Path, text: &str) {
        let encoding = Encoding::platform();
        private_files::directory(root).unwrap();
        private_files::put(
            &root.join(encoding.file_name()),
            &encoding.encode(text).unwrap(),
        )
        .unwrap();
    }
    #[cfg(test)]
    pub(crate) fn fixture_text(root: &Path) -> String {
        let encoding = Encoding::platform();
        encoding
            .decode(
                private_files::read(&root.join(encoding.file_name()), encoding.limit())
                    .unwrap()
                    .as_deref(),
            )
            .unwrap()
    }
    #[cfg(test)]
    pub(crate) fn fixture_protected(root: &Path) -> Arc<Self> {
        Self::open_encoded(
            root,
            Default::default(),
            Encoding::Protected {
                seal: fixture_seal,
                open: fixture_open,
            },
        )
        .unwrap()
    }
    pub fn lease(&self, variable: &str) -> Result<CredentialLease, String> {
        let mut counts = self
            .leases
            .lock()
            .map_err(|_| "Credential usage state unavailable")?;
        *counts.entry(variable.to_owned()).or_default() += 1;
        Ok(CredentialLease {
            counts: self.leases.clone(),
            variable: variable.into(),
        })
    }
    pub fn get(&self, name: &str) -> Option<String> {
        self.process
            .get(name)
            .cloned()
            .or_else(|| self.active.lock().ok()?.get(name).cloned())
    }
    pub fn entry(&self, name: &str) -> (Option<String>, Option<&'static str>) {
        if let Some(value) = self.process.get(name) {
            return (Some(value.clone()), Some("process_env"));
        }
        let values = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let value = values.get(name).cloned();
        let origin = value.as_ref().map(|_| "env_file");
        (value, origin)
    }
    pub fn origin(&self, name: &str) -> Option<&'static str> {
        if self.process.contains_key(name) {
            Some("process_env")
        } else if self.active.lock().ok()?.contains_key(name) {
            Some("env_file")
        } else {
            None
        }
    }
    pub fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.change(name, Some(value), false).map(|_| ())
    }
    pub fn insert_missing(&self, name: &str, value: &str) -> Result<bool, String> {
        self.change(name, Some(value), true)
    }
    pub fn set_with_undo(&self, name: &str, value: &str) -> Result<Undo, String> {
        self.change_with_undo(name, Some(value))
    }
    pub fn change_with_undo(&self, name: &str, value: Option<&str>) -> Result<Undo, String> {
        self.compare_change_with_undo(name, None, value)
    }
    pub fn stage_change(
        &self,
        name: &str,
        expected: Option<&str>,
        value: Option<&str>,
    ) -> Result<Staged<'_>, String> {
        let guard = self.writes.lock().map_err(|_| "环境文件正在保存")?;
        if self.process.contains_key(name) {
            return Err("Credential is controlled by the launch environment".into());
        }
        let active = self
            .active
            .lock()
            .map_err(|_| "环境配置不可用")?
            .get(name)
            .cloned();
        if active.as_deref() != expected {
            return Err("CONFIGURATION_CONFLICT: Credential changed before saving".into());
        }
        let before = private_files::read(&self.path, self.encoding.limit())?;
        let text = self.encoding.decode(before.as_deref())?;
        if parse(&text)?.get(name).map(String::as_str) != active.as_deref() {
            return Err(
                "CONFIGURATION_FILE_CHANGED: Restart the Service and reload before saving".into(),
            );
        }
        let next = update(&text, name, value)?;
        if parse(&next)?.get(name).map(String::as_str) != value {
            return Err("环境变量编码校验失败；未保存".into());
        }
        let after = self.encoding.encode(&next)?;
        private_files::write(&self.path, &after, before.as_deref())?;
        Ok(Staged {
            store: self,
            _guard: guard,
            undo: Some(Undo {
                name: name.into(),
                before,
                after,
                active,
            }),
            value: value.map(str::to_owned),
        })
    }
    pub fn compare_change_with_undo(
        &self,
        name: &str,
        expected: Option<Option<&str>>,
        value: Option<&str>,
    ) -> Result<Undo, String> {
        let _lock = self.writes.lock().map_err(|_| "环境文件正在保存")?;
        if self.process.contains_key(name) {
            return Err(format!("{name} 由进程环境覆盖；未修改 .env"));
        }
        let before = private_files::read(&self.path, self.encoding.limit())?;
        let text = self.encoding.decode(before.as_deref())?;
        let active = self
            .active
            .lock()
            .map_err(|_| "环境配置不可用")?
            .get(name)
            .cloned();
        if expected.is_some_and(|expected| expected != active.as_deref()) {
            return Err("CONFIGURATION_CONFLICT: Credential changed before saving".into());
        }
        if parse(&text)?.get(name).map(String::as_str) != active.as_deref() {
            return Err("CONFIGURATION_FILE_CHANGED: Restart the Service and reload the edited configuration".into());
        }
        let next = update(&text, name, value)?;
        if parse(&next)?.get(name).map(String::as_str) != value {
            return Err("环境变量编码校验失败".into());
        }
        let after = self.encoding.encode(&next)?;
        private_files::write(&self.path, &after, before.as_deref())?;
        let mut values = self.active.lock().map_err(|_| "环境配置不可用")?;
        let active = match value {
            Some(value) => values.insert(name.into(), value.into()),
            None => values.remove(name),
        };
        Ok(Undo {
            name: name.into(),
            before,
            after,
            active,
        })
    }
    pub fn undo(&self, undo: Undo) -> Result<(), String> {
        let _lock = self.writes.lock().map_err(|_| "环境文件正在保存")?;
        match undo.before {
            Some(before) => private_files::write(&self.path, &before, Some(&undo.after))?,
            None => private_files::remove(&self.path, &undo.after)?,
        }
        let mut active = self.active.lock().map_err(|_| "环境配置不可用")?;
        match undo.active {
            Some(value) => {
                active.insert(undo.name, value);
            }
            None => {
                active.remove(&undo.name);
            }
        }
        Ok(())
    }
    fn change(&self, name: &str, value: Option<&str>, missing_only: bool) -> Result<bool, String> {
        let _lock = self.writes.lock().map_err(|_| "环境文件正在保存")?;
        if self.process.contains_key(name) {
            if missing_only {
                return Ok(false);
            }
            return Err(format!(
                "{name} 由进程环境覆盖；未修改 .env，请在启动环境中调整"
            ));
        }
        let old = private_files::read(&self.path, self.encoding.limit())?;
        let text = self.encoding.decode(old.as_deref())?;
        let values = parse(&text)?;
        if missing_only && values.contains_key(name) {
            if let Some(value) = values.get(name) {
                self.active
                    .lock()
                    .map_err(|_| "环境配置不可用")?
                    .insert(name.into(), value.clone());
            }
            return Ok(false);
        }
        let next = update(&text, name, value)?;
        if parse(&next)?.get(name).map(String::as_str) != value {
            return Err("环境变量编码校验失败；未保存".into());
        }
        private_files::write(&self.path, &self.encoding.encode(&next)?, old.as_deref())?;
        let mut active = self.active.lock().map_err(|_| "环境配置不可用")?;
        match value {
            Some(value) => {
                active.insert(name.into(), value.into());
            }
            None => {
                active.remove(name);
            }
        }
        Ok(true)
    }
}

// This reversible fixture verifies ciphertext transaction mechanics only. It is
// intentionally not a DPAPI implementation or security proof.
#[cfg(test)]
fn fixture_seal(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut result = b"fixture-encoding-v1:".to_vec();
    result.extend(bytes.iter().map(|byte| byte ^ 0xA5));
    Ok(result)
}
#[cfg(test)]
fn fixture_open(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let value = bytes
        .strip_prefix(b"fixture-encoding-v1:")
        .ok_or("Invalid fixture ciphertext")?;
    Ok(value.iter().map(|byte| byte ^ 0xA5).collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protected_store_keeps_uncommitted_values_private_and_restores_exact_disk_bytes() {
        let root = tempfile::tempdir().unwrap();
        let store = EnvStore::fixture_protected(root.path());
        store.set("ORIS_TEST", "fixture secret").unwrap();
        let first = std::fs::read(store.data_path()).unwrap();
        assert!(!first.windows(14).any(|value| value == b"fixture secret"));
        assert!(!root.path().join(".env").exists());
        let staged = store
            .stage_change("ORIS_TEST", Some("fixture secret"), Some("uncommitted"))
            .unwrap();
        assert_eq!(store.get("ORIS_TEST").as_deref(), Some("fixture secret"));
        staged.rollback().unwrap();
        assert_eq!(std::fs::read(store.data_path()).unwrap(), first);
        {
            let _staged = store
                .stage_change("ORIS_TEST", Some("fixture secret"), None)
                .unwrap();
        }
        assert_eq!(std::fs::read(store.data_path()).unwrap(), first);
        store
            .stage_change("ORIS_TEST", Some("fixture secret"), None)
            .unwrap()
            .publish();
        assert!(store.get("ORIS_TEST").is_none());
        assert!(!std::fs::read(store.data_path()).unwrap().is_empty());
        std::fs::write(store.data_path(), b"broken ciphertext").unwrap();
        assert!(store.set("ORIS_TEST", "new").is_err());
        assert_eq!(
            std::fs::read(store.data_path()).unwrap(),
            b"broken ciphertext"
        );
    }
    #[test]
    fn staged_values_are_not_visible_until_publish_and_rollback_keeps_the_active_value() {
        let root = tempfile::tempdir().unwrap();
        let store = EnvStore::open(root.path(), BTreeMap::new()).unwrap();
        store.set("ORIS_TEST", "original").unwrap();
        let before = std::fs::read(store.data_path()).unwrap();
        let staged = store
            .stage_change("ORIS_TEST", Some("original"), Some("new $ literal ' key"))
            .unwrap();
        assert_eq!(store.get("ORIS_TEST").as_deref(), Some("original"));
        staged.rollback().unwrap();
        assert_eq!(std::fs::read(store.data_path()).unwrap(), before);
        let staged = store
            .stage_change("ORIS_TEST", Some("original"), Some("new $ literal ' key"))
            .unwrap();
        staged.publish();
        assert_eq!(
            store.get("ORIS_TEST").as_deref(),
            Some("new $ literal ' key")
        );
        assert!(store
            .stage_change("ORIS_TEST", Some("original"), Some("stale"))
            .err()
            .unwrap()
            .starts_with("CONFIGURATION_CONFLICT"));
        EnvStore::fixture_write(root.path(), "ORIS_TEST=external\n");
        assert!(store
            .stage_change("ORIS_TEST", Some("new $ literal ' key"), Some("stale"))
            .err()
            .unwrap()
            .starts_with("CONFIGURATION_FILE_CHANGED"));
        assert_eq!(EnvStore::fixture_text(root.path()), "ORIS_TEST=external\n");
    }
    #[test]
    fn preserves_unrelated_records_and_round_trips_secret_characters() {
        let dir = tempfile::tempdir().unwrap();
        EnvStore::fixture_write(dir.path(), "# keep\nOTHER='two\nlines' # intact\nexport ORIS_TEST=old # managed\nORIS_TEST=duplicate\n");
        let store = EnvStore::open(dir.path(), BTreeMap::new()).unwrap();
        let value = "sp ace ' quote\" \\ $HOME ${OTHER} `literal`\r\nnext\tend";
        store.set("ORIS_TEST", value).unwrap();
        let text = EnvStore::fixture_text(dir.path());
        assert!(text.contains("# keep\nOTHER='two\nlines' # intact\n"));
        assert!(text.contains("# managed"));
        assert_eq!(text.matches("ORIS_TEST=").count(), 1);
        assert_eq!(
            EnvStore::open(dir.path(), BTreeMap::new())
                .unwrap()
                .get("ORIS_TEST")
                .as_deref(),
            Some(value)
        );
    }
    #[test]
    fn process_override_and_existing_file_values_are_never_silently_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let store = EnvStore::open(
            dir.path(),
            BTreeMap::from([("ORIS_KEY".into(), "process".into())]),
        )
        .unwrap();
        assert!(store.set("ORIS_KEY", "file").is_err());
        assert!(!store.data_path().exists());
        store.set("ORIS_LOCAL", "current").unwrap();
        assert!(!store.insert_missing("ORIS_LOCAL", "legacy").unwrap());
        assert_eq!(store.get("ORIS_LOCAL").as_deref(), Some("current"));
        store.set("ORIS_LOCAL", "").unwrap();
        assert!(!store.insert_missing("ORIS_LOCAL", "legacy").unwrap());
    }
    #[test]
    fn malformed_files_fail_without_exposing_or_overwriting_contents() {
        let dir = tempfile::tempdir().unwrap();
        let original = "ORIS_KEY=\"fixture-secret";
        EnvStore::fixture_write(dir.path(), original);
        let err = EnvStore::open(dir.path(), BTreeMap::new()).err().unwrap();
        assert!(!err.contains("fixture-secret"));
        assert_eq!(EnvStore::fixture_text(dir.path()), original);
    }
}
