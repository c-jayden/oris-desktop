// Inject interrupted and failed commits to verify durable operation recovery.
use super::*;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
#[tokio::test]
async fn source_intent_survives_failed_file_transaction_without_claiming_a_committed_result() {
    use crate::app::context::{Call, Session, CALL};
    use std::sync::{atomic::AtomicBool, Arc};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("db");
    let env = crate::storage::env_file::EnvStore::open(root.path(), Default::default()).unwrap();
    let db = Database::open(&path)
        .unwrap()
        .with_files(root.path(), env)
        .await
        .unwrap();
    let Claim::New(op) = db
        .claim_operation("owner", "create-uncertain", "create_source", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    db.transition_operation(&op.id, "accepted", "running")
        .await
        .unwrap();
    db.call(|c|c.execute_batch("CREATE TABLE intent_parent(id INTEGER PRIMARY KEY);CREATE TABLE intent_child(parent INTEGER REFERENCES intent_parent(id) DEFERRABLE INITIALLY DEFERRED);CREATE TRIGGER reject_source AFTER INSERT ON sources WHEN NEW.id='intent-source' BEGIN INSERT INTO intent_child VALUES(1); END;").map_err(error)).await.unwrap();
    let before = std::fs::read(root.path().join("config.toml")).unwrap();
    let source = Source {
        revision: 0,
        id: "intent-source".into(),
        name: "Fixture".into(),
        kind: "webhook".into(),
        enabled: false,
        sensitivity: "normal".into(),
        summary_enabled: false,
        token_hint: None,
        config: serde_json::json!({}),
        created_at: 1,
    };
    let call = Call {
        session: Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true))),
        expected_settings_revision: None,
        operation_id: Some(op.id.clone()),
        expected_configuration: None,
    };
    assert!(CALL
        .scope(call, db.save_source(&source, None))
        .await
        .is_err());
    assert_eq!(
        std::fs::read(root.path().join("config.toml")).unwrap(),
        before
    );
    assert!(db.source(&source.id).await.is_err());
    db.recover_operations().await.unwrap();
    let stored = db.owner_operation(&op.id).await.unwrap().unwrap();
    assert_eq!(stored.state, "outcome_unknown");
    assert!(stored
        .resources
        .iter()
        .any(|resource| resource.kind == "source"
            && resource.id == source.id
            && resource.relation == "intent"));
    assert!(!stored
        .resources
        .iter()
        .any(|resource| resource.relation == "result"));
}
#[tokio::test]
async fn duplicate_conflict_and_crash_do_not_repeat_unknown_effects() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("fixture.sqlite")).unwrap();
    let Claim::New(op) = db
        .claim_operation("owner", "key", "rotate_source_token", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(matches!(
        db.claim_operation("owner", "key", "rotate_source_token", "hash")
            .await
            .unwrap(),
        Claim::Existing(_)
    ));
    assert!(matches!(
        db.claim_operation("owner", "key", "rotate_source_token", "changed")
            .await
            .unwrap(),
        Claim::Conflict
    ));
    assert!(db
        .transition_operation(&op.id, "accepted", "running")
        .await
        .unwrap());
    assert!(!db
        .transition_operation(&op.id, "accepted", "running")
        .await
        .unwrap());
    db.recover_operations().await.unwrap();
    assert_eq!(
        db.operation(&op.id, "owner").await.unwrap().unwrap().state,
        "outcome_unknown"
    );
    assert!(db.operation(&op.id, "different").await.unwrap().is_none());
    assert!(db
        .transition_operation(&op.id, "outcome_unknown", "running")
        .await
        .is_err());
}
#[tokio::test]
async fn abandoned_operation_is_recorded_before_the_shutdown_barrier() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("fixture.sqlite")).unwrap();
    let Claim::New(op) = db
        .claim_operation("owner", "fixture-key", "fixture", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    db.transition_operation(&op.id, "accepted", "running")
        .await
        .unwrap();
    db.abandon_operation(op.id.clone());
    db.call(|_| Ok(())).await.unwrap();
    assert_eq!(
        db.operation(&op.id, "owner").await.unwrap().unwrap().state,
        "outcome_unknown"
    );
}
#[tokio::test]
async fn cancellation_distinguishes_unstarted_running_and_terminal_work() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
    let Claim::New(first) = db
        .claim_operation("owner", "first", "fixture", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    let first = db
        .request_operation_cancel(&first.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.state, "cancelled");
    assert!(first.cancel_requested);
    assert!(!db
        .transition_operation(&first.id, "accepted", "running")
        .await
        .unwrap());
    let Claim::New(running) = db
        .claim_operation("owner", "running", "fixture", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    db.transition_operation(&running.id, "accepted", "running")
        .await
        .unwrap();
    let requested = db
        .request_operation_cancel(&running.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(requested.state, "running");
    assert!(requested.cancel_requested);
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        db.wait_operation_cancel(&running.id),
    )
    .await
    .unwrap();
    db.abandon_operation(running.id.clone());
    assert_eq!(
        db.owner_operation(&running.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "outcome_unknown"
    );
    let Claim::New(completed) = db
        .claim_operation("owner", "completed", "fixture", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    db.transition_operation(&completed.id, "accepted", "running")
        .await
        .unwrap();
    db.transition_operation(&completed.id, "running", "succeeded")
        .await
        .unwrap();
    let completed = db
        .request_operation_cancel(&completed.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(completed.state, "succeeded");
    assert!(!completed.cancel_requested);
    let Claim::New(other) = db
        .claim_operation("future-agent", "other", "fixture", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(db
        .request_operation_cancel(&other.id)
        .await
        .unwrap()
        .is_none());
}
#[tokio::test]
async fn operation_pages_keep_stable_order_and_hide_other_principals() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
    for index in 0..5 {
        db.claim_operation(
            if index == 4 { "automation" } else { "owner" },
            &format!("key-{index}"),
            "fixture",
            "hash",
        )
        .await
        .unwrap();
    }
    db.claim_operation("future-agent", "private", "fixture", "hash")
        .await
        .unwrap();
    db.call(|conn| {
        conn.execute("UPDATE control_operations SET created_at=42", [])
            .map_err(error)?;
        Ok(())
    })
    .await
    .unwrap();
    let mut cursor = None;
    let mut ids = std::collections::HashSet::new();
    loop {
        let page = db
            .operation_page(Query {
                limit: 2,
                before: cursor,
                state: None,
            })
            .await
            .unwrap();
        for item in page.items {
            assert!(ids.insert(item.id));
        }
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(ids.len(), 5);
    assert!(db
        .operation_page(Query {
            limit: 101,
            ..Default::default()
        })
        .await
        .is_err());
}
#[tokio::test]
async fn job_playback_links_survive_lost_response_and_failed_link_rolls_back_input() {
    use crate::app::context::{Call, Session, CALL};
    use std::sync::{atomic::AtomicBool, Arc};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.sqlite");
    let db = Database::open(&path).unwrap();
    let source = Source {
        revision: 0,
        id: "fixture".into(),
        name: "Fixture".into(),
        kind: "webhook".into(),
        enabled: true,
        summary_enabled: false,
        sensitivity: "normal".into(),
        token_hint: None,
        config: serde_json::json!({}),
        created_at: 0,
    };
    db.save_source(&source, None).await.unwrap();
    let Claim::New(op) = db
        .claim_operation("owner", "fixture-key", "submit_speech", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    let call = |operation_id| Call {
        session: Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true))),
        expected_settings_revision: None,
        operation_id: Some(operation_id),
        expected_configuration: None,
    };
    let input = Incoming {
        text: "Private fixture body".into(),
        ..Default::default()
    };
    let (job, _) = CALL
        .scope(
            call(op.id.clone()),
            db.ingest(source.clone(), input.clone(), "speak".into(), None, 0),
        )
        .await
        .unwrap();
    db.ensure_playback_run(&job.id).await.unwrap();
    let job = db.job(&job.id).await.unwrap();
    let reopened = Database::open(&path).unwrap();
    let Claim::Existing(retry) = reopened
        .claim_operation("owner", "fixture-key", "submit_speech", "hash")
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(retry
        .resources
        .iter()
        .any(|resource| resource.kind == "job" && resource.id == job.id));
    assert!(retry
        .resources
        .iter()
        .any(|resource| resource.kind == "playback_run" && resource.id == job.playback_run_id));
    assert!(!serde_json::to_string(&retry)
        .unwrap()
        .contains("Private fixture body"));
    assert!(CALL
        .scope(
            call("missing-operation".into()),
            db.ingest(
                source,
                input,
                "speak".into(),
                Some("not-accepted".into()),
                0
            )
        )
        .await
        .is_err());
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    let receipts: i64 = db
        .call(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM receipts WHERE key='not-accepted'",
                [],
                |r| r.get(0),
            )
            .map_err(error)
        })
        .await
        .unwrap();
    assert_eq!(receipts, 0);
}
#[test]
fn fingerprint_ignores_object_order_but_keeps_array_order() {
    let a = serde_json::json!({"a":1,"b":{"c":2,"d":3}});
    let b = serde_json::from_str("{\"b\":{\"d\":3,\"c\":2},\"a\":1}").unwrap();
    assert_eq!(fingerprint("method", &a), fingerprint("method", &b));
    assert_ne!(
        fingerprint("method", &serde_json::json!([1, 2])),
        fingerprint("method", &serde_json::json!([2, 1]))
    );
}
