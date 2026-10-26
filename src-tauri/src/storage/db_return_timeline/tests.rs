// Compose synthetic return queues to verify ordering, private notices and member retry behavior.
use super::*;
async fn fixture() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    (dir, db)
}
fn notification(id: &str, private: bool) -> Source {
    Source {
        revision: 0,
        id: id.into(),
        name: id.into(),
        kind: "notification".into(),
        enabled: true,
        summary_enabled: !private,
        sensitivity: "normal".into(),
        token_hint: None,
        config: serde_json::json!({"bundle_id":id,"sender_only":private,"debounce_enabled":false}),
        created_at: 1,
    }
}
async fn add(db: &Database, source: &Source, sender: &str, time: i64) -> Job {
    db.ingest(
        source.clone(),
        Incoming {
            title: sender.into(),
            body: format!("SECRET {sender}"),
            conversation_id: policy::conversation_key(source, sender, Some(sender)),
            notification_time: Some(time),
            event_id: Some(format!("{sender}-{time}")),
            ..Default::default()
        },
        "event".into(),
        None,
        0,
    )
    .await
    .unwrap()
    .0
}
#[tokio::test]
async fn private_batches_form_one_ordered_script_and_complete_atomically() {
    let (_dir, db) = fixture().await;
    let a = notification("App A", true);
    let b = notification("App B", true);
    db.save_source(&a, None).await.unwrap();
    db.save_source(&b, None).await.unwrap();
    let later = add(&db, &a, "Alice", 20_000).await;
    let earlier = add(&db, &b, "Bob", 10_000).await;
    db.begin_backlog().await.unwrap();
    let parent = db.prepare_briefings().await.unwrap().remove(0);
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    assert!(db
        .claim_summary(&parent.id, parent.event_ids.clone(), now_ms())
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        db.prepare_return_timeline(&parent.id, "zh").await.unwrap(),
        Some(true)
    );
    let ready = db.job(&parent.id).await.unwrap();
    assert_eq!(ready.status, "queued");
    assert_eq!(ready.summary_mode.as_deref(), Some("timeline"));
    assert!(!ready.text.contains("SECRET"));
    assert!(ready.text.find("Bob").unwrap() < ready.text.find("Alice").unwrap());
    assert!(db.notification_playback_allowed(&ready).await.unwrap());
    assert_eq!(db.job(&earlier.id).await.unwrap().status, "queued");
    let next = add(&db, &a, "Next", 30_000).await;
    assert!(!ready.event_ids.iter().any(|id| next.event_ids.contains(id)));
    // Language resets must retain batch identity and regenerate only safe notices.
    db.edit_job(&parent.id, |job| {
        job.status = "pending_summary".into();
        job.text.clear();
        job.summary_mode = None;
        Ok(())
    })
    .await
    .unwrap();
    db.prepare_return_timeline(&parent.id, "en").await.unwrap();
    let english = db.job(&parent.id).await.unwrap();
    assert!(db.notification_playback_allowed(&english).await.unwrap());
    assert!(!english.text.contains("SECRET"));
    assert!(!english.text.contains('，'));
    db.ensure_playback_run(&parent.id).await.unwrap();
    assert!(db.complete_job(&parent.id).await.unwrap());
    assert_eq!(db.job(&later.id).await.unwrap().status, "completed");
    assert_eq!(db.job(&earlier.id).await.unwrap().status, "completed");
    let replay = db.enqueue_replay(&parent.id).await.unwrap();
    assert!(db.notification_playback_allowed(&replay).await.unwrap());
    assert_eq!(db.job(&next.id).await.unwrap().status, "pending_summary");
}
#[tokio::test]
async fn mixed_batch_waits_for_public_ai_and_never_claims_private_bodies() {
    let (_dir, db) = fixture().await;
    let private = notification("Private", true);
    let public = notification("Public", false);
    db.save_source(&private, None).await.unwrap();
    db.save_source(&public, None).await.unwrap();
    let p = add(&db, &private, "Alice", 1).await;
    let normal = add(&db, &public, "Bob", 2).await;
    db.begin_backlog().await.unwrap();
    let parent = db.prepare_briefings().await.unwrap().remove(0);
    db.prepare_return_timeline(&parent.id, "zh").await.unwrap();
    assert_eq!(db.job(&parent.id).await.unwrap().status, "pending_summary");
    assert!(db
        .summary_jobs()
        .await
        .unwrap()
        .iter()
        .any(|j| j.id == normal.id));
    assert!(!db
        .pending_jobs()
        .await
        .unwrap()
        .iter()
        .any(|j| j.id == normal.id));
    assert!(db
        .claim_summary(&p.id, p.event_ids.clone(), now_ms())
        .await
        .unwrap()
        .is_none());
    let attempt = db
        .claim_summary(&normal.id, normal.event_ids.clone(), now_ms())
        .await
        .unwrap()
        .unwrap();
    let (inputs, _) = db.summary_events(&normal).await.unwrap();
    assert!(inputs.iter().all(|event| event.source_id == public.id));
    assert!(db
        .save_summary_attempt(
            &attempt,
            crate::integrations::services::SummaryResult {
                text: "Approved summary".into(),
                output_language: "zh".into(),
                covered_event_ids: normal.event_ids.clone(),
                mail_presentations: vec![MailPresentation {
                    event_id: String::new(),
                    title: "Translated subject".into(),
                    sender: "Public sender".into(),
                    body: "Translated body".into()
                }],
                content: None,
            }
        )
        .await
        .unwrap());
    assert_eq!(
        db.prepare_return_timeline(&parent.id, "zh").await.unwrap(),
        Some(true)
    );
    let ready = db.job(&parent.id).await.unwrap();
    assert!(ready.text.contains("Approved summary"));
    assert_eq!(ready.mail_presentations[0].event_id, normal.event_ids[0]);
    assert_eq!(ready.mail_presentations[0].body, "Translated body");
    assert!(!ready.text.contains("SECRET"));
    assert!(db.notification_playback_allowed(&ready).await.unwrap());
    assert!(!db
        .fail_summary_attempt(&attempt, "late".into(), now_ms())
        .await
        .unwrap());
    let mut changed = public;
    changed.config["sender_only"] = true.into();
    db.save_source(&changed, None).await.unwrap();
    assert!(!db.notification_playback_allowed(&ready).await.unwrap());
    assert!(!db.validate_briefing(&parent.id).await.unwrap());
    assert!(db.job(&normal.id).await.unwrap().status == "pending_summary");
}
#[tokio::test]
async fn failed_members_stay_retryable_and_skipping_parent_consumes_its_members() {
    let (_dir, db) = fixture().await;
    let a = notification("Private", true);
    let b = notification("Public", false);
    db.save_source(&a, None).await.unwrap();
    db.save_source(&b, None).await.unwrap();
    let private = add(&db, &a, "Alice", 1).await;
    let failed = add(&db, &b, "Bob", 2).await;
    db.begin_backlog().await.unwrap();
    let parent = db.prepare_briefings().await.unwrap().remove(0);
    db.edit_job(&failed.id, |job| {
        job.status = "failed".into();
        job.error = Some("AI unavailable".into());
        Ok(())
    })
    .await
    .unwrap();
    db.prepare_return_timeline(&parent.id, "zh").await.unwrap();
    assert_eq!(db.job(&parent.id).await.unwrap().status, "queued");
    assert!(!db.timeline_member(&failed.id).await.unwrap());
    assert!(db
        .jobs()
        .await
        .unwrap()
        .iter()
        .any(|job| job.id == failed.id));
    db.edit_job(&parent.id, |job| {
        job.status = "skipped".into();
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(db.job(&private.id).await.unwrap().status, "skipped");
    assert_eq!(db.job(&failed.id).await.unwrap().status, "failed");
}
#[tokio::test]
async fn notification_pages_load_ten_originals_and_keep_revision_checks() {
    let (_dir, db) = fixture().await;
    let mut source = notification("Chat", true);
    source.config["debounce_enabled"] = true.into();
    db.save_source(&source, None).await.unwrap();
    let mut id = String::new();
    for index in 0..12 {
        id = add(&db, &source, "Alice", index + 1).await.id;
    }
    let detail = db.message_detail(&id).await.unwrap();
    assert_eq!(detail["events"].as_array().unwrap().len(), 10);
    assert_eq!(detail["events_next"], 10);
    let revision = detail["revision"].as_i64().unwrap();
    let page = db.message_event_page(&id, 10, revision).await.unwrap();
    assert_eq!(page["events"].as_array().unwrap().len(), 2);
    assert!(page["next"].is_null());
    assert!(db.message_event_page(&id, 10, revision - 1).await.is_err());
}

#[tokio::test]
async fn already_merged_originals_do_not_split_a_small_return_batch() {
    let (_dir, db) = fixture().await;
    let mut source = notification("Chat", true);
    source.config["debounce_enabled"] = true.into();
    db.save_source(&source, None).await.unwrap();
    for sender in ["Alice", "Bob", "Carol"] {
        for index in 0..20 {
            add(&db, &source, sender, index + 1).await;
        }
    }
    assert_eq!(db.jobs().await.unwrap().len(), 3);
    db.begin_backlog().await.unwrap();
    let batches = db.prepare_briefings().await.unwrap();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].event_ids.len(), 60);
    db.prepare_return_timeline(&batches[0].id, "zh")
        .await
        .unwrap();
    assert_eq!(db.job(&batches[0].id).await.unwrap().status, "queued");
}

