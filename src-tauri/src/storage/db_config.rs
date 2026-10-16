use super::*;
use crate::storage::{config_file::{self, ConfigFiles}, env_file::EnvStore};
use std::sync::Arc;

fn remove_source(tx: &rusqlite::Transaction<'_>, id: &str) -> Result<(), String> {
    tx.execute("DELETE FROM sources WHERE id=?1", [id]).map_err(error)?;
    let rows = {
        let mut query = tx.prepare("SELECT data FROM jobs WHERE source_id=?1 AND status NOT IN ('completed','cancelled','skipped','expired')").map_err(error)?;
        let rows = query.query_map([id], |row| row.get::<_, String>(0)).map_err(error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(error)?
    };
    for raw in rows {
        let mut job: Job = decode(raw)?; job.status = "cancelled".into(); job.wait_reason = Some("来源已删除".into()); job.updated_at = now_ms(); write_job(tx, &job)?;
    }
    briefings::invalidate_source(tx, id)
}

impl Database {
    pub async fn with_files(mut self, root: &Path, env: Arc<EnvStore>) -> Result<Self, String> {
        let settings = self.settings().await?; let sources = self.sources().await?;
        let hash = self.meta("history_password_hash").await?;
        let hashes = self.call(|conn| {
            let mut query = conn.prepare("SELECT id, token_hash FROM sources WHERE token_hash IS NOT NULL").map_err(error)?;
            let rows = query.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).map_err(error)?;
            rows.collect::<Result<std::collections::BTreeMap<_, _>, _>>().map_err(error)
        }).await?;
        let files = ConfigFiles::open(root, settings, sources, hash, hashes, env)?;
        self.files = Some(files.clone());
        self.call(move |conn| {
            let sources = files.sources()?;
            let saved_hashes = files.token_hashes()?;
            let tx = conn.transaction().map_err(error)?;
            let existing: Vec<String> = {
                let mut query = tx.prepare("SELECT id FROM sources").map_err(error)?;
                let rows = query.query_map([], |row| row.get(0)).map_err(error)?;
                rows.collect::<Result<_, _>>().map_err(error)?
            };
            for id in existing {
                if id != "local-ui" && !sources.iter().any(|s| s.id == id) { remove_source(&tx, &id)?; }
            }
            for source in sources {
                let variable = source.config.get("token_env").and_then(serde_json::Value::as_str);
                let reference = source.config.get("token_mode").and_then(serde_json::Value::as_str) == Some("reference");
                let hash = match variable.and_then(|key| files.env.get(key)) {
                    Some(token) if !token.trim().is_empty() => Some(token_hash(&token)),
                    Some(_) => None,
                    None if reference => None,
                    None => saved_hashes.get(&source.id).cloned(),
                };
                tx.execute("INSERT INTO sources(id,token_hash,data) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET token_hash=excluded.token_hash,data=excluded.data", params![source.id, hash, encode(&source)?]).map_err(error)?;
                if !source.enabled { briefings::invalidate_source(&tx, &source.id)?; }
            }
            tx.commit().map_err(error)
        }).await?;
        Ok(self)
    }

    pub(super) async fn save_file_source(&self, source: &Source, token: Option<&str>) -> Result<(), String> {
        let files = self.files.clone().ok_or("文件配置未启用")?;
        let mut source = source.clone(); source.sensitivity = "normal".into();
        config_file::normalize_sources(std::slice::from_mut(&mut source));
        let token = token.map(str::to_owned);
        let external_token = source.config.get("token_mode").and_then(serde_json::Value::as_str) == Some("reference");
        if external_token && token.is_some() {
            let key = source.config.get("token_env").and_then(serde_json::Value::as_str).ok_or("令牌引用缺失")?;
            if files.env.get(key).as_deref() != token.as_deref() { return Err("令牌由环境引用提供；未覆盖".into()); }
        }
        if token.is_some() && !external_token {
            if source.config.get("token_env").and_then(serde_json::Value::as_str).is_some_and(|key| files.env.origin(key) == Some("process_env")) {
                return Err("该来源令牌由进程环境覆盖；未重新生成".into());
            }
            source.config["token_env"] = serde_json::json!(config_file::token_variable(&source.id));
        }
        self.call(move |conn| {
            let checkpoint = files.checkpoint()?;
            let tx = conn.transaction().map_err(error)?;
            let hash = token.as_deref().map(token_hash);
            tx.execute("INSERT INTO sources(id,token_hash,data) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET token_hash=COALESCE(excluded.token_hash,sources.token_hash),data=excluded.data", params![source.id, hash, encode(&source)?]).map_err(error)?;
            if !source.enabled { briefings::invalidate_source(&tx, &source.id)?; }
            let undo = match token {
                Some(token) if !external_token => Some(files.env.set_with_undo(&config_file::token_variable(&source.id), &token)?),
                _ => None,
            };
            if let Err(error) = files.save_source(&source) {
                if let Some(undo) = undo { if files.env.undo(undo).is_err() { files.block(); } }
                return Err(error);
            }
            let security_undo = if let Some(hash) = hash.as_ref().filter(|_| !external_token) {
                match files.save_token_hash(&source.id, hash) {
                    Ok(old) => Some(old),
                    Err(error) => {
                        if files.restore(checkpoint).is_err() { files.block(); }
                        if let Some(undo) = undo { if files.env.undo(undo).is_err() { files.block(); } }
                        return Err(error);
                    }
                }
            } else { None };
            if let Err(error) = tx.commit().map_err(error) {
                if files.restore(checkpoint).is_err() { files.block(); }
                if let Some(undo) = undo { if files.env.undo(undo).is_err() { files.block(); } }
                if let Some(old) = security_undo { if files.restore_security(old).is_err() { files.block(); } }
                return Err(error);
            }
            Ok(())
        }).await
    }

    pub(super) async fn delete_file_source(&self, id: &str) -> Result<(), String> {
        let files = self.files.clone().ok_or("文件配置未启用")?; let id = id.to_owned();
        self.call(move |conn| {
            let checkpoint = files.checkpoint()?;
            let tx = conn.transaction().map_err(error)?; remove_source(&tx, &id)?;
            files.delete_source(&id)?;
            if let Err(error) = tx.commit().map_err(error) {
                if files.restore(checkpoint).is_err() { files.block(); }
                return Err(error);
            }
            Ok(())
        }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn file_settings_and_sources_rebuild_indexes_without_rotating_legacy_tokens() {
        let root = tempfile::tempdir().unwrap(); let path = root.path().join("oris.sqlite");
        let db = Database::open(&path).unwrap();
        let source = Source { id: "fixture".into(), name: "Fixture".into(), kind: "webhook".into(), enabled: true, sensitivity: "normal".into(), summary_enabled: false, token_hint: None, config: serde_json::json!({}), created_at: 1 };
        db.save_source(&source, Some("legacy-fixture-token")).await.unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = db.with_files(root.path(), env.clone()).await.unwrap();
        assert!(db.authenticate("legacy-fixture-token").await.unwrap().is_some());
        let mut settings = db.settings().await.unwrap(); settings.salutation = "File settings".into();
        db.save_settings(&settings).await.unwrap();
        db.save_source(&source, Some("new-fixture-token")).await.unwrap();
        assert_eq!(env.get("ORIS_SOURCE_FIXTURE_TOKEN").as_deref(), Some("new-fixture-token"));
        let reloaded = Database::open(&path).unwrap().with_files(root.path(), EnvStore::open(root.path(), Default::default()).unwrap()).await.unwrap();
        assert_eq!(reloaded.settings().await.unwrap().salutation, "File settings");
        assert!(reloaded.authenticate("new-fixture-token").await.unwrap().is_some());
        assert!(reloaded.authenticate("legacy-fixture-token").await.unwrap().is_none());
        assert!(root.path().join("security.json").exists());
        db.set_meta("history_password_hash", "fixture-protection-hash").await.unwrap();
        let rebuilt = Database::open(&root.path().join("rebuilt.sqlite")).unwrap().with_files(root.path(), EnvStore::open(root.path(), Default::default()).unwrap()).await.unwrap();
        assert!(rebuilt.authenticate("new-fixture-token").await.unwrap().is_some());
        assert_eq!(rebuilt.meta("history_password_hash").await.unwrap().as_deref(), Some("fixture-protection-hash"));
        assert_eq!(rebuilt.settings().await.unwrap().salutation, "File settings");
        env.set("ORIS_SOURCE_FIXTURE_TOKEN", "").unwrap();
        let cleared = Database::open(&root.path().join("cleared.sqlite")).unwrap().with_files(root.path(), EnvStore::open(root.path(), Default::default()).unwrap()).await.unwrap();
        assert!(cleared.authenticate("new-fixture-token").await.unwrap().is_none());
        assert!(cleared.authenticate("").await.unwrap().is_none());
    }
    #[tokio::test]
    async fn rejected_external_config_change_keeps_previous_token_and_source() {
        let root = tempfile::tempdir().unwrap(); let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("oris.sqlite")).unwrap().with_files(root.path(), env.clone()).await.unwrap();
        let source = Source { id: "fixture".into(), name: "Fixture".into(), kind: "webhook".into(), enabled: true, sensitivity: "normal".into(), summary_enabled: false, token_hint: None, config: serde_json::json!({}), created_at: 1 };
        db.save_source(&source, Some("old-fixture-token")).await.unwrap();
        let path = root.path().join("config.toml");
        let changed = std::fs::read_to_string(&path).unwrap() + "\n# external edit\n"; std::fs::write(&path, &changed).unwrap();
        assert!(db.save_source(&source, Some("replacement-fixture-token")).await.is_err());
        assert!(db.authenticate("old-fixture-token").await.unwrap().is_some());
        assert_eq!(env.get("ORIS_SOURCE_FIXTURE_TOKEN").as_deref(), Some("old-fixture-token"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
    }
}
