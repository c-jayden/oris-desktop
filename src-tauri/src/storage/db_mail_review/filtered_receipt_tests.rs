use super::*;
#[tokio::test]
async fn filtered_mail_does_not_claim_a_reminder_and_block_an_allowed_source() {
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
    let mut filtered = make("filtered");
    filtered.config["exclude_keywords"] = serde_json::json!(["fixture"]);
    let allowed = make("allowed");
    db.save_source(&filtered, None).await.unwrap();
    db.save_source(&allowed, None).await.unwrap();
    let key = db
        .cache_mail(
            "account",
            "INBOX",
            1,
            MailMessage {
                uid: 1,
                subject: "Fixture".into(),
                from: "fixture".into(),
                date: String::new(),
                body: "fixture body".into(),
            },
        )
        .await
        .unwrap();
    let input = Incoming {
        body: "fixture body".into(),
        event_id: Some("mail-1".into()),
        mail_identity: Some(key.clone()),
        ..Default::default()
    };
    let (skip, _) = db
        .ingest(filtered, input.clone(), "event".into(), None, 0)
        .await
        .unwrap();
    assert_eq!(skip.status, "skipped");
    assert!(db
        .review_item(&key)
        .await
        .unwrap()
        .notification_job
        .is_none());
    let (job, created) = db
        .ingest(allowed, input, "event".into(), None, 0)
        .await
        .unwrap();
    assert!(created);
    assert_eq!(job.status, "pending_summary");
    assert_eq!(
        db.review_item(&key)
            .await
            .unwrap()
            .notification_job
            .as_deref(),
        Some(job.id.as_str())
    );
}
