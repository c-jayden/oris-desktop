// Exercise review membership and cached analysis independently of a real IMAP connection.
use super::*;
fn run(id: &str, account: &str, validity: u32, total: usize) -> ReviewRun {
    ReviewRun {
        output_language: "zh".into(),
        id: id.into(),
        source_id: "mail".into(),
        source_name: "Fixture".into(),
        account_label: "fixture@example.com".into(),
        from: "2026-10-01".into(),
        through: "2026-10-07".into(),
        account: account.into(),
        mailbox: "INBOX".into(),
        uid_validity: validity,
        state: "ready".into(),
        total,
        completed: 0,
        failed: 0,
        error: None,
        created_at: now_ms(),
        updated_at: now_ms(),
        attempt: String::new(),
        model: String::new(),
    }
}
fn message(uid: u32) -> MailMessage {
    MailMessage {
        uid,
        subject: "Review request".into(),
        from: "fixture@example.com".into(),
        date: "2026-10-03".into(),
        body: "Please reply by 2026-10-10.".into(),
    }
}
fn analysis() -> Analysis {
    Analysis {
        presentation: Some(crate::domain::model::MailPresentation {
            event_id: String::new(),
            title: "Fixture".into(),
            sender: "Fixture sender".into(),
            body: "Fixture body".into(),
        }),
        output_language: "zh".into(),
        purpose: None,
        verification: None,
        basis: "body".into(),
        fallback_reason: None,
        category: "action".into(),
        summary: "请回复".into(),
        reason: "原文请求回复".into(),
        evidence: "Please reply".into(),
        deadline: Some("2026-10-10".into()),
    }
}
#[tokio::test]
async fn overlapping_ranges_share_successes_failures_retry_and_new_replies_are_independent() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("db")).unwrap();
    db.set_meta("mail_cursor:live", "unchanged").await.unwrap();
    db.create_review(run("a", "account", 10, 2), vec![1, 2])
        .await
        .unwrap();
    db.create_review(run("b", "account", 10, 3), vec![1, 2, 3])
        .await
        .unwrap();
    let key = db
        .cache_mail("account", "INBOX", 10, message(1))
        .await
        .unwrap();
    assert!(db.claim_mail(&key, "a").await.unwrap());
    assert!(!db.claim_mail(&key, "b").await.unwrap());
    db.finish_mail(&key, "a", Err("fixture failure".into()))
        .await
        .unwrap();
    assert!(db.claim_mail(&key, "b").await.unwrap());
    db.finish_mail(&key, "b", Ok(analysis())).await.unwrap();
    assert!(!db.claim_mail(&key, "a").await.unwrap());
    let item = db.review_item(&key).await.unwrap();
    assert_eq!(item.summary_owner.as_deref(), Some("b"));
    assert!(item.notification_job.is_none());
    assert!(item.reminded_at.is_none());
    let reply = db
        .cache_mail("account", "INBOX", 10, message(3))
        .await
        .unwrap();
    assert!(db.claim_mail(&reply, "b").await.unwrap());
    assert_ne!(key, reply);
    let reset = db
        .cache_mail("account", "INBOX", 11, message(1))
        .await
        .unwrap();
    assert_ne!(key, reset);
    assert!(db.claim_mail(&reset, "reset").await.unwrap());
    assert_ne!(
        key,
        db.cache_mail("other", "INBOX", 10, message(1))
            .await
            .unwrap()
    );
    assert_ne!(
        key,
        db.cache_mail("account", "Archive", 10, message(1))
            .await
            .unwrap()
    );
    assert_eq!(
        db.meta("mail_cursor:live").await.unwrap().as_deref(),
        Some("unchanged")
    );
    assert!(db.jobs().await.unwrap().is_empty());
}
#[tokio::test]
async fn cleared_history_cannot_be_resurrected_by_late_analysis_and_cancel_attempts_are_stable() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("db")).unwrap();
    db.create_review(run("a", "account", 1, 1), vec![1])
        .await
        .unwrap();
    db.queue_review("a").await.unwrap();
    let stale = db.review("a").await.unwrap();
    db.cancel_review("a").await.unwrap();
    db.update_review(stale.clone()).await.unwrap();
    assert_eq!(db.review("a").await.unwrap().state, "cancelled");
    db.queue_review("a").await.unwrap();
    let fresh = db.review("a").await.unwrap();
    assert_ne!(stale.attempt, fresh.attempt);
    db.update_review(stale).await.unwrap();
    assert_eq!(db.review("a").await.unwrap().attempt, fresh.attempt);
    let key = db
        .cache_mail("account", "INBOX", 1, message(1))
        .await
        .unwrap();
    assert!(db.claim_mail(&key, "a").await.unwrap());
    db.clear_history().await.unwrap();
    db.finish_mail(&key, "a", Ok(analysis())).await.unwrap();
    let item = db.review_item(&key).await.unwrap();
    assert!(item.message.is_none());
    assert!(item.analysis.is_none());
    assert!(db.reviews().await.unwrap().is_empty());
}
#[tokio::test]
async fn realtime_receipt_is_global_to_mail_identity_and_separate_from_history_analysis() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("db")).unwrap();
    let make = |id: &str| Source {
        revision: 0,
        id: id.into(),
        name: id.into(),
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
            ..Default::default()
        })
        .unwrap(),
    };
    let first = make("first");
    let second = make("second");
    db.save_source(&first, None).await.unwrap();
    db.save_source(&second, None).await.unwrap();
    let key = db
        .cache_mail("account", "INBOX", 1, message(1))
        .await
        .unwrap();
    let input = Incoming {
        body: "Fixture body".into(),
        event_id: Some("mail-1".into()),
        mail_identity: Some(key.clone()),
        ..Default::default()
    };
    let (job, created) = db
        .ingest(first, input.clone(), "event".into(), None, 0)
        .await
        .unwrap();
    assert!(created);
    let (same, created) = db
        .ingest(second, input, "event".into(), None, 0)
        .await
        .unwrap();
    assert!(!created);
    assert_eq!(same.id, job.id);
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    assert!(db.claim_mail(&key, "history").await.unwrap());
    db.finish_mail(&key, "history", Ok(analysis()))
        .await
        .unwrap();
    let mut complete = job.clone();
    complete.status = "completed".into();
    db.call(move |conn| write_job(conn, &complete))
        .await
        .unwrap();
    let item = db.review_item(&key).await.unwrap();
    assert_eq!(item.summary_owner.as_deref(), Some("history"));
    assert_eq!(item.notification_job.as_deref(), Some(job.id.as_str()));
    assert!(item.reminded_at.is_some());
    db.clear_history().await.unwrap();
    assert!(db.review_item(&key).await.unwrap().reminded_at.is_none());
}
