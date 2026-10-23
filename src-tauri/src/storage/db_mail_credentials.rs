//! Same-reference credential changes are source changes, even when the authored
//! mailbox JSON is identical. Fingerprints contain no recoverable credential.
use super::*;
use crate::storage::config_file::ConfigFiles;

fn fingerprint(
    files: &ConfigFiles,
    source: &Source,
    override_value: Option<(&str, Option<&str>)>,
) -> String {
    let variable = source.config["secret_env"].as_str().unwrap_or("");
    let (value, origin) =
        if let Some((_, value)) = override_value.filter(|(changed, _)| *changed == variable) {
            (value.map(str::to_owned), Some("env_file"))
        } else {
            files.env.entry(variable)
        };
    operations::fingerprint(
        "mail.credential.v1",
        &serde_json::json!([files.revision_key, source.id, variable, origin, value]),
    )
}
pub(super) fn record(c: &Connection, files: &ConfigFiles, source: &Source) -> Result<(), String> {
    if source.kind != "mail" {
        return Ok(());
    }
    let fingerprint = fingerprint(files, source, None);
    c.execute("INSERT INTO configuration_fingerprints VALUES('mail_binding',?1,?2) ON CONFLICT(kind,id) DO UPDATE SET fingerprint=excluded.fingerprint",params![source.id,fingerprint]).map_err(error)?;
    Ok(())
}
pub(super) fn refresh(
    c: &Connection,
    files: &ConfigFiles,
    id: Option<&str>,
    override_value: Option<(&str, Option<&str>)>,
) -> Result<bool, String> {
    let mut query=c.prepare("SELECT data FROM sources WHERE json_extract(data,'$.kind')='mail' AND (?1 IS NULL OR id=?1)").map_err(error)?;
    let sources = query
        .query_map([id], |row| row.get::<_, String>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(query);
    let mut changed = false;
    for raw in sources {
        let mut source: Source = decode(raw)?;
        let fingerprint = fingerprint(files, &source, override_value);
        let old:Option<String>=c.query_row("SELECT fingerprint FROM configuration_fingerprints WHERE kind='mail_binding' AND id=?1",[&source.id],|row|row.get(0)).optional().map_err(error)?;
        if old.as_deref() == Some(&fingerprint) {
            continue;
        }
        if old.is_some() {
            source.revision = revisions::advance(
                c,
                "source",
                &source.id,
                revisions::current(c, "source", &source.id)?,
            )?;
            c.execute(
                "UPDATE sources SET data=?2 WHERE id=?1",
                params![source.id, encode(&source)?],
            )
            .map_err(error)?;
            changed = true;
        }
        c.execute("INSERT INTO configuration_fingerprints VALUES('mail_binding',?1,?2) ON CONFLICT(kind,id) DO UPDATE SET fingerprint=excluded.fingerprint",params![source.id,fingerprint]).map_err(error)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::env_file::EnvStore;
    use std::sync::Arc;
    async fn fixture(value: Option<&str>) -> (tempfile::TempDir, Database, Arc<EnvStore>, Source) {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        if let Some(value) = value {
            env.set("ORIS_FIXTURE_MAIL_PASSWORD", value).unwrap();
        }
        let db = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        let source = Source {
            revision: 0,
            id: "mail-fixture".into(),
            name: "Fixture mail".into(),
            kind: "mail".into(),
            enabled: false,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::to_value(MailConfig {
                id: "mail-fixture".into(),
                host: "imap.example.test".into(),
                username: "fixture@example.test".into(),
                secret_env: "ORIS_FIXTURE_MAIL_PASSWORD".into(),
                credential_mode: "reference".into(),
                ..Default::default()
            })
            .unwrap(),
            created_at: 1,
        };
        let source = db.save_source(&source, None).await.unwrap();
        (root, db, env, source)
    }
    #[tokio::test]
    async fn a_late_import_invalidates_the_source_draft_before_a_write() {
        let (_root, db, env, source) = fixture(None).await;
        env.insert_missing("ORIS_FIXTURE_MAIL_PASSWORD", "late-import-value")
            .unwrap();
        assert!(db
            .check_configuration("source", &source.id, Some(source.revision))
            .await
            .unwrap_err()
            .starts_with("CONFIGURATION_CONFLICT"));
        let current = db.source(&source.id).await.unwrap();
        assert_eq!(current.revision, source.revision + 1);
        assert_eq!(current.config, source.config);
        db.provider_status().await.unwrap();
        assert_eq!(
            db.source(&source.id).await.unwrap().revision,
            current.revision
        );
    }
    #[tokio::test]
    async fn activation_does_not_overwrite_a_same_reference_change_during_the_probe() {
        let (_root, db, env, source) = fixture(Some("old-value")).await;
        let mut draft = source.clone();
        draft.name = "Stale proposal".into();
        env.set("ORIS_FIXTURE_MAIL_PASSWORD", "new-value").unwrap();
        assert!(db
            .activate_mail(draft, Some(source.clone()), "fixture-signature".into())
            .await
            .unwrap_err()
            .contains("其他操作"));
        let current = db.source(&source.id).await.unwrap();
        assert_eq!(current.name, source.name);
        assert_eq!(current.revision, source.revision + 1);
        assert_eq!(
            env.get("ORIS_FIXTURE_MAIL_PASSWORD").as_deref(),
            Some("new-value")
        );
    }
    #[tokio::test]
    async fn external_secret_edit_advances_once_on_restart_without_changing_authored_config() {
        let (root, db, _env, source) = fixture(Some("old-value")).await;
        let configuration = std::fs::read(root.path().join("config.toml")).unwrap();
        drop(db);
        std::fs::write(
            root.path().join(".env"),
            "ORIS_FIXTURE_MAIL_PASSWORD=new-value\n",
        )
        .unwrap();
        let path = root.path().join("fixture.sqlite");
        let db = Database::open(&path)
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        db.provider_status().await.unwrap();
        assert_eq!(
            db.source(&source.id).await.unwrap().revision,
            source.revision + 1
        );
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            configuration
        );
        let db = Database::open(&path)
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        db.provider_status().await.unwrap();
        assert_eq!(
            db.source(&source.id).await.unwrap().revision,
            source.revision + 1
        );
    }
    #[tokio::test]
    async fn shared_provider_binding_advances_mail_generation_in_the_same_commit() {
        let (_root, db, _env, mut source) = fixture(Some("old-value")).await;
        db.provider_status().await.unwrap();
        db.write_provider("summary", Some("provider-first".into()), Some(1))
            .await
            .unwrap();
        source.config["secret_env"] = serde_json::json!("ORIS_SUMMARY_API_KEY");
        let source = db.save_source(&source, None).await.unwrap();
        let result = db
            .write_provider("summary", Some("provider-next".into()), Some(2))
            .await
            .unwrap();
        assert!(result.mail_changed);
        assert_eq!(
            db.source(&source.id).await.unwrap().revision,
            source.revision + 1
        );
        assert_eq!(db.provider_status().await.unwrap()["_mail_changed"], false);
    }
}
