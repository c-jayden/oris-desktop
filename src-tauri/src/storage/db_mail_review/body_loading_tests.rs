use super::*;
#[tokio::test]
async fn metadata_and_on_demand_body_are_independent_of_analysis_and_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let run = ReviewRun {
        output_language: "zh".into(),
        id: "body-run".into(),
        source_id: "mail".into(),
        source_name: "Fixture".into(),
        account_label: "fixture".into(),
        from: "2026-10-01".into(),
        through: "2026-10-15".into(),
        account: "account".into(),
        mailbox: "INBOX".into(),
        uid_validity: 10,
        state: "ready".into(),
        total: 1,
        completed: 0,
        failed: 0,
        error: None,
        created_at: 1,
        updated_at: 1,
        attempt: String::new(),
        model: String::new(),
    };
    db.create_review(run.clone(), vec![82]).await.unwrap();
    db.set_meta("mail_cursor:fixture", "unchanged")
        .await
        .unwrap();
    let mut header = MailMessage {
        uid: 82,
        subject: "真实标题".into(),
        from: "sender@example.test".into(),
        date: "2026-10-15".into(),
        body: String::new(),
    };
    db.cache_review_headers(run.clone(), vec![header.clone()], vec![82])
        .await
        .unwrap();
    let key = identity("account", "INBOX", 10, 82);
    let item = db.review_item(&key).await.unwrap();
    assert_eq!(item.header.unwrap().subject, "真实标题");
    assert!(item.message.is_none());
    assert_eq!(item.body_state, "not_loaded");
    assert_eq!(item.state, "pending");
    db.set_review_body(&run.id, &key, Err("fixture network error".into()))
        .await
        .unwrap();
    assert_eq!(db.review_item(&key).await.unwrap().body_state, "failed");
    header.body = "只读正文".into();
    db.set_review_body(&run.id, &key, Ok(Some(header.clone())))
        .await
        .unwrap();
    let item = db.review_item(&key).await.unwrap();
    assert_eq!(item.message.unwrap().body, "只读正文");
    assert_eq!(item.body_state, "loaded");
    assert_eq!(item.state, "pending");
    assert!(item.analysis.is_none());
    assert_eq!(
        db.meta("mail_cursor:fixture").await.unwrap().as_deref(),
        Some("unchanged")
    );
    assert!(db.jobs().await.unwrap().is_empty());
    db.set_review_body(&run.id, &key, Ok(None)).await.unwrap();
    assert_eq!(db.review_item(&key).await.unwrap().body_state, "missing");
    db.clear_history().await.unwrap();
    assert!(db
        .set_review_body(&run.id, &key, Ok(Some(header)))
        .await
        .is_err());
    assert!(db.review_item(&key).await.unwrap().message.is_none());
}
