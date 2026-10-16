// .env is data, never shell code. Keep process overrides separate from file values.
use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::{Arc, Mutex, OnceLock}};
use super::private_files;

static STORE: OnceLock<Arc<EnvStore>> = OnceLock::new();
pub fn install(store: Arc<EnvStore>) -> Result<(), String> { STORE.set(store).map_err(|_| "环境配置已初始化".into()) }
pub fn global() -> Result<&'static Arc<EnvStore>, String> { STORE.get().ok_or_else(|| "环境配置尚未初始化".into()) }

pub struct EnvStore {
    path: PathBuf,
    process: BTreeMap<String, String>,
    active: Mutex<BTreeMap<String, String>>,
    writes: Mutex<()>,
}
pub struct Undo { name: String, before: Option<Vec<u8>>, after: Vec<u8>, active: Option<String> }

fn parse(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut result = BTreeMap::new();
    for entry in dotenvy::from_read_iter(text.trim_start_matches('\u{feff}').as_bytes()) {
        let (key, value) = entry.map_err(|_| ".env 语法无效；内容已隐藏，请检查引号和换行")?;
        result.entry(key).or_insert(value);
    }
    Ok(result)
}

fn encode(value: &str) -> Result<String, String> {
    if value.len() > 32768 || value.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err("凭据过长或含不支持的控制字符".into());
    }
    let mut encoded = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' => encoded.push_str("\\\\"), '"' => encoded.push_str("\\\""),
            '$' => encoded.push_str("\\$"), '\n' => encoded.push_str("\\n"),
            // dotenvy's quoted values preserve literal CR/TAB; it has no \\r escape.
            c => encoded.push(c),
        }
    }
    encoded.push('"'); Ok(encoded)
}

// Find logical assignment records without reformatting unrelated values/comments.
fn records(text: &str) -> Vec<&str> {
    let mut output = vec![]; let mut start = 0; let mut quote = None;
    let mut escaped = false; let mut comment = false; let mut previous_space = true;
    for (index, c) in text.char_indices() {
        if comment {
            if c == '\n' { comment = false; output.push(&text[start..index + 1]); start = index + 1; previous_space = true; }
            continue;
        }
        if escaped { escaped = false; continue; }
        match quote {
            Some('\'') => { if c == '\'' { quote = None; } },
            Some('"') => { if c == '\\' { escaped = true; } else if c == '"' { quote = None; } },
            _ => match c {
                '\\' => escaped = true,
                '\'' | '"' => quote = Some(c),
                '#' if previous_space => comment = true,
                '\n' => { output.push(&text[start..index + 1]); start = index + 1; },
                _ => {},
            },
        }
        previous_space = c.is_whitespace();
    }
    if start < text.len() { output.push(&text[start..]); }
    output
}

fn key(record: &str) -> Option<&str> {
    let line = record.trim_start_matches('\u{feff}').trim_start();
    if line.starts_with('#') { return None; }
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    line.split_once('=').map(|(name, _)| name.trim())
}

fn inline_comment(record: &str) -> Option<&str> {
    let mut quote = None; let mut escaped = false; let mut previous_space = true;
    for (index, c) in record.char_indices() {
        if escaped { escaped = false; continue; }
        match quote {
            Some('\'') => { if c == '\'' { quote = None; } },
            Some('"') => { if c == '\\' { escaped = true; } else if c == '"' { quote = None; } },
            _ => match c { '\\' => escaped = true, '\'' | '"' => quote = Some(c), '#' if previous_space => return Some(record[index..].trim_end_matches(['\r', '\n'])), _ => {} },
        }
        previous_space = c.is_whitespace();
    }
    None
}

fn update(text: &str, name: &str, value: Option<&str>) -> Result<String, String> {
    parse(text)?;
    if !name.starts_with("ORIS_") || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { return Err("受管理变量名无效".into()); }
    let value = value.map(encode).transpose()?;
    let mut output = String::new(); let mut inserted = false;
    for record in records(text) {
        if key(record) != Some(name) { output.push_str(record); continue; }
        if !inserted {
            if let Some(value) = &value {
                output.push_str(&format!("{name}={value}"));
                if let Some(comment) = inline_comment(record) { output.push(' '); output.push_str(comment); }
                output.push('\n');
            } else if let Some(comment) = inline_comment(record) { output.push_str(comment); output.push('\n'); }
            inserted = true;
        } else if let Some(comment) = inline_comment(record) { output.push_str(comment); output.push('\n'); }
    }
    if !inserted {
        if let Some(value) = value {
            if !output.is_empty() && !output.ends_with('\n') { output.push('\n'); }
            output.push_str(&format!("{name}={value}\n"));
        }
    }
    if output.len() > 1024 * 1024 { return Err(".env 超出 1 MiB 限制；未保存".into()); }
    parse(&output)?;
    Ok(output)
}

