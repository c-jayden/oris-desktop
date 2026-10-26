// Check sender grouping and privacy transitions without collecting real system notifications.
use super::*;

async fn fixture() -> (tempfile::TempDir, Database, Source) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let source = Source {
        revision: 0,
        id: "chat".into(),
        name: "微信".into(),
        kind: "notification".into(),
        enabled: true,
        summary_enabled: false,
        sensitivity: "normal".into(),
        token_hint: None,
        config: serde_json::json!({"bundle_id":"com.tencent.xinWeChat"}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    (dir, db, source)
}
fn message(source: &Source, sender: &str, body: &str, id: &str, time: i64) -> Incoming {
    Incoming {
        title: sender.into(),
        body: body.into(),
        conversation_id: policy::conversation_key(source, sender, None),
        event_id: Some(id.into()),
        notification_time: Some(time),
        ..Default::default()
    }
}
async fn ready(db: &Database, id: &str) {
    db.edit_job(id, |job| {
        job.ready_at = 0;
        Ok(())
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn each_sender_has_an_independent_rolling_thirty_second_batch() {
    let (_dir, db, source) = fixture().await;
    let (alice, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "first", "a", 20),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    assert!(alice.ready_at - alice.created_at >= 30_000);
    let (bob, _) = db
        .ingest(
            source.clone(),
            message(&source, "Bob", "other", "b", 15),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    let first_deadline = now_ms() + 1000;
    db.edit_job(&alice.id, move |job| {
        job.ready_at = first_deadline;
        job.merge_until = first_deadline;
        Ok(())
    })
    .await
    .unwrap();
    let (merged, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "earlier delivery", "c", 10),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    assert_eq!(merged.id, alice.id);
    assert_eq!(merged.original_text, "earlier delivery\n\nfirst");
    assert!(merged.ready_at > first_deadline + 28_000);
    assert_eq!(db.job(&bob.id).await.unwrap().ready_at, bob.ready_at);
    assert_eq!(db.jobs().await.unwrap().len(), 2);
    let events = db.job_events(&merged).await.unwrap();
    assert_eq!(
        events.iter().map(|e| e.body.as_str()).collect::<Vec<_>>(),
        vec!["earlier delivery", "first"]
    );
    assert_eq!(events.len(), 2);
}
#[tokio::test]
async fn switching_ai_on_resumes_pending_work_and_private_mode_fences_old_results() {
    let (_dir, db, mut source) = fixture().await;
    let (job, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "SECRET BODY", "one", 1),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    ready(&db, &job.id).await;
    source.summary_enabled = true;
    db.save_notification_sources(vec![source.clone()])
        .await
        .unwrap();
    let attempt = db
        .claim_summary(&job.id, job.event_ids.clone(), now_ms())
        .await
        .unwrap()
        .unwrap();
    source.config["sender_only"] = true.into();
    db.save_notification_sources(vec![source.clone()])
        .await
        .unwrap();
    assert!(!db
        .fail_summary_attempt(&attempt, "late result".into(), now_ms())
        .await
        .unwrap());
    assert!(db
        .claim_summary(&job.id, job.event_ids.clone(), now_ms())
        .await
        .unwrap()
        .is_none());
    assert!(db.prepare_notification_notice(&job.id, "zh").await.unwrap());
    let notice = db.job(&job.id).await.unwrap();
    assert_eq!(notice.text, "微信收到来自Alice的1条新消息。");
    assert!(notice.original_text.contains("SECRET BODY"));
    assert!(db.notification_playback_allowed(&notice).await.unwrap());
    let mut stale = notice.clone();
    stale.text = "SECRET BODY".into();
    assert!(!db.notification_playback_allowed(&stale).await.unwrap());
    assert!(db
        .claim_reading(&job.id, "reading".into(), "zh".into(), false)
        .await
        .is_err());
    assert!(db
        .claim_translation(&job.id, "", "config".into(), now_ms())
        .await
        .unwrap()
        .is_none());
    // Cross-source catch-up must not hide the per-sender entry or send its body to AI.
    db.begin_backlog().await.unwrap();
    assert!(db.prepare_briefings().await.unwrap().is_empty());
    assert_eq!(db.job(&job.id).await.unwrap().status, "queued");
}
#[tokio::test]
async fn old_receipts_stay_idempotent_and_unknown_senders_never_merge() {
    let (_dir, db, mut source) = fixture().await;
    let mut old = message(&source, "Alice", "kept", "old-id", 1);
    old.conversation_id.clear();
    old.notification_time = None;
    let (first, _) = db
        .ingest(source.clone(), old, "event".into(), None, 5)
        .await
        .unwrap();
    let (same, fresh) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "kept", "old-id", 2),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    assert_eq!(first.id, same.id);
    assert!(!fresh);
    source.config["bundle_id"] = "com.example.documents".into();
    source.config["sender_only"] = true.into();
    db.save_source(&source, None).await.unwrap();
    let (a, _) = db
        .ingest(
            source.clone(),
            message(&source, "PRIVATE SUBJECT", "PRIVATE BODY", "x", 1),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    let (b, _) = db
        .ingest(
            source.clone(),
            message(&source, "PRIVATE SUBJECT", "OTHER BODY", "y", 2),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    assert_ne!(a.id, b.id);
    ready(&db, &a.id).await;
    db.prepare_notification_notice(&a.id, "en").await.unwrap();
    let safe = db.job(&a.id).await.unwrap();
    assert!(!safe.text.contains("PRIVATE"));
    assert!(db.notification_playback_allowed(&safe).await.unwrap());
}
#[tokio::test]
async fn policy_changes_preserve_completed_and_handled_history() {
    let (_dir, db, mut source) = fixture().await;
    let (done, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "kept", "done", 1),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    db.edit_job(&done.id, |job| {
        job.status = "completed".into();
        job.text = "old spoken text".into();
        Ok(())
    })
    .await
    .unwrap();
    let before = db.job(&done.id).await.unwrap();
    source.config["sender_only"] = true.into();
    db.save_source(&source, None).await.unwrap();
    let after = db.job(&done.id).await.unwrap();
    assert_eq!(before.text, after.text);
    assert_eq!(after.status, "completed");
    assert!(!db.notification_playback_allowed(&after).await.unwrap());
}

#[tokio::test]
async fn malformed_options_fail_before_policy_or_pending_work_changes() {
    let (_dir, db, source) = fixture().await;
    let (job, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "kept", "x", 1),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    let mut invalid = source.clone();
    invalid.config["sender_only"] = "true".into();
    assert!(db.save_notification_sources(vec![invalid]).await.is_err());
    assert_eq!(db.source(&source.id).await.unwrap().config, source.config);
    assert_eq!(db.job(&job.id).await.unwrap().status, job.status);
}

#[tokio::test]
async fn sender_metadata_keeps_subjects_out_of_private_speech_and_deleted_sources_fail_closed() {
    let (_dir, db, mut source) = fixture().await;
    source.config["bundle_id"] = "com.example.calendar".into();
    source.config["sender_only"] = true.into();
    db.save_source(&source, None).await.unwrap();
    let input = Incoming {
        title: "PRIVATE SUBJECT".into(),
        body: "PRIVATE BODY".into(),
        conversation_id: policy::conversation_key(&source, "PRIVATE SUBJECT", Some("Alice")),
        ..Default::default()
    };
    let (job, _) = db
        .ingest(source.clone(), input, "event".into(), None, 5)
        .await
        .unwrap();
    assert_eq!(job.title, "Alice");
    ready(&db, &job.id).await;
    db.prepare_notification_notice(&job.id, "zh").await.unwrap();
    let notice = db.job(&job.id).await.unwrap();
    assert!(notice.text.contains("Alice"));
    assert!(!notice.text.contains("PRIVATE"));
    let replay = db.enqueue_replay(&job.id).await.unwrap();
    assert!(db.notification_playback_allowed(&replay).await.unwrap());
    db.delete_source(&source.id).await.unwrap();
    assert!(!db.notification_playback_allowed(&replay).await.unwrap());
    assert!(db.job_has_private_notifications(&replay).await.unwrap());
}

#[tokio::test]
async fn switching_private_cancels_unfinished_replay_copies_without_rewriting_history() {
    let (_dir, db, mut source) = fixture().await;
    let (job, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "SECRET", "history", 1),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    db.edit_job(&job.id, |job| {
        job.text = "old body summary".into();
        job.status = "completed".into();
        job.summary_mode = Some("ai".into());
        Ok(())
    })
    .await
    .unwrap();
    let replay = db.enqueue_replay(&job.id).await.unwrap();
    source.config["sender_only"] = true.into();
    db.save_notification_sources(vec![source]).await.unwrap();
    assert_eq!(db.job(&replay.id).await.unwrap().status, "cancelled");
    assert!(db.enqueue_replay(&job.id).await.is_err());
    assert_eq!(db.job(&job.id).await.unwrap().text, "old body summary");
    assert!(!db.notification_playback_allowed(&replay).await.unwrap());
}

#[tokio::test]
async fn private_notification_automation_payloads_exclude_bodies_and_untrusted_subjects() {
    let (_dir, db, mut source) = fixture().await;
    source.config["bundle_id"] = "com.example.documents".into();
    source.config["sender_only"] = true.into();
    db.save_source(&source, None).await.unwrap();
    db.save_automation(&AutomationRule {
        revision: 0,
        id: "fixture-rule".into(),
        name: "Inert fixture".into(),
        trigger: "message.received".into(),
        source_id: Some(source.id.clone()),
        enabled: true,
        executable: "/usr/bin/true".into(),
        args: vec![],
        timeout_seconds: 1,
    })
    .await
    .unwrap();
    db.ingest(
        source.clone(),
        message(&source, "PRIVATE SUBJECT", "PRIVATE BODY", "x", 1),
        "event".into(),
        None,
        5,
    )
    .await
    .unwrap();
    let payload: String = db
        .call(|conn| {
            conn.query_row(
                "SELECT payload_json FROM automation_dispatches WHERE rule_id='fixture-rule'",
                [],
                |row| row.get(0),
            )
            .map_err(error)
        })
        .await
        .unwrap();
    assert!(!payload.contains("PRIVATE"));
    assert!(payload.contains("收到1条新消息"));
    // No automation executor exists in this database-only fixture.
}

#[tokio::test]
async fn enabling_collection_records_its_boundary_in_the_settings_transaction() {
    let (_dir, db, _source) = fixture().await;
    let settings = Settings {
        notifications_enabled: true,
        ..Default::default()
    };
    let before = now_ms();
    let revision = db
        .save_settings_intent(&settings, None, false, true)
        .await
        .unwrap();
    let activation = db.meta("notification_enabled_at").await.unwrap().unwrap();
    assert!(activation.parse::<i64>().unwrap() >= before);
    assert_eq!(
        db.meta("notification_cursor").await.unwrap().as_deref(),
        Some(activation.as_str())
    );
    assert!(db
        .save_settings_intent(&settings, Some(revision + 1), false, true)
        .await
        .is_err());
    assert_eq!(
        db.meta("notification_enabled_at").await.unwrap().as_deref(),
        Some(activation.as_str())
    );
}

#[tokio::test]
async fn missing_event_links_cannot_bypass_a_private_source_or_replay_owner() {
    let (_dir, db, mut source) = fixture().await;
    source.config["sender_only"] = true.into();
    db.save_source(&source, None).await.unwrap();
    let (mut job, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "SECRET", "x", 1),
            "event".into(),
            None,
            5,
        )
        .await
        .unwrap();
    job.event_ids.clear();
    job.text = "SECRET".into();
    assert!(db.job_has_private_notifications(&job).await.unwrap());
    assert!(!db.notification_playback_allowed(&job).await.unwrap());
    let origin = job.id.clone();
    job.id = "replay-fixture".into();
    job.source_id = "local-ui".into();
    job.replay_of = Some(origin);
    assert!(db.job_has_private_notifications(&job).await.unwrap());
    assert!(!db.notification_playback_allowed(&job).await.unwrap());
}

#[tokio::test]
async fn return_consolidates_old_sender_batches_and_redirects_receipts() {
    let (_dir, db, mut source) = fixture().await;
    source.config["debounce_enabled"] = false.into();
    db.save_source(&source, None).await.unwrap();
    let mut originals = Vec::new();
    for (sender, body, key, time) in [
        ("Alice", "later", "a", 100_000),
        ("Bob", "separate", "b", 50_000),
        ("Alice", "earlier", "c", 1),
    ] {
        let input = message(&source, sender, body, key, time);
        let (job, _) = db
            .ingest(source.clone(), input.clone(), "event".into(), None, 0)
            .await
            .unwrap();
        originals.push((job, input));
    }
    assert_eq!(db.jobs().await.unwrap().len(), 3);
    // This is the same transaction the delivery worker invokes before returning playback.
    db.begin_backlog().await.unwrap();
    db.consolidate_notifications(None).await.unwrap();
    assert_eq!(db.jobs().await.unwrap().len(), 2);
    let alice = db
        .jobs()
        .await
        .unwrap()
        .into_iter()
        .find(|job| job.event_ids.len() == 2)
        .unwrap();
    assert_eq!(alice.original_text, "earlier\n\nlater");
    assert_eq!(alice.event_ids.len(), 2);
    let absorbed = originals
        .iter()
        .find(|(job, _)| job.title == "Alice" && job.id != alice.id)
        .unwrap();
    assert!(db.job(&absorbed.0.id).await.is_err());
    for (_, input) in [originals[0].clone(), originals[2].clone()] {
        let (duplicate, fresh) = db
            .ingest(source.clone(), input, "event".into(), None, 0)
            .await
            .unwrap();
        assert!(!fresh);
        assert_eq!(duplicate.id, alice.id);
    }
    db.begin_backlog().await.unwrap();
    db.consolidate_notifications(None).await.unwrap();
    assert_eq!(db.job(&alice.id).await.unwrap().event_ids, alice.event_ids);
    // A later arrival starts another batch, without modifying the frozen input.
    let (next, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "new", "d", 100_001),
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap();
    assert_ne!(next.id, alice.id);
    assert_eq!(db.job(&alice.id).await.unwrap().event_ids.len(), 2);
}

#[tokio::test]
async fn enabling_private_mode_merges_existing_pending_but_preserves_history() {
    let (_dir, db, mut source) = fixture().await;
    source.config["debounce_enabled"] = false.into();
    db.save_source(&source, None).await.unwrap();
    let mut jobs = Vec::new();
    for index in 0..5 {
        let (job, _) = db
            .ingest(
                source.clone(),
                message(
                    &source,
                    "Alice",
                    &format!("body {index}"),
                    &index.to_string(),
                    index,
                ),
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap();
        jobs.push(job);
    }
    db.edit_job(&jobs[2].id, |job| {
        job.status = "completed".into();
        Ok(())
    })
    .await
    .unwrap();
    db.edit_job(&jobs[3].id, |job| {
        job.handled = true;
        Ok(())
    })
    .await
    .unwrap();
    db.edit_job(&jobs[4].id, |job| {
        job.archived = true;
        Ok(())
    })
    .await
    .unwrap();
    source.config["sender_only"] = true.into();
    db.save_notification_sources(vec![source.clone()])
        .await
        .unwrap();
    db.consolidate_notifications(Some(&source.id))
        .await
        .unwrap();
    let merged_id = db
        .jobs()
        .await
        .unwrap()
        .into_iter()
        .find(|job| job.event_ids.len() == 2)
        .unwrap()
        .id;
    assert!(db
        .prepare_notification_notice(&merged_id, "zh")
        .await
        .unwrap());
    let merged = db.job(&merged_id).await.unwrap();
    assert_eq!(merged.text, "微信收到来自Alice的2条新消息。");
    assert_eq!(merged.original_text, "body 0\n\nbody 1");
    assert!(db.notification_playback_allowed(&merged).await.unwrap());
    assert_eq!(db.job(&jobs[2].id).await.unwrap().status, "completed");
    assert!(db.job(&jobs[3].id).await.unwrap().handled);
    assert!(db.job(&jobs[4].id).await.unwrap().archived);
}

#[tokio::test]
async fn return_invalidates_old_ai_attempts_and_keeps_unknown_senders_separate() {
    let (_dir, db, mut source) = fixture().await;
    source.summary_enabled = true;
    source.config["debounce_enabled"] = false.into();
    db.save_source(&source, None).await.unwrap();
    let (first, _) = db
        .ingest(
            source.clone(),
            message(&source, "Alice", "one", "one", 1),
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap();
    let attempt = db
        .claim_summary(&first.id, first.event_ids.clone(), now_ms())
        .await
        .unwrap()
        .unwrap();
    db.ingest(
        source.clone(),
        message(&source, "Alice", "two", "two", 100_000),
        "event".into(),
        None,
        0,
    )
    .await
    .unwrap();
    for index in 0..2 {
        db.ingest(
            source.clone(),
            message(&source, "微信", "unknown", &format!("unknown-{index}"), 2),
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap();
    }
    db.begin_backlog().await.unwrap();
    db.consolidate_notifications(None).await.unwrap();
    assert_eq!(db.jobs().await.unwrap().len(), 3);
    assert!(!db
        .fail_summary_attempt(&attempt, "stale".into(), now_ms())
        .await
        .unwrap_or(false));
    let merged = db
        .jobs()
        .await
        .unwrap()
        .into_iter()
        .find(|job| job.event_ids.len() == 2)
        .unwrap();
    assert!(db
        .claim_summary(&merged.id, merged.event_ids, now_ms())
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn startup_consolidation_is_bounded_and_does_not_resume_interrupted_speech() {
    let (_dir, db, mut source) = fixture().await;
    source.config["sender_only"] = true.into();
    source.config["debounce_enabled"] = false.into();
    db.save_source(&source, None).await.unwrap();
    for index in 0..22 {
        let (job, _) = db
            .ingest(
                source.clone(),
                message(&source, "Alice", "body", &index.to_string(), index),
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap();
        if index == 0 {
            db.edit_job(&job.id, |job| {
                job.status = "playing".into();
                Ok(())
            })
            .await
            .unwrap();
        }
    }
    source.enabled = false;
    db.save_source(&source, None).await.unwrap();
    db.recover().await.unwrap();
    db.consolidate_notifications(None).await.unwrap();
    let jobs = db.jobs().await.unwrap();
    assert_eq!(jobs.len(), 3);
    assert_eq!(
        jobs.iter()
            .filter(|job| job.status == "interrupted")
            .count(),
        1
    );
    assert_eq!(
        jobs.iter().map(|job| job.event_ids.len()).sum::<usize>(),
        22
    );
    assert!(jobs.iter().all(|job| job.event_ids.len() <= 20));
    db.recover().await.unwrap();
    db.consolidate_notifications(None).await.unwrap();
    assert_eq!(db.jobs().await.unwrap().len(), 3);
}

#[tokio::test]
async fn attempted_but_unplayed_notifications_merge_without_losing_attempt_history() {
    let (_dir, db, mut source) = fixture().await;
    source.config["sender_only"] = true.into();
    source.config["debounce_enabled"] = false.into();
    db.save_source(&source, None).await.unwrap();
    let mut ids = Vec::new();
    for index in 0..3 {
        let (job, _) = db
            .ingest(
                source.clone(),
                message(&source, "Alice", "body", &index.to_string(), index),
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap();
        db.prepare_notification_notice(&job.id, "zh").await.unwrap();
        db.ensure_playback_run(&job.id).await.unwrap();
        ids.push(job.id);
    }
    // A successfully completed run stays separate even if its job is re-queued.
    let completed = ids[2].clone();
    db.call(move |conn| {
        conn.execute(
            "UPDATE playback_runs SET completed_at=1,finished_at=1 WHERE job_id=?1",
            [completed],
        )
        .map_err(error)?;
        Ok(())
    })
    .await
    .unwrap();
    db.begin_backlog().await.unwrap();
    db.prepare_briefings().await.unwrap();
    let jobs = db.jobs().await.unwrap();
    assert_eq!(jobs.len(), 2);
    let merged = jobs.iter().find(|job| job.event_ids.len() == 2).unwrap();
    assert!(merged.playback_run_id.is_empty());
    let id = merged.id.clone();
    let attempts = db.call(move |conn| conn.query_row("SELECT count(*) FROM playback_runs WHERE job_id=?1 AND completed_at IS NULL AND finished_at IS NOT NULL", [id], |row| row.get::<_,i64>(0)).map_err(error)).await.unwrap();
    assert_eq!(attempts, 2);
    assert_eq!(db.job(&ids[2]).await.unwrap().playback_history.successes, 1);
    assert!(db
        .prepare_notification_notice(&merged.id, "zh")
        .await
        .unwrap());
    assert!(db
        .notification_playback_allowed(&db.job(&merged.id).await.unwrap())
        .await
        .unwrap());
}
