// Exercise offline recovery with disposable snapshots rather than modifying a live user dataset.
use super::*;
use crate::domain::model::{AutomationRule, Incoming, Source};
#[test]
fn standard_in_place_legacy_discovery_is_scoped_and_rejects_aliases() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().canonicalize().unwrap();
    let data = home.join(".oris");
    fs::create_dir(&data).unwrap();
    let legacy = home.join("Library/Application Support/com.jaydenh.oris.release");
    assert!(standard_legacy_directory(&data, &home).unwrap().is_none());
    assert!(!legacy.exists());
    fs::create_dir_all(&legacy).unwrap();
    assert_eq!(
        standard_legacy_directory(&data, &home).unwrap(),
        Some(legacy.clone())
    );
    assert!(standard_legacy_directory(&home.join("other-data"), &home)
        .unwrap()
        .is_none());
    let preserved = home.join("preserved");
    fs::rename(&legacy, &preserved).unwrap();
    std::os::unix::fs::symlink(&preserved, &legacy).unwrap();
    assert!(standard_legacy_directory(&data, &home).is_err());
    assert!(preserved.is_dir());
}
#[test]
fn inherited_legacy_guard_excludes_old_owner_until_the_guard_is_dropped() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().canonicalize().unwrap();
    let data = home.join(".oris");
    let legacy = home.join("Library/Application Support/com.jaydenh.oris.release");
    fs::create_dir(&data).unwrap();
    fs::create_dir_all(&legacy).unwrap();
    fs::write(data.join("keep"), b"current dataset").unwrap();
    let selected = standard_legacy_directory(&data, &home).unwrap().unwrap();
    let old = crate::instance::acquire_lock(&legacy).unwrap();
    assert!(hold_legacy_directory(&data, &selected).is_err());
    assert!(!data.join("control").exists());
    assert_eq!(fs::read(data.join("keep")).unwrap(), b"current dataset");
    drop(old);
    let adopted = hold_legacy_directory(&data, &selected).unwrap();
    assert_eq!(adopted.directory, legacy);
    assert!(crate::instance::acquire_lock(&legacy).is_err());
    drop(adopted);
    assert!(crate::instance::acquire_lock(&legacy).is_ok());
    assert!(hold_legacy_directory(&data, &data).is_err());
}
#[tokio::test]
async fn preparation_keeps_wal_receipts_current_credentials_and_unknown_started_work() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().canonicalize().unwrap();
    let path = root.path().join("oris.sqlite");
    let env = EnvStore::open(root.path(), Default::default()).unwrap();
    let database = Database::open(&path)
        .unwrap()
        .with_files(root.path(), env)
        .await
        .unwrap();
    let source = Source {
        revision: 0,
        id: "fixture".into(),
        name: "Fixture".into(),
        kind: "webhook".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: false,
        token_hint: None,
        config: serde_json::json!({}),
        created_at: 1,
    };
    let source = database
        .save_source(&source, Some("current-token"))
        .await
        .unwrap();
    database
        .save_automation(&AutomationRule {
            revision: 0,
            id: "rule".into(),
            name: "Fixture".into(),
            trigger: "message.received".into(),
            source_id: None,
            enabled: true,
            executable: "/fixture/program".into(),
            args: Vec::new(),
            timeout_seconds: 1,
        })
        .await
        .unwrap();
    let (job, _) = database
        .ingest(
            source.clone(),
            Incoming {
                text: "Fixture body".into(),
                ..Default::default()
            },
            "speak".into(),
            Some("durable-key".into()),
            0,
        )
        .await
        .unwrap();
    let started = database.claim_script().await.unwrap().unwrap();
    database
        .set_meta("mail_cursor:fixture", "{\"uid_validity\":42,\"uid\":7}")
        .await
        .unwrap();
    database
        .set_meta("notification_cursor", "123")
        .await
        .unwrap();
    // Keep this second connection open: backup must include committed WAL pages.
    let wal = Connection::open(&path).unwrap();
    let before = std::fs::read(root.path().join(".env")).unwrap();
    let report = prepare(&directory).await.unwrap();
    assert_eq!(report.phase, "ready");
    assert!(!report.workers_started);
    assert!(report.preserved_rows >= 4);
    assert_eq!(std::fs::read(root.path().join(".env")).unwrap(), before);
    let backup = Connection::open(report.backup.join("oris.sqlite")).unwrap();
    let receipt: String = backup
        .query_row(
            "SELECT job_id FROM receipts WHERE key='durable-key'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(receipt, job.id);
    let current = Database::open(&path).unwrap();
    assert_eq!(
        current
            .operation(&started.run.id, "automation")
            .await
            .unwrap()
            .unwrap()
            .state,
        "outcome_unknown"
    );
    assert!(current.claim_script().await.unwrap().is_none());
    assert_eq!(
        current
            .meta("notification_cursor")
            .await
            .unwrap()
            .as_deref(),
        Some("123")
    );
    assert!(current
        .authenticate("current-token")
        .await
        .unwrap()
        .is_some());
    assert!(validate(&directory).is_ok());
    drop(wal);
}
#[tokio::test]
async fn running_executor_and_path_aliases_are_refused_without_a_backup() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().canonicalize().unwrap();
    let database = Database::open(&root.path().join("oris.sqlite")).unwrap();
    let lock = crate::instance::acquire_lock(root.path()).unwrap();
    assert!(prepare(&directory).await.unwrap_err().contains("running"));
    assert!(status(&directory).unwrap_err().contains("running"));
    assert!(!root.path().join("backups").exists());
    drop(lock);
    let alias = root.path().join("alias.sqlite");
    std::os::unix::fs::symlink(root.path().join("oris.sqlite"), &alias).unwrap();
    assert!(path(&directory.join("alias.sqlite"), true).is_err());
    std::fs::remove_file(&alias).unwrap();
    std::fs::hard_link(root.path().join("oris.sqlite"), &alias).unwrap();
    assert!(path(&directory.join("oris.sqlite"), true).is_err());
    drop(database);
}
#[tokio::test]
async fn migration_conserves_current_values_and_keeps_legacy_executor_excluded() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let source = root.join("legacy");
    private_files::directory(&source).unwrap();
    let target = root.join("current");
    let db = Database::open(&source.join("oris.sqlite")).unwrap();
    db.set_meta("notification_cursor", "456").await.unwrap();
    db.close().await.unwrap();
    private_files::write(&source.join(".env"), b"FIXTURE_TOKEN=current\n", None).unwrap();
    let live = crate::instance::acquire_lock(&source).unwrap();
    assert!(migrate(&source, &target)
        .await
        .unwrap_err()
        .contains("running"));
    assert!(!target.exists());
    drop(live);
    let original = fs::read(source.join("oris.sqlite")).unwrap();
    let report = migrate(&source, &target).await.unwrap();
    assert!(!report.workers_started);
    assert_eq!(fs::read(source.join("oris.sqlite")).unwrap(), original);
    assert_eq!(
        fs::read(target.join(".env")).unwrap(),
        fs::read(source.join(".env")).unwrap()
    );
    let receipt = validate(&target).unwrap();
    assert_eq!(receipt.legacy_data_dir.as_ref(), Some(&source));
    assert!(receipt.backup.join("manifest.json").is_file());
    let guard = legacy_lock(&target).unwrap().unwrap();
    assert!(crate::instance::acquire_lock(&source).is_err());
    drop(guard);
    let live = crate::instance::acquire_lock(&source).unwrap();
    assert!(legacy_lock(&target).is_err());
    assert!(backup(&target).unwrap_err().contains("Legacy executor"));
    assert!(prepare(&target)
        .await
        .unwrap_err()
        .contains("Legacy executor"));
    drop(live);
    assert!(migrate(&source, &target)
        .await
        .unwrap_err()
        .contains("exists"));
    assert!(migrate(&target, &root.join("clone"))
        .await
        .unwrap_err()
        .contains("Managed"));
    let db = Database::open(&target.join("oris.sqlite")).unwrap();
    assert_eq!(
        db.meta("notification_cursor").await.unwrap().as_deref(),
        Some("456")
    );
    db.close().await.unwrap();
    prepare(&target).await.unwrap();
    assert_eq!(validate(&target).unwrap().legacy_data_dir, Some(source));
}
#[tokio::test]
async fn version_one_preparation_keeps_retired_receipts_and_explicit_mute() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().canonicalize().unwrap();
    let c = Connection::open(directory.join("oris.sqlite")).unwrap();
    c.execute_batch("CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);INSERT INTO meta VALUES('schema_version','1'),('settings','{\"paused\":true}');
            CREATE TABLE sources(id TEXT PRIMARY KEY,token_hash TEXT UNIQUE,data TEXT NOT NULL);
            CREATE TABLE events(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,created_at INTEGER NOT NULL,data TEXT NOT NULL);
            CREATE TABLE jobs(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,status TEXT NOT NULL,created_at INTEGER NOT NULL,ready_at INTEGER NOT NULL,data TEXT NOT NULL);
            CREATE TABLE receipts(source_id TEXT NOT NULL,key TEXT NOT NULL,fingerprint TEXT NOT NULL,job_id TEXT NOT NULL,created_at INTEGER NOT NULL,PRIMARY KEY(source_id,key));
            INSERT INTO receipts VALUES('legacy-source','acknowledged-key','fixture-fingerprint','retired-job',123);").unwrap();
    drop(c);
    prepare(&directory).await.unwrap();
    let c = open(&directory).unwrap();
    let version: String = c
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(version, "6");
    let receipt: (String, String) = c
        .query_row(
            "SELECT fingerprint,job_id FROM receipts WHERE key='acknowledged-key'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        receipt,
        ("fixture-fingerprint".into(), "retired-job".into())
    );
    let state: String = c
        .query_row(
            "SELECT state FROM receipt_tombstones WHERE job_id='retired-job'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(state, "expired");
    assert_eq!(
        c.query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get::<_, u64>(0))
            .unwrap(),
        0
    );
    let db = Database::open(&directory.join("oris.sqlite"))
        .unwrap()
        .with_files(
            &directory,
            EnvStore::open(&directory, Default::default()).unwrap(),
        )
        .await
        .unwrap();
    assert!(db.settings().await.unwrap().muted);
    db.close().await.unwrap();
}

