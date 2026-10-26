// Build synthetic queues to check briefing membership, invalidation and completion behavior.
use super::*;

fn source(id: &str) -> Source {
    Source {
        revision: 0,
        id: id.into(),
        name: id.into(),
        kind: "webhook".into(),
        enabled: true,
        sensitivity: "private".into(),
        summary_enabled: true,
        token_hint: None,
        config: serde_json::json!({}),
        created_at: now_ms(),
    }
}

async fn add(db: &Database, source: &Source, id: &str, kind: &str) -> Job {
    db.ingest(
        source.clone(),
        Incoming {
            text: format!("Message {id}"),
            conversation_id: "conversation".into(),
            event_id: Some(id.into()),
            ..Default::default()
        },
        kind.into(),
        None,
        0,
    )
    .await
    .unwrap()
    .0
}

#[tokio::test]
async fn history_keeps_only_parent_and_preserves_receipts_on_delete() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    let source = source("history");
    db.save_source(&source, None).await.unwrap();
    let first = add(&db, &source, "first", "event").await;
    add(&db, &source, "second", "event").await;
    db.begin_backlog().await.unwrap();
    let summary = db.prepare_briefings().await.unwrap().remove(0);
    db.save_summary(
        &summary.id,
        summary.event_ids.clone(),
        "Summary".into(),
        summary.event_ids.clone(),
        "zh".into(),
    )
    .await
    .unwrap();
    db.complete_job(&summary.id).await.unwrap();
    let visible = db.jobs().await.unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].id, summary.id);
    assert_eq!(db.job_events(&summary).await.unwrap().len(), 2);
    db.set_history_visibility(&summary.id, "archive")
        .await
        .unwrap();
    db.prune(0).await.unwrap();
    assert!(db.jobs().await.unwrap()[0].archived);
    db.set_history_visibility(&summary.id, "restore")
        .await
        .unwrap();
    assert!(!db.jobs().await.unwrap()[0].archived);
    db.set_history_visibility(&summary.id, "delete")
        .await
        .unwrap();
    db.prune(0).await.unwrap();
    assert!(db.jobs().await.unwrap().is_empty());
    assert_eq!(add(&db, &source, "first", "event").await.id, first.id);
    assert!(db.pending_jobs().await.unwrap().is_empty());
    assert_eq!(db.job_events(&summary).await.unwrap().len(), 2);
}

#[tokio::test]
async fn handling_playing_summary_is_interrupted_not_cancelled_or_completed() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    let source = source("handling");
    db.save_source(&source, None).await.unwrap();
    add(&db, &source, "first", "event").await;
    db.begin_backlog().await.unwrap();
    let summary = db.prepare_briefings().await.unwrap().remove(0);
    db.edit_job(&summary.id, |j| {
        j.status = "playing".into();
        Ok(())
    })
    .await
    .unwrap();
    db.mark_handled(&summary.id, true).await.unwrap();
    let stopped = db.job(&summary.id).await.unwrap();
    assert!(stopped.handled);
    assert_eq!(stopped.status, "interrupted");
    assert!(!db.complete_job(&summary.id).await.unwrap());
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    db.mark_handled(&summary.id, false).await.unwrap();
    assert_eq!(db.job(&summary.id).await.unwrap().status, "interrupted");
    assert!(db.validate_briefing(&summary.id).await.unwrap());
}

#[tokio::test]
async fn repeated_recovery_claims_once_and_never_rewrites_exact_speech() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    let source = source("source");
    db.save_source(&source, None).await.unwrap();
    let first = add(&db, &source, "first", "event").await;
    let second = add(&db, &source, "second", "event").await;
    let exact = add(&db, &source, "exact", "speak").await;
    db.begin_backlog().await.unwrap();
    db.begin_backlog().await.unwrap();
    let briefings = db.prepare_briefings().await.unwrap();
    assert_eq!(briefings.len(), 1);
    assert_eq!(briefings[0].event_ids.len(), 2);
    assert!(db.prepare_briefings().await.unwrap().is_empty());
    db.begin_backlog().await.unwrap();
    assert!(db.prepare_briefings().await.unwrap().is_empty());
    assert_eq!(db.job(&first.id).await.unwrap().status, "briefing_member");
    assert_eq!(db.job(&second.id).await.unwrap().status, "briefing_member");
    assert_eq!(db.job(&exact.id).await.unwrap().text, exact.text);
    let ready = db.pending_jobs().await.unwrap();
    assert_eq!(ready.len(), 2);
    assert!(!ready
        .iter()
        .any(|job| job.id == first.id || job.id == second.id));
}

