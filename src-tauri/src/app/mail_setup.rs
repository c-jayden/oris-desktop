// Validate an isolated connection, then atomically activate a tested credential revision.
use crate::{
    domain::model::{MailConfig, Source},
    integrations::mail,
    storage::{
        db::{token_hash, Database},
        secrets,
    },
};
use serde::Serialize;
use serde_json::json;
use std::future::Future;

#[derive(Serialize)]
pub struct Outcome {
    pub saved: bool,
    pub activated: bool,
    pub success: bool,
    pub message: String,
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep the independently injected credential, probe and notification boundaries explicit."
)]
pub async fn run<F, Fut, R, W, N>(
    db: &Database,
    mut draft: Source,
    supplied: String,
    save: bool,
    resolve: R,
    persist: W,
    probe: F,
    notify: N,
) -> Result<Outcome, String>
where
    R: Fn(&MailConfig) -> Result<String, String>,
    W: Fn(&str, &str) -> Result<(), String>,
    F: FnOnce(MailConfig, String) -> Fut,
    Fut: Future<Output = Result<String, String>>,
    N: FnOnce(),
{
    if save {
        db.check_configuration(
            "source",
            &draft.id,
            crate::app::context::expected_configuration("source", &draft.id),
        )
        .await?;
    }
    let existing = db.sources().await?.into_iter().find(|s| s.id == draft.id);
    if draft.kind != "mail" || existing.as_ref().is_some_and(|s| s.kind != "mail") {
        return Err("此来源不可通过邮箱编辑器修改".into());
    }
    if existing.is_none() && uuid::Uuid::parse_str(&draft.id).is_err() {
        return Err("邮箱草稿标识无效".into());
    }
    let mut config: MailConfig =
        serde_json::from_value(draft.config.clone()).map_err(|_| "邮箱配置无效")?;
    config.id = draft.id.clone();
    mail::validate_config(&config)?;
    draft.name = draft.name.trim().to_owned();
    if draft.name.chars().count() > 80 {
        return Err("邮箱名称最多80个字符".into());
    }
    if draft.name.is_empty() {
        return Err("请填写邮箱名称或账号".into());
    }
    let provided = !supplied.trim().is_empty();
    let saved_credential = !provided
        && save
        && db
            .saved_mail_credential(&draft.id, &config.credential_id, &config.secret_env)
            .await?;
    if !provided && !saved_credential && config.credential_mode != "reference" {
        if let Some(old) = &existing {
            let old: MailConfig =
                serde_json::from_value(old.config.clone()).map_err(|_| "现有邮箱配置无效")?;
            config.secret_env = old.secret_env;
            config.credential_id = old.credential_id;
            config.credential_mode = old.credential_mode;
        }
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    let _credential_lease = db
        .files
        .as_ref()
        .map(|files| files.env.lease(&config.secret_env))
        .transpose()?;
    let secret = if provided {
        supplied
    } else if saved_credential || config.credential_mode == "reference" {
        resolve(&config)?
    } else if let Some(old) = &existing {
        resolve(&serde_json::from_value(old.config.clone()).map_err(|_| "现有邮箱配置无效")?)?
    } else {
        return Err("请填写授权码或引用已配置的环境变量".into());
    };
    if secret.trim().is_empty() {
        return Err("授权码未配置".into());
    }
    if secret.len() > 32768 || secret.contains(['\r', '\n', '\0']) {
        return Err("邮箱授权码长度或格式无效".into());
    }
    if !save {
        let result = probe(config, secret).await;
        return Ok(Outcome {
            saved: false,
            activated: false,
            success: result.is_ok(),
            message: result.unwrap_or_else(|e| e),
        });
    }
    // Immutable revisions leave every active poll/IDLE connection on its old secret.
    if provided {
        config.credential_mode = "managed".into();
        config.credential_id = format!("{}-{}", draft.id, uuid::Uuid::new_v4());
        config.secret_env = secrets::environment_name(&format!("mail:{}", config.credential_id))
            .ok_or("凭据引用无效")?;
    }
    let mut value = serde_json::to_value(&config).map_err(|_| "无法保存草稿")?;
    for key in ["include_keywords", "exclude_keywords", "urgent_keywords"] {
        let words: Vec<_> = draft
            .config
            .get(key)
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .filter(|word| !word.is_empty() && word.len() <= 200)
            .take(50)
            .collect();
        value[key] = json!(words);
    }
    draft.config = value;
    draft.sensitivity = "normal".into();
    if let Some(old) = &existing {
        draft.created_at = old.created_at;
        draft.token_hint = old.token_hint.clone();
    }
    let signature = token_hash(&format!(
        "{}:{}",
        serde_json::to_string(&config).map_err(|_| "无法校验草稿")?,
        secret
    ));
    let owned = provided.then(|| format!("mail:{}", config.credential_id));
    let (attempt, _attempt_guard) = db
        .begin_mail_setup(&draft, owned.as_deref().map(|name| (name, secret.as_str())))
        .await?;
    if let Some(name) = owned.as_deref() {
        persist(name, &secret)?;
    }
    if !db.publish_mail_setup(&attempt, &draft).await? {
        db.finish_mail_setup(&attempt, "interrupted").await?;
        cleanup(db).await;
        return Ok(Outcome {
            saved: false,
            activated: false,
            success: false,
            message: "此草稿已被较新的保存或取消取代；原连接保持不变。".into(),
        });
    }
    let verified_config = config.clone();
    let verified_secret = token_hash(&secret);
    if let Err(message) = probe(config, secret).await {
        let current = db.finish_mail_setup(&attempt, "failed").await?;
        cleanup(db).await;
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: if current {
                format!("草稿已保存，未生效；原连接保持不变。{message}")
            } else {
                "此草稿已被较新的保存取代；原连接保持不变。".into()
            },
        });
    }
    if resolve(&verified_config)
        .map(|value| token_hash(&value))
        .ok()
        .as_deref()
        != Some(verified_secret.as_str())
    {
        db.finish_mail_setup(&attempt, "failed").await?;
        cleanup(db).await;
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: "草稿已保存，但凭据在测试期间发生变化；原连接保持不变，请重试。".into(),
        });
    }
    if let Err(message) = db
        .activate_mail_attempt(draft, existing, signature, Some(attempt.clone()))
        .await
    {
        db.finish_mail_setup(&attempt, "failed").await?;
        cleanup(db).await;
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: format!("连接验证成功，但草稿未生效：{message}"),
        });
    }
    cleanup(db).await;
    notify();
    Ok(Outcome {
        saved: true,
        activated: true,
        success: true,
        message: "配置已保存并通过只读验证，新的接收设置已生效。".into(),
    })
}

