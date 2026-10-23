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