#[tokio::test]
async fn already_prepared_public_records_are_reused_in_one_return_batch() {
    let (_dir, db) = fixture().await;
    let mut source = notification("Public", false);
    source.kind = "webhook".into();
    db.save_source(&source, None).await.unwrap();
    for sender in ["Alice", "Bob"] {
        let job = add(&db, &source, sender, 1).await;
        db.edit_job(&job.id, |job| {
            job.status = "queued".into();
            job.text = "Prepared public summary".into();
            job.summary_mode = Some("ai".into());
            job.output_language = "zh".into();
            Ok(())
        })
        .await
        .unwrap();
    }
    db.begin_backlog().await.unwrap();
    let batch = db.prepare_briefings().await.unwrap().remove(0);
    db.begin_backlog().await.unwrap();
    db.prepare_return_timeline(&batch.id, "zh").await.unwrap();
    let ready = db.job(&batch.id).await.unwrap();
    assert_eq!(ready.status, "queued");
    assert_eq!(ready.text.matches("Prepared public summary").count(), 2);
    assert!(db.notification_playback_allowed(&ready).await.unwrap());
}

#[tokio::test]
async fn recoverable_member_failure_keeps_the_whole_return_batch_waiting() {
    use crate::domain::summary_retry::{FailureKind, SummaryFailure};
    let (_dir, db) = fixture().await;
    let private = notification("Private", true);
    let public = notification("Public", false);
    db.save_source(&private, None).await.unwrap();
    db.save_source(&public, None).await.unwrap();
    add(&db, &private, "Alice", 1).await;
    let normal = add(&db, &public, "Bob", 2).await;
    db.begin_backlog().await.unwrap();
    let parent = db.prepare_briefings().await.unwrap().remove(0);
    let attempt = db
        .claim_summary(&normal.id, normal.event_ids.clone(), now_ms())
        .await
        .unwrap()
        .unwrap();
    db.fail_summary_attempt(
        &attempt,
        SummaryFailure::new(FailureKind::InvalidResponse, "Invalid model evidence"),
        now_ms(),
    )
    .await
    .unwrap();
    db.prepare_return_timeline(&parent.id, "zh").await.unwrap();
    assert_eq!(db.job(&parent.id).await.unwrap().status, "pending_summary");
    assert!(db.timeline_member(&normal.id).await.unwrap());
    let waiting = db.job(&normal.id).await.unwrap();
    let retry = db
        .claim_summary(&normal.id, normal.event_ids.clone(), waiting.ready_at)
        .await
        .unwrap()
        .unwrap();
    db.save_summary_attempt(
        &retry,
        crate::integrations::services::SummaryResult {
            text: "已核实的消息摘要。".into(),
            output_language: "zh".into(),
            covered_event_ids: normal.event_ids.clone(),
            mail_presentations: vec![],
            content: None,
        },
    )
    .await
    .unwrap();
    db.prepare_return_timeline(&parent.id, "zh").await.unwrap();
    let ready = db.job(&parent.id).await.unwrap();
    assert_eq!(ready.status, "queued");
    assert_eq!(ready.event_ids.len(), 2);
    assert!(ready.text.contains("已核实的消息摘要"));
    assert!(!ready.text.contains("SECRET"));
}