async fn cleanup(db: &Database) {
    if db.cleanup_mail_credentials().await.is_err() {
        log::warn!("MAIL_CREDENTIAL_CLEANUP_PENDING; detail=redacted");
    }
}

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
mod tests {
    use super::*;
    use crate::storage::env_file::EnvStore;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    fn draft(id: &str) -> Source {
        Source {
            revision: 0,
            id: id.into(),
            name: "Fixture mail".into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            created_at: 1,
            config: serde_json::to_value(MailConfig {
                id: id.into(),
                host: "imap.example.com".into(),
                username: "fixture@example.com".into(),
                secret_env: String::new(),
                ..Default::default()
            })
            .unwrap(),
        }
    }
    async fn fixture() -> (tempfile::TempDir, Database, Arc<EnvStore>, Source) {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("db"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        let source = draft(&uuid::Uuid::new_v4().to_string());
        db.save_source(&source, None).await.unwrap();
        let source = db.source(&source.id).await.unwrap();
        env.set(source.config["secret_env"].as_str().unwrap(), "old-secret")
            .unwrap();
        db.set_meta("mail_cursor:fixture", "untouched")
            .await
            .unwrap();
        (root, db, env, source)
    }
    fn resolve(env: &EnvStore, c: &MailConfig) -> Result<String, String> {
        env.get(&c.secret_env)
            .filter(|v| !v.is_empty())
            .ok_or("missing fixture secret".into())
    }
    #[tokio::test]
    async fn encrypted_collection_keeps_live_leases_and_restores_ciphertext_on_failed_commit() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::fixture_protected(root.path());
        let db = Database::open(&root.path().join("db"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        let source = draft(&uuid::Uuid::new_v4().to_string());
        let outcome = run(
            &db,
            source.clone(),
            "protected-mail-fixture".into(),
            true,
            |config| resolve(&env, config),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async { Ok("ok".into()) },
            || {},
        )
        .await
        .unwrap();
        assert!(outcome.activated);
        let source = db.source(&source.id).await.unwrap();
        let variable = source.config["secret_env"].as_str().unwrap().to_owned();
        let lease = env.lease(&variable).unwrap();
        db.delete_source(&source.id).await.unwrap();
        assert_eq!(db.cleanup_mail_credentials().await.unwrap(), 0);
        assert!(env.get(&variable).is_some());
        drop(lease);
        let before = std::fs::read(env.data_path()).unwrap();
        db.call(|c|c.execute_batch("CREATE TABLE encrypted_gc_parent(id INTEGER PRIMARY KEY); CREATE TABLE encrypted_gc_child(parent INTEGER REFERENCES encrypted_gc_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER fail_encrypted_gc AFTER UPDATE ON mail_owned_credentials WHEN NEW.state='collected' BEGIN INSERT INTO encrypted_gc_child VALUES(991); END;").map_err(|error|error.to_string())).await.unwrap();
        assert!(db.cleanup_mail_credentials().await.is_err());
        assert_eq!(std::fs::read(env.data_path()).unwrap(), before);
        assert_eq!(
            env.get(&variable).as_deref(),
            Some("protected-mail-fixture")
        );
        assert!(db.files.as_ref().unwrap().healthy());
        db.call(|c| {
            c.execute_batch("DROP TRIGGER fail_encrypted_gc")
                .map_err(|error| error.to_string())
        })
        .await
        .unwrap();
        assert_eq!(db.cleanup_mail_credentials().await.unwrap(), 1);
        assert!(env.get(&variable).is_none());
        assert!(!root.path().join(".env").exists());
    }
    #[tokio::test]
    async fn newer_failed_draft_prevents_an_older_success_from_activating_or_clobbering_it() {
        let (_root, db, env, old) = fixture().await;
        let started = tokio::sync::Notify::new();
        let release = tokio::sync::Notify::new();
        let first_variable = std::sync::Mutex::new(String::new());
        let first = async {
            run(
                &db,
                old.clone(),
                "older-candidate".into(),
                true,
                |config| resolve(&env, config),
                |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
                |config, _| async {
                    *first_variable.lock().unwrap() = config.secret_env;
                    started.notify_one();
                    release.notified().await;
                    Ok("older succeeded".into())
                },
                || panic!("Superseded draft activated"),
            )
            .await
            .unwrap()
        };
        let second = async {
            started.notified().await;
            let result = run(
                &db,
                old.clone(),
                "newer-candidate".into(),
                true,
                |config| resolve(&env, config),
                |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
                |_, _| async { Err("newer failure".into()) },
                || panic!("Failed draft activated"),
            )
            .await
            .unwrap();
            assert!(result.saved && !result.activated);
            let latest = db.mail_drafts().await.unwrap()[0].clone();
            release.notify_one();
            latest
        };
        let (first, latest) = tokio::join!(first, second);
        assert!(!first.activated);
        assert_eq!(db.mail_drafts().await.unwrap()[0], latest);
        assert_eq!(latest["state"], "failed");
        assert_eq!(db.source(&old.id).await.unwrap().config, old.config);
        db.cleanup_mail_credentials().await.unwrap();
        assert!(env.get(&first_variable.lock().unwrap()).is_none());
        let variable = latest["source"]["config"]["secret_env"].as_str().unwrap();
        assert_eq!(env.get(variable).as_deref(), Some("newer-candidate"));
    }
    #[tokio::test]
    async fn newer_save_intent_that_fails_before_publication_still_fences_an_older_probe() {
        let (_root, db, env, old) = fixture().await;
        let started = tokio::sync::Notify::new();
        let release = tokio::sync::Notify::new();
        let older = async {
            run(
                &db,
                old.clone(),
                "older-intent".into(),
                true,
                |config| resolve(&env, config),
                |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
                |_, _| async {
                    started.notify_one();
                    release.notified().await;
                    Ok("ok".into())
                },
                || panic!("Older intent activated"),
            )
            .await
            .unwrap()
        };
        let newer = async {
            started.notified().await;
            let result = run(
                &db,
                old.clone(),
                "newer-intent".into(),
                true,
                |config| resolve(&env, config),
                |_, _| Err("fixture staging denied".into()),
                |_, _| async {
                    panic!("Unstaged credential probed");
                    #[allow(unreachable_code)]
                    Ok(String::new())
                },
                || {},
            )
            .await;
            assert!(result.is_err());
            release.notify_one();
        };
        let (result, ()) = tokio::join!(older, newer);
        assert!(!result.activated);
        assert_eq!(db.source(&old.id).await.unwrap().config, old.config);
    }
    #[tokio::test]
    async fn latest_failed_draft_reuses_its_private_credential_without_returning_it() {
        let (_root, db, env, old) = fixture().await;
        run(
            &db,
            old,
            "recoverable-fixture-value".into(),
            true,
            |config| resolve(&env, config),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async { Err("fixture failed".into()) },
            || {},
        )
        .await
        .unwrap();
        let drafts = db.mail_drafts().await.unwrap();
        assert!(!serde_json::to_string(&drafts)
            .unwrap()
            .contains("recoverable-fixture-value"));
        let draft: Source = serde_json::from_value(drafts[0]["source"].clone()).unwrap();
        let result = run(
            &db,
            draft,
            String::new(),
            true,
            |config| resolve(&env, config),
            |_, _| panic!("Retry overwrote a saved credential"),
            |_, value| async move {
                assert_eq!(value, "recoverable-fixture-value");
                Ok("ok".into())
            },
            || {},
        )
        .await
        .unwrap();
        assert!(result.activated);
        assert!(db.mail_drafts().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn shared_source_and_live_session_references_delay_credential_collection() {
        let (_root, db, env, old) = fixture().await;
        run(
            &db,
            old.clone(),
            "owned-fixture-value".into(),
            true,
            |config| resolve(&env, config),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async { Ok("ok".into()) },
            || {},
        )
        .await
        .unwrap();
        let current = db.source(&old.id).await.unwrap();
        let variable = current.config["secret_env"].as_str().unwrap().to_owned();
        let mut alias = current.clone();
        alias.id = uuid::Uuid::new_v4().to_string();
        alias.revision = 0;
        alias.config["credential_mode"] = json!("reference");
        alias.config["credential_id"] = json!("");
        db.save_source(&alias, None).await.unwrap();
        db.delete_source(&old.id).await.unwrap();
        db.cleanup_mail_credentials().await.unwrap();
        assert_eq!(env.get(&variable).as_deref(), Some("owned-fixture-value"));
        let session = env.lease(&variable).unwrap();
        db.delete_source(&alias.id).await.unwrap();
        db.cleanup_mail_credentials().await.unwrap();
        assert!(env.get(&variable).is_some());
        drop(session);
        db.cleanup_mail_credentials().await.unwrap();
        assert!(env.get(&variable).is_none());
    }
    #[tokio::test]
    async fn cancelled_setup_is_recorded_and_explicit_discard_does_not_remove_a_newer_draft() {
        let (_root, db, env, old) = fixture().await;
        let started = tokio::sync::Notify::new();
        let pending = run(
            &db,
            old.clone(),
            "cancelled-candidate".into(),
            true,
            |config| resolve(&env, config),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async {
                started.notify_one();
                std::future::pending::<Result<String, String>>().await
            },
            || {},
        );
        let mut pending = Box::pin(pending);
        tokio::select! {_=&mut pending=>panic!("Probe completed"),_=started.notified()=>{}}
        let first = db.mail_drafts().await.unwrap()[0].clone();
        drop(pending);
        db.call(|_| Ok(())).await.unwrap();
        assert_eq!(db.mail_drafts().await.unwrap()[0]["state"], "interrupted");
        run(
            &db,
            old,
            "latest-failure".into(),
            true,
            |config| resolve(&env, config),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async { Err("failed".into()) },
            || {},
        )
        .await
        .unwrap();
        let latest = db.mail_drafts().await.unwrap()[0].clone();
        db.discard_mail_draft(first["setup_id"].as_str().unwrap())
            .await
            .unwrap();
        assert_eq!(db.mail_drafts().await.unwrap()[0], latest);
        let variable = latest["source"]["config"]["secret_env"].as_str().unwrap();
        db.discard_mail_draft(latest["setup_id"].as_str().unwrap())
            .await
            .unwrap();
        db.cleanup_mail_credentials().await.unwrap();
        assert!(env.get(variable).is_none());
        assert!(db.mail_drafts().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn changed_values_are_not_collected_and_failed_collection_restores_the_private_file() {
        for external_change in [true, false] {
            let (_root, db, env, old) = fixture().await;
            run(
                &db,
                old.clone(),
                "owned-gc-value".into(),
                true,
                |config| resolve(&env, config),
                |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
                |_, _| async { Ok("ok".into()) },
                || {},
            )
            .await
            .unwrap();
            let active = db.source(&old.id).await.unwrap();
            let variable = active.config["secret_env"].as_str().unwrap().to_owned();
            db.delete_source(&old.id).await.unwrap();
            if external_change {
                env.set(&variable, "external-current-value").unwrap();
                db.cleanup_mail_credentials().await.unwrap();
                assert_eq!(
                    env.get(&variable).as_deref(),
                    Some("external-current-value")
                );
            } else {
                db.call(|c|c.execute_batch("CREATE TABLE gc_parent(id INTEGER PRIMARY KEY);CREATE TABLE gc_child(parent INTEGER REFERENCES gc_parent(id) DEFERRABLE INITIALLY DEFERRED);CREATE TRIGGER reject_gc AFTER UPDATE ON mail_owned_credentials WHEN NEW.state='collected' BEGIN INSERT INTO gc_child VALUES(1); END;").map_err(|error|error.to_string())).await.unwrap();
                let bytes = std::fs::read(env.data_path()).unwrap();
                assert!(db.cleanup_mail_credentials().await.is_err());
                assert_eq!(std::fs::read(env.data_path()).unwrap(), bytes);
                assert_eq!(env.get(&variable).as_deref(), Some("owned-gc-value"));
            }
        }
    }
    #[tokio::test]
    async fn legacy_failed_draft_gets_a_recoverable_identity_without_losing_its_value() {
        let (_root, db, env, mut old) = fixture().await;
        let credential = format!("{}-{}", old.id, uuid::Uuid::new_v4());
        old.config["credential_id"] = json!(credential);
        let variable = secrets::environment_name(&format!("mail:{credential}")).unwrap();
        old.config["secret_env"] = json!(variable);
        env.set(&variable, "legacy-failed-value").unwrap();
        db.set_meta(
            &format!("mail_draft:{}", old.id),
            &json!({"source":old,"state":"testing"}).to_string(),
        )
        .await
        .unwrap();
        db.recover_mail_setups().await.unwrap();
        let drafts = db.mail_drafts().await.unwrap();
        assert!(drafts[0]["setup_id"].is_string());
        assert_eq!(drafts[0]["state"], "interrupted");
        assert_eq!(env.get(&variable).as_deref(), Some("legacy-failed-value"));
        db.discard_mail_draft(drafts[0]["setup_id"].as_str().unwrap())
            .await
            .unwrap();
        db.cleanup_mail_credentials().await.unwrap();
        assert!(env.get(&variable).is_none());
    }
    #[tokio::test]
    async fn restart_retains_latest_interrupted_draft_and_collects_unpublished_staging() {
        let (root, db, env, old) = fixture().await;
        let proposal = |value: &str| {
            let mut source = old.clone();
            let credential = format!("{}-{}", source.id, uuid::Uuid::new_v4());
            let name = format!("mail:{credential}");
            let variable = secrets::environment_name(&name).unwrap();
            source.config["credential_id"] = json!(credential);
            source.config["secret_env"] = json!(variable);
            (source, name, value.to_owned(), variable)
        };
        let (a, name_a, value_a, var_a) = proposal("latest-interrupted");
        let (id_a, guard_a) = db
            .begin_mail_setup(&a, Some((&name_a, &value_a)))
            .await
            .unwrap();
        env.set(&var_a, &value_a).unwrap();
        db.publish_mail_setup(&id_a, &a).await.unwrap();
        let (b, name_b, value_b, var_b) = proposal("unpublished-staging");
        let (_, guard_b) = db
            .begin_mail_setup(&b, Some((&name_b, &value_b)))
            .await
            .unwrap();
        env.set(&var_b, &value_b).unwrap();
        let copy = tempfile::tempdir().unwrap();
        let destination = copy.path().join("db");
        db.call(move |c| {
            c.backup(rusqlite::DatabaseName::Main, &destination, None)
                .map_err(|error| error.to_string())
        })
        .await
        .unwrap();
        for name in [
            "config.toml",
            "files-initialized",
            "security.json",
            env.data_path().file_name().unwrap().to_str().unwrap(),
            "revision.key",
        ] {
            std::fs::copy(root.path().join(name), copy.path().join(name)).unwrap();
        }
        let restored_env = EnvStore::open(copy.path(), Default::default()).unwrap();
        let restored = Database::open(&copy.path().join("db"))
            .unwrap()
            .with_files(copy.path(), restored_env.clone())
            .await
            .unwrap();
        restored.recover_mail_setups().await.unwrap();
        assert_eq!(restored.mail_drafts().await.unwrap()[0]["setup_id"], id_a);
        assert_eq!(
            restored.mail_drafts().await.unwrap()[0]["state"],
            "interrupted"
        );
        assert_eq!(restored_env.get(&var_a).as_deref(), Some(value_a.as_str()));
        assert!(restored_env.get(&var_b).is_none());
        restored.close().await.unwrap();
        drop(guard_a);
        drop(guard_b);
        db.call(|_| Ok(())).await.unwrap();
        db.close().await.unwrap();
    }
    #[tokio::test]
    async fn stale_editor_is_rejected_before_staging_a_credential_or_probing() {
        use crate::app::context::{Call, Expectation, Session, CALL};
        let (_root, db, env, source) = fixture().await;
        let revision = source.revision;
        let expected = Call {
            session: Session::new(
                uuid::Uuid::new_v4(),
                Arc::new(std::sync::atomic::AtomicBool::new(true)),
            ),
            expected_settings_revision: None,
            operation_id: None,
            expected_configuration: Some(Expectation {
                kind: "source".into(),
                id: source.id.clone(),
                revision: revision - 1,
            }),
        };
        let bytes = std::fs::read(env.data_path()).unwrap();
        let result = CALL
            .scope(
                expected,
                run(
                    &db,
                    source,
                    "stale-fixture-password".into(),
                    true,
                    |config| resolve(&env, config),
                    |_, _| panic!("Stale editor staged a credential"),
                    |_, _| async {
                        panic!("Stale editor probed a mailbox");
                        #[allow(unreachable_code)]
                        Ok(String::new())
                    },
                    || panic!("Stale editor activated a connection"),
                ),
            )
            .await;
        assert!(matches!(result,Err(error) if error.starts_with("CONFIGURATION_CONFLICT")));
        assert_eq!(std::fs::read(env.data_path()).unwrap(), bytes);
    }
    #[tokio::test]
    async fn draft_test_uses_unsaved_fields_and_old_secret_without_any_persistence_or_reconnect() {
        let (root, db, env, old) = fixture().await;
        let before_config = std::fs::read(root.path().join("config.toml")).unwrap();
        let before_env = std::fs::read(env.data_path()).unwrap();
        let mut proposal = old.clone();
        proposal.config["host"] = json!("draft.example.com");
        let check = db.clone();
        let id = old.id.clone();
        let expected = old.config.clone();
        let notify = Arc::new(AtomicUsize::new(0));
        let count = notify.clone();
        let result = run(
            &db,
            proposal,
            String::new(),
            false,
            |c| resolve(&env, c),
            |_, _| panic!("draft must not save credentials"),
            move |c, secret| async move {
                assert_eq!(c.host, "draft.example.com");
                assert_eq!(secret, "old-secret");
                assert_eq!(check.source(&id).await.unwrap().config, expected);
                Ok("fixture read-only success".into())
            },
            move || {
                count.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert!(result.success);
        assert!(!result.saved);
        assert!(!result.activated);
        assert_eq!(notify.load(Ordering::SeqCst), 0);
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            before_config
        );
        assert_eq!(std::fs::read(env.data_path()).unwrap(), before_env);
        assert!(db
            .meta(&format!("mail_draft:{}", old.id))
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            db.meta("mail_cursor:fixture").await.unwrap().as_deref(),
            Some("untouched")
        );
    }
    #[tokio::test]
    async fn failed_edit_preserves_active_secret_and_connection_then_success_switches_once() {
        let (_root, db, env, old) = fixture().await;
        let old_key = old.config["secret_env"].as_str().unwrap().to_owned();
        let count = Arc::new(AtomicUsize::new(0));
        let notify = count.clone();
        let result = run(
            &db,
            old.clone(),
            "replacement".into(),
            true,
            |c| resolve(&env, c),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async { Err("fixture authentication refused".into()) },
            move || {
                notify.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert!(result.saved);
        assert!(!result.activated);
        assert_eq!(db.source(&old.id).await.unwrap().config, old.config);
        assert_eq!(env.get(&old_key).as_deref(), Some("old-secret"));
        assert_eq!(count.load(Ordering::SeqCst), 0);
        let notify = count.clone();
        let check = db.clone();
        let id = old.id.clone();
        let expected = old.config.clone();
        let probe_count = count.clone();
        let result = run(
            &db,
            old.clone(),
            "replacement".into(),
            true,
            |c| resolve(&env, c),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            move |c, secret| async move {
                assert_eq!(secret, "replacement");
                assert!(!c.credential_id.is_empty());
                assert_eq!(check.source(&id).await.unwrap().config, expected);
                assert_eq!(probe_count.load(Ordering::SeqCst), 0);
                assert!(check
                    .meta(&format!("mail_draft:{id}"))
                    .await
                    .unwrap()
                    .is_some());
                Ok("ok".into())
            },
            move || {
                notify.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert!(result.activated);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let active = db.source(&old.id).await.unwrap();
        assert!(active.enabled);
        assert_ne!(active.config["secret_env"], old.config["secret_env"]);
        assert_eq!(
            env.get(active.config["secret_env"].as_str().unwrap())
                .as_deref(),
            Some("replacement")
        );
        assert!(db
            .meta(&format!("mail_draft:{}", old.id))
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            db.meta("mail_cursor:fixture").await.unwrap().as_deref(),
            Some("untouched")
        );
    }
    #[tokio::test]
    async fn failed_new_source_never_becomes_active_and_concurrent_deletion_is_not_resurrected() {
        let (_root, db, env, old) = fixture().await;
        let new = draft(&uuid::Uuid::new_v4().to_string());
        let id = new.id.clone();
        let result = run(
            &db,
            new,
            "new-secret".into(),
            true,
            |c| resolve(&env, c),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async { Err("fixture network failure".into()) },
            || panic!("must not reconnect"),
        )
        .await
        .unwrap();
        assert!(result.saved);
        assert!(!result.activated);
        assert!(db.source(&id).await.is_err());
        let other = db.clone();
        let deleted = old.id.clone();
        let result = run(
            &db,
            old.clone(),
            String::new(),
            true,
            |c| resolve(&env, c),
            |_, _| panic!("blank edit reuses stored credential"),
            move |_, _| async move {
                other.delete_source(&deleted).await.unwrap();
                Ok("ok".into())
            },
            || panic!("conflict must not activate"),
        )
        .await
        .unwrap();
        assert!(!result.activated);
        assert!(db.source(&old.id).await.is_err());
    }
}

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
mod new_source_tests {
    use super::*;
    use crate::storage::env_file::EnvStore;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[tokio::test]
    async fn a_new_source_is_only_visible_after_readonly_success_and_draft_failure_has_no_writes() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("db"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let source = Source {
            revision: 0,
            id: id.clone(),
            name: "Fixture".into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            created_at: 1,
            config: serde_json::to_value(MailConfig {
                id: id.clone(),
                host: "imap.example.com".into(),
                username: "fixture@example.com".into(),
                secret_env: String::new(),
                ..Default::default()
            })
            .unwrap(),
        };
        let failed = run(
            &db,
            source.clone(),
            "fixture-key".into(),
            false,
            |_| panic!("provided key"),
            |_, _| panic!("test cannot persist"),
            |_, _| async { Err("fixture failure".into()) },
            || panic!("test cannot activate"),
        )
        .await
        .unwrap();
        assert!(!failed.saved && !failed.activated && !failed.success);
        assert!(!env.data_path().exists());
        assert!(db.sources().await.unwrap().is_empty());
        let count = AtomicUsize::new(0);
        let check = db.clone();
        let test_id = id.clone();
        let success = run(
            &db,
            source,
            "fixture-key".into(),
            true,
            |c| env.get(&c.secret_env).ok_or("missing".into()),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            move |_, _| async move {
                assert!(check.source(&test_id).await.is_err());
                assert!(check
                    .meta(&format!("mail_draft:{test_id}"))
                    .await
                    .unwrap()
                    .is_some());
                Ok("ok".into())
            },
            || {
                count.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert!(success.activated);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(db.source(&id).await.unwrap().enabled);
    }
}

// Environment-owned sources remain read-only in the GUI, but draft probes are allowed.
pub fn authorize_mode(
    id: &str,
    save: bool,
    environment_host: Option<String>,
) -> Result<(), String> {
    if save && id == "mail-env" && environment_host.is_some() {
        return Err(
            "此邮箱由环境配置管理；可以测试草稿，请通过 ORIS_IMAP_* 配置修改正式连接".into(),
        );
    }
    Ok(())
}
#[cfg(test)]
mod environment_policy_tests {
    #[test]
    fn environment_owned_mail_can_be_tested_without_allowing_an_ineffective_gui_save() {
        assert!(super::authorize_mode("mail-env", false, Some("imap.example.com".into())).is_ok());
        assert!(super::authorize_mode("mail-env", true, Some("imap.example.com".into())).is_err());
        assert!(super::authorize_mode("mail-env", true, None).is_ok());
    }
}
