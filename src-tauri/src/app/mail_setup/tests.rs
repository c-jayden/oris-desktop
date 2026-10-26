// Exercise draft activation and credential races with injected connection and storage outcomes.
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
