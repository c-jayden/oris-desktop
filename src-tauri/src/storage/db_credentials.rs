//! Managed provider values stay in the private environment store. SQLite keeps
//! only a private-key fingerprint and a monotonic draft revision.
use super::*;
use crate::storage::config_file::ConfigFiles;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, serde::Deserialize)]
pub struct Status {
    pub configured: bool,
    pub origin: String,
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_revision: Option<u64>,
    #[serde(skip)]
    pub mail_changed: bool,
}
fn variable(name: &str) -> Result<String, String> {
    if !crate::storage::secrets::is_minimax_origin_slot(name)
        && !matches!(
            name,
            "minimax"
                | "minimax_cn"
                | "minimax_global"
                | "minimax_custom"
                | "tts_openai"
                | "summary"
                | "summary_fallback"
                | "calendar_ics"
        )
    {
        return Err("Unknown provider credential".into());
    }
    crate::storage::secrets::environment_name(name).ok_or("Unknown provider credential".into())
}
fn stamp(
    c: &Connection,
    files: &ConfigFiles,
    name: &str,
    value: Option<&str>,
    origin: Option<&str>,
) -> Result<Status, String> {
    let fingerprint = operations::fingerprint(
        "credential.v1",
        &serde_json::json!([files.revision_key, origin, value]),
    );
    let previous = revisions::current(c, "credential", name)?;
    let revision = revisions::reconcile(c, "credential", name, &fingerprint)?;
    if revision != previous {
        refresh_source_bindings(c, &variable(name)?, value)?;
    }
    let configured = value.is_some_and(|value| !value.trim().is_empty());
    let origin = if origin == Some("process_env") {
        "process_env"
    } else if configured {
        "env_file"
    } else {
        "missing"
    };
    Ok(Status {
        configured,
        origin: origin.into(),
        revision,
        settings_revision: None,
        mail_changed: false,
    })
}
fn state(
    c: &Connection,
    files: &ConfigFiles,
    name: &str,
) -> Result<(Status, Option<String>), String> {
    let (value, origin) = files.env.entry(&variable(name)?);
    Ok((stamp(c, files, name, value.as_deref(), origin)?, value))
}
pub(super) fn refresh_source_bindings(
    c: &Connection,
    variable: &str,
    value: Option<&str>,
) -> Result<(), String> {
    let mut query=c.prepare("SELECT data FROM sources WHERE json_extract(data,'$.kind')='webhook' AND json_extract(data,'$.config.token_env')=?1").map_err(error)?;
    let sources = query
        .query_map([variable], |row| row.get::<_, String>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(query);
    let token = value.filter(|value| !value.trim().is_empty());
    let hash = token.map(token_hash);
    for raw in sources {
        let mut source: Source = decode(raw)?;
        if value.is_none() && source.config["token_mode"] != "reference" {
            continue;
        }
        source.token_hint = token.as_ref().map(|value| {
            value
                .chars()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect()
        });
        revisions::source(c, &mut source, Some(hash.as_deref().unwrap_or("")), None)?;
        c.execute(
            "UPDATE sources SET data=?2,token_hash=?3 WHERE id=?1",
            params![source.id, encode(&source)?, hash],
        )
        .map_err(error)?;
    }
    Ok(())
}

fn migrate_minimax_candidate(
    conn: &Connection,
    files: &ConfigFiles,
    speech: &SpeechSettings,
    alias: &str,
    key: &str,
) -> Result<(), String> {
    let Some(url) = speech.minimax_url_for_slot(alias) else {
        return Ok(());
    };
    let Ok(slot) = crate::storage::secrets::minimax_origin_slot(url) else {
        return Ok(());
    };
    let dest = variable(&slot)?;
    if files.env.file_value(&dest).is_some() {
        return Ok(());
    }
    if matches!(alias, "minimax" | "minimax_custom") {
        let mut candidate = speech.clone();
        candidate.provider = "minimax".into();
        candidate.base_url = url.to_owned();
        let signature = crate::storage::secrets::voice_test_signature_with_secret(&candidate, key);
        let legacy_signature = token_hash(&format!("{}:{key}", encode(&candidate)?));
        let v1 =
            crate::storage::secrets::legacy_minimax_voice_test_signature(&candidate, key, false);
        let v1_with_original =
            crate::storage::secrets::legacy_minimax_voice_test_signature(&candidate, key, true);
        let verified: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM meta
             WHERE (key=?1 AND value IN (?2,?4)) OR
             (key IN ('voice_test_signature','candidate_voice_test') AND value IN (?2,?3,?4,?5)))",
                params![
                    format!("voice_site_test:{alias}"),
                    signature,
                    legacy_signature,
                    v1,
                    v1_with_original
                ],
                |r| r.get(0),
            )
            .map_err(error)?;
        if !verified {
            return Ok(());
        }
    }
    files.env.stage_change(&dest, None, Some(key))?.publish();
    Ok(())
}