#[tokio::test]
async fn notification_policy_install_preparation_preserves_rows_before_runtime_batching() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().canonicalize().unwrap();
    let path = directory.join("oris.sqlite");
    let database = Database::open(&path)
        .unwrap()
        .with_files(
            &directory,
            EnvStore::open(&directory, Default::default()).unwrap(),
        )
        .await
        .unwrap();
    let source = Source {
        revision: 0,
        id: "chat".into(),
        name: "Chat".into(),
        kind: "notification".into(),
        enabled: true,
        summary_enabled: false,
        sensitivity: "normal".into(),
        token_hint: None,
        config: serde_json::json!({"bundle_id":"com.tencent.xinWeChat","sender_only":false,"debounce_enabled":false}),
        created_at: 1,
    };
    database.save_source(&source, None).await.unwrap();
    for index in 0..2 {
        database
            .ingest(
                source.clone(),
                Incoming {
                    title: "Alice".into(),
                    body: format!("Body {index}"),
                    event_id: Some(index.to_string()),
                    conversation_id: crate::domain::notification_policy::conversation_key(
                        &source, "Alice", None,
                    ),
                    ..Default::default()
                },
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap();
    }
    database.close().await.unwrap();
    // Offline configuration edits also pass through reconciliation during install.
    let config = directory.join("config.toml");
    let original = fs::read_to_string(&config).unwrap();
    assert!(original.contains("sender_only = false"));
    fs::write(
        &config,
        original.replace("sender_only = false", "sender_only = true"),
    )
    .unwrap();
    let report = prepare(&directory).await.unwrap();
    assert_eq!(report.phase, "ready");
    let database = Database::open(&path)
        .unwrap()
        .with_files(
            &directory,
            EnvStore::open(&directory, Default::default()).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(database.jobs().await.unwrap().len(), 2);
    database.consolidate_notifications(None).await.unwrap();
    let jobs = database.jobs().await.unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].event_ids.len(), 2);
    database.close().await.unwrap();
    assert_eq!(prepare(&directory).await.unwrap().phase, "ready");
}