impl EnvStore {
    pub fn open(root: &Path, process: BTreeMap<String, String>) -> Result<Arc<Self>, String> {
        private_files::directory(root)?;
        let path = root.join(".env");
        let bytes = private_files::read(&path, 1024 * 1024)?.unwrap_or_default();
        let text = std::str::from_utf8(&bytes).map_err(|_| ".env 必须为 UTF-8 文本")?;
        let values = parse(text)?;
        if path.exists() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|_| "无法限制 .env 权限")?;
        }
        Ok(Arc::new(Self { path, process, active: Mutex::new(values), writes: Mutex::new(()) }))
    }
    pub fn get(&self, name: &str) -> Option<String> {
        self.process.get(name).cloned().or_else(|| self.active.lock().ok()?.get(name).cloned())
    }
    pub fn origin(&self, name: &str) -> Option<&'static str> {
        if self.process.contains_key(name) { Some("process_env") }
        else if self.active.lock().ok()?.contains_key(name) { Some("env_file") } else { None }
    }
    pub fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.change(name, Some(value), false).map(|_| ())
    }
    pub fn insert_missing(&self, name: &str, value: &str) -> Result<bool, String> {
        self.change(name, Some(value), true)
    }
    pub fn restore(&self, name: &str, old: Option<&str>) -> Result<(), String> { self.change(name, old, false).map(|_| ()) }
    pub fn file_value(&self, name: &str) -> Option<String> { self.active.lock().ok()?.get(name).cloned() }
    pub fn set_with_undo(&self, name: &str, value: &str) -> Result<Undo, String> {
        self.change_with_undo(name, Some(value))
    }
    pub fn change_with_undo(&self, name: &str, value: Option<&str>) -> Result<Undo, String> {
        let _lock = self.writes.lock().map_err(|_| "环境文件正在保存")?;
        if self.process.contains_key(name) { return Err(format!("{name} 由进程环境覆盖；未修改 .env")); }
        let before = private_files::read(&self.path, 1024 * 1024)?;
        let text = std::str::from_utf8(before.as_deref().unwrap_or_default()).map_err(|_| ".env 必须为 UTF-8")?;
        let after = update(text, name, value)?.into_bytes();
        if parse(std::str::from_utf8(&after).map_err(|_| "环境编码失败")?)?.get(name).map(String::as_str) != value { return Err("环境变量编码校验失败".into()); }
        private_files::write(&self.path, &after, before.as_deref())?;
        let mut values = self.active.lock().map_err(|_| "环境配置不可用")?;
        let active = match value { Some(value) => values.insert(name.into(), value.into()), None => values.remove(name) };
        Ok(Undo { name: name.into(), before, after, active })
    }
    pub fn undo(&self, undo: Undo) -> Result<(), String> {
        let _lock = self.writes.lock().map_err(|_| "环境文件正在保存")?;
        match undo.before {
            Some(before) => private_files::write(&self.path, &before, Some(&undo.after))?,
            None => private_files::remove(&self.path, &undo.after)?,
        }
        let mut active = self.active.lock().map_err(|_| "环境配置不可用")?;
        match undo.active { Some(value) => { active.insert(undo.name, value); }, None => { active.remove(&undo.name); } }
        Ok(())
    }
    fn change(&self, name: &str, value: Option<&str>, missing_only: bool) -> Result<bool, String> {
        let _lock = self.writes.lock().map_err(|_| "环境文件正在保存")?;
        if self.process.contains_key(name) {
            if missing_only { return Ok(false); }
            return Err(format!("{name} 由进程环境覆盖；未修改 .env，请在启动环境中调整"));
        }
        let old = private_files::read(&self.path, 1024 * 1024)?;
        let text = std::str::from_utf8(old.as_deref().unwrap_or_default()).map_err(|_| ".env 必须为 UTF-8 文本")?;
        let values = parse(text)?;
        if missing_only && values.contains_key(name) {
            if let Some(value) = values.get(name) { self.active.lock().map_err(|_| "环境配置不可用")?.insert(name.into(), value.clone()); }
            return Ok(false);
        }
        let next = update(text, name, value)?;
        if parse(&next)?.get(name).map(String::as_str) != value { return Err("环境变量编码校验失败；未保存".into()); }
        private_files::write(&self.path, next.as_bytes(), old.as_deref())?;
        let mut active = self.active.lock().map_err(|_| "环境配置不可用")?;
        match value { Some(value) => { active.insert(name.into(), value.into()); }, None => { active.remove(name); } }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_unrelated_records_and_round_trips_secret_characters() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".env"), "# keep\nOTHER='two\nlines' # intact\nexport ORIS_TEST=old # managed\nORIS_TEST=duplicate\n").unwrap();
        let store = EnvStore::open(dir.path(), BTreeMap::new()).unwrap();
        let value = "sp ace ' quote\" \\ $HOME ${OTHER} `literal`\r\nnext\tend";
        store.set("ORIS_TEST", value).unwrap();
        let text = std::fs::read_to_string(dir.path().join(".env")).unwrap();
        assert!(text.contains("# keep\nOTHER='two\nlines' # intact\n")); assert!(text.contains("# managed"));
        assert_eq!(text.matches("ORIS_TEST=").count(), 1);
        assert_eq!(EnvStore::open(dir.path(), BTreeMap::new()).unwrap().get("ORIS_TEST").as_deref(), Some(value));
    }
    #[test]
    fn process_override_and_existing_file_values_are_never_silently_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let store = EnvStore::open(dir.path(), BTreeMap::from([("ORIS_KEY".into(), "process".into())])).unwrap();
        assert!(store.set("ORIS_KEY", "file").is_err()); assert!(!dir.path().join(".env").exists());
        store.set("ORIS_LOCAL", "current").unwrap(); assert!(!store.insert_missing("ORIS_LOCAL", "legacy").unwrap());
        assert_eq!(store.get("ORIS_LOCAL").as_deref(), Some("current"));
        store.set("ORIS_LOCAL", "").unwrap(); assert!(!store.insert_missing("ORIS_LOCAL", "legacy").unwrap());
    }
    #[test]
    fn malformed_files_fail_without_exposing_or_overwriting_contents() {
        let dir = tempfile::tempdir().unwrap();
        let original = "ORIS_KEY=\"fixture-secret";
        std::fs::write(dir.path().join(".env"), original).unwrap();
        let err = EnvStore::open(dir.path(), BTreeMap::new()).err().unwrap();
        assert!(!err.contains("fixture-secret"));
        assert_eq!(std::fs::read_to_string(dir.path().join(".env")).unwrap(), original);
    }
}