impl Database {
    pub fn minimax_secret(&self, url: &str) -> Result<Option<String>, String> {
        let files = self
            .files
            .as_ref()
            .ok_or("Managed provider storage unavailable")?;
        Ok(files
            .env
            .minimax_entry(url)?
            .0
            .filter(|key| !key.trim().is_empty()))
    }

    pub async fn minimax_credential_status(&self, url: &str) -> Result<serde_json::Value, String> {
        let files = self
            .files
            .clone()
            .ok_or("Managed provider storage unavailable")?;
        let slot = crate::storage::secrets::minimax_origin_slot(url)?;
        let url = url.to_owned();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let (value, origin) = files.env.minimax_entry(&url)?;
            let status = stamp(&tx, &files, &slot, value.as_deref(), origin)?;
            tx.commit().map_err(error)?;
            let mut result = serde_json::to_value(status).map_err(error)?;
            result["destination_origin"] = crate::storage::secrets::minimax_origin(&url)?.into();
            Ok(result)
        })
        .await
    }

    pub async fn write_minimax_credential(
        &self,
        url: &str,
        value: Option<String>,
        expected: Option<u64>,
    ) -> Result<Status, String> {
        let files = self
            .files
            .as_ref()
            .ok_or("Managed provider storage unavailable")?;
        if files.env.minimax_entry(url)?.1 == Some("process_env") {
            return Err("Credential is controlled by the launch environment".into());
        }
        let slot = crate::storage::secrets::minimax_origin_slot(url)?;
        self.write_provider_with_settings(&slot, value, expected, None, None)
            .await
    }

    pub async fn migrate_minimax_credentials(&self, speech: &SpeechSettings) -> Result<(), String> {
        let files = self
            .files
            .clone()
            .ok_or("Managed provider storage unavailable")?;
        let speech = speech.clone();
        self.call(move |conn| {
            let mut effective = files.settings()?;
            effective.speech = speech.clone();
            crate::storage::config::apply_environment_from(&mut effective, &|key| {
                files.env.file_value(key)
            });
            // Preserve the previously active account if multiple legacy aliases refer to one origin.
            let aliases = [
                effective.speech.credential(),
                speech.credential(),
                "minimax",
                "minimax_custom",
                "minimax_cn",
                "minimax_global",
            ];
            for alias in aliases {
                let Some(key) = files
                    .env
                    .file_value(&variable(alias)?)
                    .filter(|v| !v.trim().is_empty())
                else {
                    continue;
                };
                migrate_minimax_candidate(conn, &files, &effective.speech, alias, &key)?;
                migrate_minimax_candidate(conn, &files, &speech, alias, &key)?;
            }
            Ok(())
        })
        .await
    }

    pub async fn refresh_credential_bindings(&self) -> Result<bool, String> {
        let files = self
            .files
            .clone()
            .ok_or("Managed credential storage unavailable")?;
        let guard = files.clone();
        let operation = crate::app::context::operation_id();
        let result=self.call(move|conn|{
            let tx=conn.transaction().map_err(error)?;
            let mut query=tx.prepare("SELECT DISTINCT json_extract(data,'$.config.token_env') FROM sources WHERE json_extract(data,'$.kind')='webhook' AND json_extract(data,'$.config.token_env') IS NOT NULL").map_err(error)?;
            let variables=query.query_map([],|row|row.get::<_,String>(0)).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;drop(query);
            for variable in variables{
                refresh_source_bindings(&tx,&variable,files.env.get(&variable).as_deref())?;
                tx.execute("INSERT OR IGNORE INTO operation_resources(operation_id,kind,resource_id,relation) SELECT ?1,'source',id,'affected' FROM sources WHERE json_extract(data,'$.kind')='webhook' AND json_extract(data,'$.config.token_env')=?2 AND ?1 IS NOT NULL",params![operation,variable]).map_err(error)?;
            }
            let mail_changed=mail_credentials::refresh(&tx,&files,None,None)?;tx.commit().map_err(error)?;Ok(mail_changed)
        }).await;
        if result.is_err() {
            guard.block();
        }
        result
    }
    pub async fn provider_status(&self) -> Result<serde_json::Value, String> {
        let files = self
            .files
            .clone()
            .ok_or("Managed provider storage unavailable")?;
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let mail_changed = mail_credentials::refresh(&tx, &files, None, None)?;
            let mut result = serde_json::Map::new();
            result.insert("_mail_changed".into(), serde_json::json!(mail_changed));
            for name in [
                "minimax",
                "minimax_cn",
                "minimax_global",
                "minimax_custom",
                "tts_openai",
                "summary",
                "summary_fallback",
                "calendar_ics",
            ] {
                result.insert(
                    name.into(),
                    serde_json::to_value(state(&tx, &files, name)?.0).map_err(error)?,
                );
            }
            tx.commit().map_err(error)?;
            Ok(result.into())
        })
        .await
    }
    #[cfg(test)]
    pub async fn write_provider(
        &self,
        name: &str,
        value: Option<String>,
        expected: Option<u64>,
    ) -> Result<Status, String> {
        self.write_provider_with_settings(name, value, expected, None, None)
            .await
    }

    /// Atomically commit a provider credential (plus its crash-safe companion origin inside the
    /// same `.env`/`.env.dpapi` rename) and optional updated `Settings` in one SQLite transaction
    /// + staged file checkpoint, rolling back both `.env`/DPAPI and `config.toml` on any failure.
    pub async fn write_provider_with_settings(
        &self,
        name: &str,
        value: Option<String>,
        expected: Option<u64>,
        next_settings: Option<Settings>,
        bound_origin: Option<Option<String>>,
    ) -> Result<Status, String> {
        let variable = variable(name)?;
        let origin_variable = crate::storage::secrets::origin_environment_name(name);
        let name = name.to_owned();
        let files: Arc<ConfigFiles> = self
            .files
            .clone()
            .ok_or("Managed provider storage unavailable")?;
        if value
            .as_ref()
            .is_some_and(|value| value.len() > 32768 || value.chars().any(char::is_control))
        {
            return Err("Invalid provider credential; contents hidden".into());
        }
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let (mut current, old) = state(&tx, &files, &name)?;
            revisions::check(&tx, "credential", &name, expected)?;
            if current.origin == "process_env" {
                return Err("Credential is controlled by the launch environment".into());
            }
            if value.as_ref().is_some_and(|value| value.trim().is_empty()) {
                current.settings_revision = Some(super::settings_store::revision(&tx)?);
                tx.commit().map_err(error)?;
                return Ok(current);
            }
            let companion = match (origin_variable, bound_origin.as_ref()) {
                (Some(origin_var), Some(origin_val)) => Some((origin_var, origin_val.as_deref())),
                _ => None,
            };
            let staged = files.env.stage_change_with_companion(
                &variable,
                old.as_deref(),
                Some(value.as_deref().unwrap_or("")),
                companion,
            )?;
            let settings_checkpoint = if next_settings.is_some() {
                Some(files.checkpoint()?)
            } else {
                None
            };
            let changed = (|| {
                let mut result = stamp(
                    &tx,
                    &files,
                    &name,
                    Some(value.as_deref().unwrap_or("")),
                    Some("env_file"),
                )?;
                result.mail_changed = mail_credentials::refresh(
                    &tx,
                    &files,
                    None,
                    Some((&variable, Some(value.as_deref().unwrap_or("")))),
                )?;
                if let Some(updated_settings) = next_settings.as_ref() {
                    let next_rev = super::settings_store::revision(&tx)?
                        .checked_add(1)
                        .ok_or("Settings revision exhausted")?;
                    tx.execute(
                        "INSERT INTO meta VALUES('settings_revision',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                        [next_rev.to_string()],
                    )
                    .map_err(error)?;
                    let signature = super::settings_store::fingerprint(updated_settings, &|key| {
                        files.env.get(key)
                    })?;
                    super::settings_store::store_fingerprint(&tx, &signature)?;
                    files.save_settings_intent(updated_settings, false)?;
                    result.settings_revision = Some(next_rev);
                } else {
                    result.settings_revision = Some(super::settings_store::revision(&tx)?);
                }
                tx.commit().map_err(error)?;
                Ok(result)
            })();
            match changed {
                Ok(status) => {
                    staged.publish();
                    Ok(status)
                }
                Err(error) => {
                    if let Some(checkpoint) = settings_checkpoint {
                        if files.restore(checkpoint).is_err() {
                            files.block();
                        }
                    }
                    if staged.rollback().is_err() {
                        files.block();
                    }
                    Err(error)
                }
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::env_file::EnvStore;
    async fn fixture() -> (tempfile::TempDir, Database, Arc<EnvStore>) {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        db.provider_status().await.unwrap();
        (root, db, env)
    }

    #[tokio::test]
    async fn minimax_origins_keep_distinct_keys_revisions_and_tombstones_across_restart() {
        let (root, db, env) = fixture().await;
        let a = "https://fixture-a.example/v1";
        let b = "https://fixture-b.example/v1";
        let revision_a = db.minimax_credential_status(a).await.unwrap()["revision"]
            .as_u64()
            .unwrap();
        let revision_b = db.minimax_credential_status(b).await.unwrap()["revision"]
            .as_u64()
            .unwrap();
        let written = db
            .write_minimax_credential(a, Some("fixture-a".into()), Some(revision_a))
            .await
            .unwrap();
        db.write_minimax_credential(b, Some("fixture-b".into()), Some(revision_b))
            .await
            .unwrap();
        assert!(db
            .write_minimax_credential(a, Some("stale".into()), Some(revision_a))
            .await
            .is_err());
        assert_eq!(
            db.minimax_secret("https://FIXTURE-A.example:443/other")
                .unwrap()
                .as_deref(),
            Some("fixture-a")
        );
        assert_eq!(db.minimax_secret(b).unwrap().as_deref(), Some("fixture-b"));
        db.write_minimax_credential(a, None, Some(written.revision))
            .await
            .unwrap();
        env.set("ORIS_MINIMAX_API_KEY", "fixture-legacy").unwrap();
        let speech = SpeechSettings {
            base_url: a.into(),
            ..Default::default()
        };
        db.set_meta(
            "voice_site_test:minimax",
            &crate::storage::secrets::voice_test_signature_with_secret(&speech, "fixture-legacy"),
        )
        .await
        .unwrap();
        db.close().await.unwrap();
        let restarted = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        restarted
            .migrate_minimax_credentials(&speech)
            .await
            .unwrap();
        assert!(restarted.minimax_secret(a).unwrap().is_none());
        assert_eq!(
            restarted.minimax_secret(b).unwrap().as_deref(),
            Some("fixture-b")
        );
        assert_eq!(
            restarted.minimax_credential_status(a).await.unwrap()["destination_origin"],
            "https://fixture-a.example"
        );
    }

    #[tokio::test]
    async fn minimax_general_legacy_key_requires_matching_saved_probe_and_endpoint() {
        let (_root, db, env) = fixture().await;
        let a = "https://fixture-a.example/v1";
        let mut speech = SpeechSettings {
            base_url: a.into(),
            ..Default::default()
        };
        env.set("ORIS_MINIMAX_API_KEY", "fixture-old").unwrap();
        env.set("ORIS_MINIMAX_GLOBAL_API_KEY", "fixture-global")
            .unwrap();
        db.migrate_minimax_credentials(&speech).await.unwrap();
        assert!(db.minimax_secret(a).unwrap().is_none());
        assert_eq!(
            env.file_value("ORIS_MINIMAX_API_KEY").as_deref(),
            Some("fixture-old")
        );
        assert_eq!(
            db.minimax_secret("https://api.minimax.io")
                .unwrap()
                .as_deref(),
            Some("fixture-global")
        );
        db.set_meta(
            "voice_site_test:minimax",
            &crate::storage::secrets::voice_test_signature_with_secret(&speech, "fixture-old"),
        )
        .await
        .unwrap();
        speech.base_url = "https://fixture-b.example/v1".into();
        db.migrate_minimax_credentials(&speech).await.unwrap();
        assert!(db.minimax_secret(&speech.base_url).unwrap().is_none());
        speech.base_url = a.into();
        db.migrate_minimax_credentials(&speech).await.unwrap();
        assert_eq!(
            db.minimax_secret(a).unwrap().as_deref(),
            Some("fixture-old")
        );
    }

    #[tokio::test]
    async fn minimax_migration_verifies_file_overrides_before_copying_the_legacy_key() {
        let (_root, db, env) = fixture().await;
        let a = "https://file-a.example/v1";
        let b = "https://file-b.example/v1";
        let mut settings = db.settings().await.unwrap();
        settings.output_language = "en".into();
        db.save_settings_intent(&settings, None, false, false)
            .await
            .unwrap();
        env.set("ORIS_MINIMAX_API_KEY", "fixture-file-key").unwrap();
        env.set("ORIS_MINIMAX_BASE_URL", a).unwrap();
        env.set("ORIS_MINIMAX_MODEL", "fixture-model").unwrap();
        env.set("ORIS_MINIMAX_VOICE_ID", "fixture-en-voice")
            .unwrap();

        let mut tested = settings.speech.clone();
        tested.base_url = a.into();
        tested.model = "fixture-model".into();
        tested.voice_id = "fixture-en-voice".into();
        tested.sync_from_active("en");
        let signature =
            crate::storage::secrets::voice_test_signature_with_secret(&tested, "fixture-file-key");
        db.set_meta("voice_site_test:minimax", &signature)
            .await
            .unwrap();
        env.set("ORIS_MINIMAX_BASE_URL", b).unwrap();
        db.migrate_minimax_credentials(&settings.speech)
            .await
            .unwrap();
        assert!(db.minimax_secret(b).unwrap().is_none());
        assert!(db
            .minimax_secret(&settings.speech.base_url)
            .unwrap()
            .is_none());
        env.set("ORIS_MINIMAX_BASE_URL", a).unwrap();
        db.migrate_minimax_credentials(&settings.speech)
            .await
            .unwrap();
        assert_eq!(
            db.minimax_secret(a).unwrap().as_deref(),
            Some("fixture-file-key")
        );
    }

    #[tokio::test]
    async fn minimax_process_key_is_only_used_at_its_bound_origin() {
        let root = tempfile::tempdir().unwrap();
        let a = "https://fixture-a.example/v1";
        let b = "https://fixture-b.example/v1";
        let unbound = EnvStore::open(
            root.path(),
            [
                ("ORIS_MINIMAX_BASE_URL".into(), b.into()),
                ("ORIS_MINIMAX_API_KEY".into(), "fixture-old-a".into()),
                (
                    "ORIS_MINIMAX_CUSTOM_API_KEY".into(),
                    "fixture-old-custom-a".into(),
                ),
            ]
            .into(),
        )
        .unwrap();
        assert!(unbound.minimax_entry(b).unwrap().0.is_none());
        assert!(unbound
            .minimax_entry("https://api.minimaxi.com")
            .unwrap()
            .0
            .is_none());
        let env = EnvStore::open(
            root.path(),
            [
                ("ORIS_MINIMAX_API_KEY".into(), "fixture-key-b".into()),
                (
                    "ORIS_MINIMAX_API_KEY_ORIGIN".into(),
                    "https://fixture-b.example:443".into(),
                ),
                ("ORIS_MINIMAX_BASE_URL".into(), b.into()),
            ]
            .into(),
        )
        .unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(root.path(), env)
            .await
            .unwrap();
        assert_eq!(
            db.minimax_secret(b).unwrap().as_deref(),
            Some("fixture-key-b")
        );
        assert_eq!(
            db.minimax_credential_status(b).await.unwrap()["origin"],
            "process_env"
        );
        assert!(db.write_minimax_credential(b, None, None).await.is_err());
        assert!(db.minimax_secret(a).unwrap().is_none());
        let custom = EnvStore::open(
            root.path(),
            [
                ("ORIS_MINIMAX_BASE_URL".into(), b.into()),
                (
                    "ORIS_MINIMAX_CUSTOM_API_KEY".into(),
                    "fixture-custom-a".into(),
                ),
                ("ORIS_MINIMAX_CUSTOM_API_KEY_ORIGIN".into(), a.into()),
            ]
            .into(),
        )
        .unwrap();
        assert_eq!(
            custom.minimax_entry(a).unwrap().0.as_deref(),
            Some("fixture-custom-a")
        );
        assert!(custom.minimax_entry(b).unwrap().0.is_none());
        let orphan = EnvStore::open(
            root.path(),
            [("ORIS_MINIMAX_API_KEY".into(), "fixture-only-key".into())].into(),
        )
        .unwrap();
        assert!(orphan.minimax_entry(a).unwrap().0.is_none());
        assert_eq!(
            orphan
                .minimax_entry("https://api.minimaxi.com")
                .unwrap()
                .0
                .as_deref(),
            Some("fixture-only-key")
        );
    }
    #[tokio::test]
    async fn a_legacy_hook_tombstone_reconciles_the_auth_index_before_execution() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("db")).unwrap();
        let source = Source {
            revision: 0,
            id: "codex-hook".into(),
            name: "Fixture hook".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, Some("synthetic-old-hook-token"))
            .await
            .unwrap();
        db.close().await.unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        env.set("ORIS_CODEX_HOOK_TOKEN", "").unwrap();
        let db = Database::open(&root.path().join("db"))
            .unwrap()
            .with_files(root.path(), env)
            .await
            .unwrap();
        assert!(db
            .authenticate("synthetic-old-hook-token")
            .await
            .unwrap()
            .is_none());
        let source = db.source("codex-hook").await.unwrap();
        assert_eq!(source.config["token_env"], "ORIS_CODEX_HOOK_TOKEN");
        assert_eq!(source.config["token_mode"], "reference");
    }
    #[tokio::test]
    async fn protected_provider_transaction_restores_ciphertext_after_failed_commit() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::fixture_protected(root.path());
        let db = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        db.provider_status().await.unwrap();
        db.write_provider("summary", Some("original protected value".into()), Some(1))
            .await
            .unwrap();
        let before = std::fs::read(env.data_path()).unwrap();
        db.call(|conn|conn.execute_batch("CREATE TABLE encrypted_commit_failure(parent INTEGER REFERENCES sources(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER fail_protected_commit AFTER UPDATE ON configuration_fingerprints WHEN NEW.id='summary' BEGIN INSERT INTO encrypted_commit_failure VALUES(991); END;").map_err(error)).await.unwrap();
        assert!(db
            .write_provider(
                "summary",
                Some("uncommitted protected value".into()),
                Some(2)
            )
            .await
            .is_err());
        assert_eq!(std::fs::read(env.data_path()).unwrap(), before);
        assert_eq!(
            env.get("ORIS_SUMMARY_API_KEY").as_deref(),
            Some("original protected value")
        );
        assert_eq!(
            db.configuration_revision("credential", "summary")
                .await
                .unwrap(),
            2
        );
        assert!(!root.path().join(".env").exists());
        assert!(db.files.as_ref().unwrap().healthy());
    }
    #[tokio::test]
    async fn imported_custom_references_rebind_auth_before_becoming_a_stable_source_draft() {
        let (_root, db, env) = fixture().await;
        let source = Source {
            revision: 0,
            id: "imported-reference".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({"token_mode":"reference","token_env":"ORIS_IMPORTED_CUSTOM_KEY"}),
            created_at: 1,
        };
        let source = db.save_source(&source, None).await.unwrap();
        let mail = Source {
            revision: 0,
            id: "imported-mail".into(),
            name: "Fixture mail".into(),
            kind: "mail".into(),
            enabled: false,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::to_value(crate::domain::model::MailConfig {
                id: "imported-mail".into(),
                host: "imap.example.test".into(),
                username: "fixture@example.test".into(),
                secret_env: "ORIS_IMPORTED_CUSTOM_KEY".into(),
                credential_mode: "reference".into(),
                ..Default::default()
            })
            .unwrap(),
            created_at: 1,
        };
        let mail = db.save_source(&mail, None).await.unwrap();
        env.insert_missing("ORIS_IMPORTED_CUSTOM_KEY", "imported-current-value")
            .unwrap();
        assert!(db.refresh_credential_bindings().await.unwrap());
        assert!(db
            .authenticate("imported-current-value")
            .await
            .unwrap()
            .is_some());
        assert_eq!(
            db.source(&source.id).await.unwrap().revision,
            source.revision + 1
        );
        assert_eq!(
            db.source(&mail.id).await.unwrap().revision,
            mail.revision + 1
        );
        assert!(!db.refresh_credential_bindings().await.unwrap());
        assert_eq!(
            db.source(&source.id).await.unwrap().revision,
            source.revision + 1
        );
        env.set("ORIS_IMPORTED_CUSTOM_KEY", "").unwrap();
        db.refresh_credential_bindings().await.unwrap();
        assert!(db
            .authenticate("imported-current-value")
            .await
            .unwrap()
            .is_none());
    }
    #[tokio::test]
    async fn stale_writes_keep_the_current_value_and_restart_recognizes_external_changes() {
        let (root, db, env) = fixture().await;
        let key = "fixture literal ' $ secret";
        let saved = db
            .write_provider("summary", Some(key.into()), Some(1))
            .await
            .unwrap();
        assert_eq!(saved.revision, 2);
        assert!(db
            .write_provider("summary", Some("stale-value".into()), Some(1))
            .await
            .unwrap_err()
            .starts_with("CONFIGURATION_CONFLICT"));
        assert_eq!(env.get("ORIS_SUMMARY_API_KEY").as_deref(), Some(key));
        assert!(!serde_json::to_string(&db.provider_status().await.unwrap())
            .unwrap()
            .contains(key));
        let restart = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            restart.provider_status().await.unwrap()["summary"]["revision"],
            2
        );
        EnvStore::fixture_write(root.path(), "ORIS_SUMMARY_API_KEY=external-value\n");
        assert!(db
            .write_provider("summary", Some("stale-value".into()), Some(2))
            .await
            .unwrap_err()
            .starts_with("CONFIGURATION_FILE_CHANGED"));
        assert!(EnvStore::fixture_text(root.path()).contains("external-value"));
        let restart = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            restart.provider_status().await.unwrap()["summary"]["revision"],
            3
        );
    }
    #[tokio::test]
    async fn failed_database_commit_restores_disk_without_publishing_an_uncommitted_key() {
        let (_root, db, env) = fixture().await;
        db.write_provider("summary", Some("original-value".into()), Some(1))
            .await
            .unwrap();
        let before = std::fs::read(env.data_path()).unwrap();
        db.call(|conn|{conn.execute_batch("CREATE TRIGGER reject_credential BEFORE UPDATE ON configuration_fingerprints WHEN NEW.id='summary' BEGIN SELECT RAISE(ABORT,'fixture commit failure'); END;").map_err(error)}).await.unwrap();
        assert!(db
            .write_provider("summary", Some("uncommitted-value".into()), Some(2))
            .await
            .is_err());
        assert_eq!(
            env.get("ORIS_SUMMARY_API_KEY").as_deref(),
            Some("original-value")
        );
        assert_eq!(std::fs::read(env.data_path()).unwrap(), before);
        assert_eq!(
            db.configuration_revision("credential", "summary")
                .await
                .unwrap(),
            2
        );
    }
    #[tokio::test]
    async fn provider_updates_rebind_source_aliases_and_empty_input_does_not_remove_a_key() {
        let (_root, db, env) = fixture().await;
        db.write_provider("summary", Some("original-value".into()), Some(1))
            .await
            .unwrap();
        let source = Source {
            revision: 0,
            id: "alias".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({"token_mode":"reference","token_env":"ORIS_SUMMARY_API_KEY"}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        assert!(db.authenticate("original-value").await.unwrap().is_some());
        let saved = db
            .write_provider("summary", Some("changed-value".into()), Some(2))
            .await
            .unwrap();
        assert_eq!(saved.revision, 3);
        assert!(db.authenticate("original-value").await.unwrap().is_none());
        assert!(db.authenticate("changed-value").await.unwrap().is_some());
        assert_eq!(db.source("alias").await.unwrap().revision, 2);
        assert_eq!(
            db.write_provider("summary", Some("  ".into()), Some(3))
                .await
                .unwrap()
                .revision,
            3
        );
        assert_eq!(
            env.get("ORIS_SUMMARY_API_KEY").as_deref(),
            Some("changed-value")
        );
        assert_eq!(
            db.write_provider("summary", None, Some(3))
                .await
                .unwrap()
                .revision,
            4
        );
        assert_eq!(env.get("ORIS_SUMMARY_API_KEY").as_deref(), Some(""));
        assert!(db.authenticate("changed-value").await.unwrap().is_none());
    }
    #[tokio::test]
    async fn a_late_import_cannot_be_overwritten_by_an_older_empty_credential_draft() {
        let (_root, db, env) = fixture().await;
        env.insert_missing("ORIS_SUMMARY_API_KEY", "late-import")
            .unwrap();
        assert!(db
            .write_provider("summary", Some("stale-draft".into()), Some(1))
            .await
            .unwrap_err()
            .starts_with("CONFIGURATION_CONFLICT"));
        assert_eq!(
            env.get("ORIS_SUMMARY_API_KEY").as_deref(),
            Some("late-import")
        );
        assert_eq!(
            db.provider_status().await.unwrap()["summary"]["revision"],
            2
        );
    }
}