#[tokio::test]
async fn return_timeline_install_preparation_preserves_frozen_members_and_privacy_edits() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().canonicalize().unwrap();
    let path = directory.join("oris.sqlite");
    let db = Database::open(&path)
        .unwrap()
        .with_files(
            &directory,
            EnvStore::open(&directory, Default::default()).unwrap(),
        )
        .await
        .unwrap();
    let source = Source {
        revision: 0,
        id: "chat".into(),
        name: "Chat".into(),
        kind: "notification".into(),
        enabled: true,
        summary_enabled: true,
        sensitivity: "normal".into(),
        token_hint: None,
        config: serde_json::json!({"bundle_id":"fixture.chat","sender_only":false,"debounce_enabled":false}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    for sender in ["Alice", "Bob"] {
        db.ingest(
            source.clone(),
            Incoming {
                title: sender.into(),
                body: "PRIVATE CONTENT".into(),
                event_id: Some(sender.into()),
                conversation_id: crate::domain::notification_policy::conversation_key(
                    &source,
                    sender,
                    Some(sender),
                ),
                ..Default::default()
            },
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap();
    }
    db.begin_backlog().await.unwrap();
    let parent = db.prepare_briefings().await.unwrap().remove(0);
    db.close().await.unwrap();
    let config = directory.join("config.toml");
    let original = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        original.replace("sender_only = false", "sender_only = true"),
    )
    .unwrap();
    assert_eq!(prepare(&directory).await.unwrap().phase, "ready");
    let db = Database::open(&path)
        .unwrap()
        .with_files(
            &directory,
            EnvStore::open(&directory, Default::default()).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    db.prepare_return_timeline(&parent.id, "zh").await.unwrap();
    let ready = db.job(&parent.id).await.unwrap();
    assert_eq!(ready.status, "queued");
    assert!(!ready.text.contains("PRIVATE CONTENT"));
    assert!(db.notification_playback_allowed(&ready).await.unwrap());
    db.close().await.unwrap();
    assert_eq!(prepare(&directory).await.unwrap().phase, "ready");
}