#[tokio::test]
async fn localized_summary_persists_without_replacing_original_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let db = Database::open(&path).unwrap();
    let source = source("localized");
    db.save_source(&source, None).await.unwrap();
    let job = add(&db, &source, "mail", "event").await;
    let original = job.original_text.clone();
    let presentation = MailPresentation {
        event_id: job.event_ids[0].clone(),
        title: "邮件标题".into(),
        sender: "服务团队".into(),
        body: "邮件译文".into(),
    };
    assert!(db
        .save_localized_summary(
            &job.id,
            job.event_ids.clone(),
            "中文播报".into(),
            job.event_ids.clone(),
            "zh".into(),
            vec![presentation]
        )
        .await
        .unwrap());
    let reloaded = Database::open(&path).unwrap().job(&job.id).await.unwrap();
    assert_eq!(reloaded.mail_presentations[0].title, "邮件标题");
    assert_eq!(reloaded.original_text, original);
    assert_eq!(
        db.job_events(&reloaded).await.unwrap()[0].body,
        "Message mail"
    );
}

#[tokio::test]
async fn summary_coverage_and_completion_are_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    let source = source("source");
    db.save_source(&source, None).await.unwrap();
    let first = add(&db, &source, "first", "event").await;
    let second = add(&db, &source, "second", "event").await;
    db.begin_backlog().await.unwrap();
    let briefing = db.prepare_briefings().await.unwrap().remove(0);
    assert!(db
        .save_summary(
            &briefing.id,
            briefing.event_ids.clone(),
            "Incomplete".into(),
            vec![briefing.event_ids[0].clone()],
            "zh".into()
        )
        .await
        .is_err());
    assert_eq!(
        db.job(&briefing.id).await.unwrap().status,
        "pending_summary"
    );
    assert!(db
        .save_summary(
            &briefing.id,
            briefing.event_ids.clone(),
            "Two updates".into(),
            briefing.event_ids.clone(),
            "zh".into()
        )
        .await
        .unwrap());
    assert!(db.complete_job(&briefing.id).await.unwrap());
    assert!(!db.complete_job(&briefing.id).await.unwrap());
    for id in [first.id, second.id] {
        let original = db.job(&id).await.unwrap();
        assert_eq!(original.status, "completed");
        assert!(!original.handled);
    }
    db.begin_backlog().await.unwrap();
    assert!(db.prepare_briefings().await.unwrap().is_empty());
}

#[tokio::test]
async fn cancellation_during_summary_releases_only_remaining_messages() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    let source = source("source");
    db.save_source(&source, None).await.unwrap();
    let first = add(&db, &source, "first", "event").await;
    let second = add(&db, &source, "second", "event").await;
    db.begin_backlog().await.unwrap();
    let draft = db.prepare_briefings().await.unwrap().remove(0);
    db.edit_job(&first.id, |job| {
        job.status = "cancelled".into();
        Ok(())
    })
    .await
    .unwrap();
    assert!(!db
        .save_summary(
            &draft.id,
            draft.event_ids.clone(),
            "Stale draft".into(),
            draft.event_ids,
            "zh".into()
        )
        .await
        .unwrap());
    assert_eq!(db.job(&first.id).await.unwrap().status, "cancelled");
    assert_eq!(db.job(&second.id).await.unwrap().status, "pending_summary");
    let replacement = db.prepare_briefings().await.unwrap();
    assert_eq!(replacement.len(), 1);
    assert_eq!(replacement[0].event_ids, second.event_ids);
}

