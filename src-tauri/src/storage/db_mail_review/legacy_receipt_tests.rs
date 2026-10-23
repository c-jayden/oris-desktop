use super::*;
#[tokio::test]
async fn adding_the_processing_ledger_preserves_old_idempotency_fingerprints() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("db")).unwrap();
    let source = Source {
        revision: 0,
        id: "mail".into(),
        name: "Fixture".into(),
        kind: "mail".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: false,
        token_hint: None,
        created_at: 1,
        config: serde_json::to_value(MailConfig {
            id: "mail".into(),
            host: "imap.example.com".into(),
            username: "fixture@example.com".into(),
            ..Default::default()
        })
        .unwrap(),
    };
    db.save_source(&source, None).await.unwrap();
    let input = Incoming {
        body: "original mail body".into(),
        event_id: Some("legacy-key".into()),
        ..Default::default()
    };
    let (old, _) = db
        .ingest(source.clone(), input.clone(), "event".into(), None, 0)
        .await
        .unwrap();
    let key = db
        .cache_mail(
            "account",
            "INBOX",
            1,
            MailMessage {
                uid: 1,
                subject: "Fixture".into(),
                from: "Fixture".into(),
                date: String::new(),
                body: "original mail body".into(),
            },
        )
        .await
        .unwrap();
    let mut updated = input;
    updated.mail_identity = Some(key.clone());
    let (retried, created) = db
        .ingest(source, updated, "event".into(), None, 0)
        .await
        .unwrap();
    assert!(!created);
    assert_eq!(retried.id, old.id);
    assert_eq!(
        db.review_item(&key)
            .await
            .unwrap()
            .notification_job
            .as_deref(),
        Some(old.id.as_str())
    );
}
