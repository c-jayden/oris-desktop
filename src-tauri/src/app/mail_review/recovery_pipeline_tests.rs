// Simulate original-mail reloads and stale summary attempts using disposable storage.
use super::*;
use crate::domain::model::{Incoming, Source};
use crate::integrations::services::SummaryResult;
async fn fixture() -> (
    tempfile::TempDir,
    crate::storage::db::Database,
    crate::domain::model::Job,
    String,
    mail::MailMessage,
) {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::storage::db::Database::open(&dir.path().join("db")).unwrap();
    let config = MailConfig {
        host: "imap.example.test".into(),
        username: "fixture@example.test".into(),
        mailbox: "INBOX".into(),
        ..Default::default()
    };
    let source = Source {
        revision: 0,
        id: "mail-fixture".into(),
        name: "Fixture".into(),
        kind: "mail".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: true,
        token_hint: None,
        config: serde_json::to_value(&config).unwrap(),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    let old = mail::MailMessage {
        uid: 7,
        subject: "Original subject".into(),
        from: "Fixture Team <sender@example.test>".into(),
        date: "2026-10-21".into(),
        body: "Old cached body".into(),
    };
    let key = db
        .cache_mail(&account(&config), "INBOX", 1, old.clone())
        .await
        .unwrap();
    let job = db
        .ingest(
            source,
            Incoming {
                title: old.subject.clone(),
                body: format!("发件人：{}\n{}", old.from, old.body),
                mail_identity: Some(key),
                ..Default::default()
            },
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap()
        .0;
    db.begin_backlog().await.unwrap();
    let parent = db.prepare_briefings().await.unwrap().remove(0);
    let event_id = job.event_ids[0].clone();
    db.edit_job(&parent.id, |job| {
        job.error = Some("Provider request timed out".into());
        Ok(())
    })
    .await
    .unwrap();
    let fresh = mail::MailMessage {
        body: "Fresh evidence [Portal](<https://example.test/portal>)".into(),
        ..old
    };
    (dir, db, parent, event_id, fresh)
}
#[tokio::test]
async fn read_failure_then_recovery_refreshes_actual_summary_input_without_new_jobs_or_speech() {
    let (_dir, db, parent, event_id, fresh) = fixture().await;
    let before = db.jobs().await.unwrap().len();
    let original = db.job_events(&parent).await.unwrap()[0].body.clone();
    let error = recover_with_reader(&db, &parent.id, &event_id, || async {
        Err("Fixture IMAP failure".into())
    })
    .await
    .unwrap_err();
    assert_eq!(error, "Fixture IMAP failure");
    let failed = db.job(&parent.id).await.unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(
        failed.summary_retry.failure_kind.as_deref(),
        Some("mail_read")
    );
    assert_eq!(failed.summary_retry.attempts, 0);
    assert!(failed.text.is_empty());
    let (old_input, bypass) = db.summary_events(&failed).await.unwrap();
    assert!(!bypass);
    assert_eq!(old_input[0].body, original);
    recover_with_reader(&db, &parent.id, &event_id, || async { Ok(fresh.clone()) })
        .await
        .unwrap();
    let queued = db.job(&parent.id).await.unwrap();
    assert_eq!(queued.status, "pending_summary");
    assert!(queued.error.is_none());
    assert!(queued.mail_presentations.is_empty());
    let (input, bypass) = db.summary_events(&queued).await.unwrap();
    assert!(bypass);
    assert!(input[0].body.contains("Fresh evidence"));
    assert!(!input[0].body.contains("Old cached body"));
    assert_eq!(db.job_events(&queued).await.unwrap()[0].body, original);
    assert_eq!(db.jobs().await.unwrap().len(), before);
    let attempt = db
        .claim_summary(&queued.id, queued.event_ids.clone(), now_ms() + 1)
        .await
        .unwrap()
        .unwrap();
    db.save_summary_attempt(
        &attempt,
        SummaryResult {
            content: None,
            output_language: "zh".into(),
            text: "新的中文摘要。".into(),
            covered_event_ids: attempt.event_ids.clone(),
            mail_presentations: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert!(db.complete_job(&queued.id).await.unwrap());
    assert!(!db.complete_job(&queued.id).await.unwrap());
    assert!(recover_with_reader(&db, &queued.id, &event_id, || async {
        panic!("Completed mail must not be fetched again")
    })
    .await
    .is_err());
    assert_eq!(db.jobs().await.unwrap().len(), before);
}
#[tokio::test]
async fn recovery_excludes_old_attempts_duplicate_refreshes_and_late_reads() {
    let (_dir, db, parent, event_id, fresh) = fixture().await;
    let now = now_ms() + 1;
    let old = db
        .claim_summary(&parent.id, parent.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    assert!(db
        .begin_mail_recovery(&parent.id, &event_id, now)
        .await
        .is_err());
    let claim = db
        .begin_mail_recovery(&parent.id, &event_id, now + 90_000)
        .await
        .unwrap();
    assert!(db
        .begin_mail_recovery(&parent.id, &event_id, now + 90_000)
        .await
        .is_err());
    assert!(db.retry_job(&parent.id, now + 90_000).await.is_err());
    assert!(db
        .claim_summary(&parent.id, parent.event_ids.clone(), now + 90_000)
        .await
        .unwrap()
        .is_none());
    assert!(!db
        .fail_summary_attempt(
            &old,
            crate::domain::summary_retry::SummaryFailure::timeout(),
            now
        )
        .await
        .unwrap());
    db.expire_mail_recoveries(now + 180_000).await.unwrap();
    let next = db
        .begin_mail_recovery(&parent.id, &event_id, now + 180_001)
        .await
        .unwrap();
    assert!(!db
        .finish_mail_recovery(&claim, fresh.clone(), now + 180_002)
        .await
        .unwrap());
    assert!(db
        .finish_mail_recovery(&next, fresh, now + 180_003)
        .await
        .unwrap());
}
#[tokio::test]
async fn account_changes_during_reload_never_replace_summary_input() {
    let (_dir, db, parent, event_id, fresh) = fixture().await;
    let error = recover_with_reader(&db, &parent.id, &event_id, || async {
        let mut source = db.source("mail-fixture").await.unwrap();
        source.config["username"] = serde_json::json!("other@example.test");
        db.save_source(&source, None).await.unwrap();
        Ok(fresh)
    })
    .await
    .unwrap_err();
    assert!(error.contains("账号或文件夹"));
    let current = db.job(&parent.id).await.unwrap();
    assert_eq!(current.status, "failed");
    assert!(!db.summary_events(&current).await.unwrap().1);
}
#[tokio::test]
async fn unusable_body_does_not_become_a_new_ai_request_and_restart_releases_recovery_owner() {
    let (dir, db, parent, event_id, mut fresh) = fixture().await;
    fresh.body = "[Text body could not be decoded. Attachments were not fetched.]".into();
    assert!(
        recover_with_reader(&db, &parent.id, &event_id, || async { Ok(fresh) })
            .await
            .is_err()
    );
    assert_eq!(db.job(&parent.id).await.unwrap().status, "failed");
    db.begin_mail_recovery(&parent.id, &event_id, now_ms())
        .await
        .unwrap();
    let reloaded = crate::storage::db::Database::open(&dir.path().join("db")).unwrap();
    reloaded.recover().await.unwrap();
    let job = reloaded.job(&parent.id).await.unwrap();
    assert!(job.summary_retry.mail_reload_id.is_none());
    assert_eq!(job.status, "failed");
    assert!(reloaded
        .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 999999)
        .await
        .unwrap()
        .is_none());
}