#[tokio::test]
async fn disabled_sources_and_expired_members_invalidate_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    let mut source_a = source("a");
    let source_b = source("b");
    db.save_source(&source_a, None).await.unwrap();
    db.save_source(&source_b, None).await.unwrap();
    add(&db, &source_a, "a", "event").await;
    let original_b = add(&db, &source_b, "b", "event").await;
    db.begin_backlog().await.unwrap();
    let draft = db.prepare_briefings().await.unwrap().remove(0);
    source_a.enabled = false;
    db.save_source(&source_a, None).await.unwrap();
    assert!(!db.validate_briefing(&draft.id).await.unwrap());
    let new_draft = db.prepare_briefings().await.unwrap().remove(0);
    assert_eq!(new_draft.event_ids, original_b.event_ids);
    db.edit_job(&original_b.id, |job| {
        job.expires_at = Some(now_ms() - 1);
        Ok(())
    })
    .await
    .unwrap();
    assert!(!db.validate_briefing(&new_draft.id).await.unwrap());
    assert_eq!(db.job(&original_b.id).await.unwrap().status, "expired");
}

#[tokio::test]
async fn claimed_jobs_do_not_merge_and_interrupted_briefings_stay_claimed() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    let source = source("source");
    db.save_source(&source, None).await.unwrap();
    let incoming = Incoming {
        text: "First".into(),
        conversation_id: "same".into(),
        ..Default::default()
    };
    let first = db
        .ingest(source.clone(), incoming.clone(), "event".into(), None, 30)
        .await
        .unwrap()
        .0;
    db.begin_backlog().await.unwrap();
    let draft = db.prepare_briefings().await.unwrap().remove(0);
    let later = db
        .ingest(source, incoming, "event".into(), None, 30)
        .await
        .unwrap()
        .0;
    assert_ne!(first.id, later.id);
    db.edit_job(&draft.id, |job| {
        job.status = "playing".into();
        Ok(())
    })
    .await
    .unwrap();
    db.recover().await.unwrap();
    assert_eq!(db.job(&draft.id).await.unwrap().status, "interrupted");
    db.begin_backlog().await.unwrap();
    let next = db.prepare_briefings().await.unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].event_ids, later.event_ids);
    assert_eq!(db.job(&first.id).await.unwrap().status, "briefing_member");
}

#[tokio::test]
async fn oversized_backlogs_split_without_losing_originals() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    let source = source("source");
    db.save_source(&source, None).await.unwrap();
    for index in 0..51 {
        add(&db, &source, &index.to_string(), "event").await;
    }
    db.begin_backlog().await.unwrap();
    let drafts = db.prepare_briefings().await.unwrap();
    assert_eq!(drafts.len(), 2);
    assert_eq!(
        drafts
            .iter()
            .map(|draft| draft.event_ids.len())
            .sum::<usize>(),
        51
    );
    assert!(drafts
        .iter()
        .all(|draft| draft.event_ids.len() <= MAX_EVENTS));
    db.prune(0).await.unwrap();
    for draft in drafts {
        assert!(db.validate_briefing(&draft.id).await.unwrap());
    }
}
#[tokio::test]
async fn disabled_summary_never_enters_a_return_briefing_or_accepts_late_summary() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let mut s = source("no-ai");
    s.summary_enabled = false;
    db.save_source(&s, None).await.unwrap();
    let body = "Verify your account. アカウントを確認してください。".repeat(80);
    let (job, _) = db
        .ingest(
            s.clone(),
            Incoming {
                body: body.clone(),
                ..Default::default()
            },
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap();
    assert_eq!(job.status, "pending_summary");
    assert!(job.text.is_empty());
    assert_eq!(job.original_text, body);
    db.begin_backlog().await.unwrap();
    assert!(db.prepare_briefings().await.unwrap().is_empty());
    assert!(!db
        .save_summary(
            &job.id,
            job.event_ids.clone(),
            "Late summary".into(),
            job.event_ids.clone(),
            "en".into()
        )
        .await
        .unwrap());
    s.summary_enabled = true;
    db.save_source(&s, None).await.unwrap();
    db.begin_backlog().await.unwrap();
    let summaries = db.prepare_briefings().await.unwrap();
    assert_eq!(summaries.len(), 1);
    s.summary_enabled = false;
    db.save_source(&s, None).await.unwrap();
    assert!(!db.validate_briefing(&summaries[0].id).await.unwrap());
}
