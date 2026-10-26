// Verify review delivery receipts, replay behavior and durable recovery with synthetic mail.
use super::*;
fn run(id: &str) -> ReviewRun {
    ReviewRun {
        output_language: "zh".into(),
        id: id.into(),
        source_id: "mail".into(),
        source_name: "Fixture".into(),
        account_label: "fixture".into(),
        account: "account".into(),
        mailbox: "INBOX".into(),
        uid_validity: 1,
        from: "2026-10-01".into(),
        through: "2026-10-15".into(),
        state: "running".into(),
        total: 2,
        completed: 0,
        failed: 0,
        error: None,
        created_at: 1,
        updated_at: 1,
        attempt: "attempt".into(),
        model: "fixture".into(),
    }
}
async fn finish(db: &Database, run: &ReviewRun, uid: u32) {
    let m = MailMessage {
        uid,
        subject: "历史验证码通知".into(),
        from: "sender@example.test".into(),
        date: "2026-10-01".into(),
        body: "历史内容".into(),
    };
    let key = db
        .cache_mail(&run.account, &run.mailbox, 1, m)
        .await
        .unwrap();
    assert!(db.claim_mail(&key, &run.id).await.unwrap());
    db.finish_mail(
        &key,
        &run.id,
        Ok(Analysis {
            presentation: Some(crate::domain::model::MailPresentation {
                event_id: String::new(),
                title: "Fixture".into(),
                sender: "测试发件人".into(),
                body: "Fixture body".into(),
            }),
            output_language: "zh".into(),
            purpose: None,
            verification: None,
            basis: "headers".into(),
            fallback_reason: Some("正文不可用".into()),
            category: "important".into(),
            summary: "邮件标题包含验证码通知".into(),
            reason: "标题依据".into(),
            evidence: "历史验证码通知".into(),
            deadline: None,
        }),
    )
    .await
    .unwrap();
}
#[tokio::test]
async fn background_delivery_links_created_job_to_the_original_control_intent() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("db")).unwrap();
    let review = run("linked-delivery");
    db.create_review(review.clone(), vec![1]).await.unwrap();
    finish(&db, &review, 1).await;
    let operations::Claim::New(operation) = db
        .claim_operation("owner", "review-plan", "plan_mail_review", "fingerprint")
        .await
        .unwrap()
    else {
        panic!()
    };
    db.link_operation(&operation.id, "mail_review", &review.id, "created")
        .await
        .unwrap();
    db.finalize_review(review.clone(), "normal".into())
        .await
        .unwrap();
    let job = db.review_delivery(&review.id).await.unwrap().unwrap();
    let stored = db.owner_operation(&operation.id).await.unwrap().unwrap();
    assert!(stored
        .resources
        .iter()
        .any(|resource| resource.kind == "job"
            && resource.id == job
            && resource.relation == "result"));
    assert!(!serde_json::to_string(&stored).unwrap().contains("历史内容"));
    let request = uuid::Uuid::new_v4().to_string();
    let replay = db
        .replay_review_summary(&review.id, &request)
        .await
        .unwrap();
    let operations::Claim::New(repeated) = db
        .claim_operation(
            "owner",
            "repeated-replay",
            "replay_mail_review_summary",
            "repeat",
        )
        .await
        .unwrap()
    else {
        panic!()
    };
    let call = crate::app::context::Call {
        session: crate::app::context::Session::new(
            uuid::Uuid::new_v4(),
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        ),
        expected_settings_revision: None,
        operation_id: Some(repeated.id.clone()),
        expected_configuration: None,
    };
    assert_eq!(
        crate::app::context::CALL
            .scope(call, db.replay_review_summary(&review.id, &request))
            .await
            .unwrap(),
        replay
    );
    let stored = db.owner_operation(&repeated.id).await.unwrap().unwrap();
    assert!(stored
        .resources
        .iter()
        .any(|resource| resource.kind == "job" && resource.id == replay));
    assert!(stored
        .resources
        .iter()
        .any(|resource| resource.kind == "playback_run"));
}
#[tokio::test]
async fn completion_and_retry_share_one_persistent_queue_message() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("db");
    let db = Database::open(&path).unwrap();
    let r = run("one");
    db.create_review(r.clone(), vec![1, 2]).await.unwrap();
    finish(&db, &r, 1).await;
    let key = crate::domain::mail_review::identity("account", "INBOX", 1, 2);
    db.fail_unread_mail(&key, "fixture failure").await.unwrap();
    let (a, b) = tokio::join!(
        db.finalize_review(r.clone(), "normal".into()),
        db.finalize_review(r.clone(), "normal".into())
    );
    a.unwrap();
    b.unwrap();
    let id = db.review_delivery(&r.id).await.unwrap().unwrap();
    let first = db.job(&id).await.unwrap();
    assert_eq!(first.status, "queued");
    assert!(first.original_text.contains("旧验证码不应继续使用"));
    assert!(first.original_text.contains("仅依据标题和发件人"));
    assert!(first.text.contains("正文暂不可用"));
    assert!(!first.text.contains("来源 UID"));
    assert!(!first.text.contains("Fixture"));
    assert_eq!(db.review(&r.id).await.unwrap().state, "partial");
    db.finalize_review(r.clone(), "normal".into())
        .await
        .unwrap();
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    assert_eq!(
        db.job(&id).await.unwrap().original_text,
        first.original_text
    );
    db.edit_job(&id, |j| {
        j.status = "completed".into();
        Ok(())
    })
    .await
    .unwrap();
    finish(&db, &r, 2).await;
    db.finalize_review(r.clone(), "normal".into())
        .await
        .unwrap();
    let updated = db.job(&id).await.unwrap();
    assert_eq!(updated.text, first.text);
    assert_eq!(updated.status, "completed");
    assert!(updated.original_text.contains("已分析2封"));
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    let reopened = Database::open(&path).unwrap();
    reopened
        .finalize_review(r.clone(), "normal".into())
        .await
        .unwrap();
    assert_eq!(reopened.review_delivery(&r.id).await.unwrap(), Some(id));
    assert_eq!(reopened.jobs().await.unwrap().len(), 1);
    assert!(db.meta("mail_cursor:mail").await.unwrap().is_none());
}
#[tokio::test]
async fn unfinished_cancelled_and_all_failed_runs_do_not_claim_success_or_enqueue() {
    let temp = tempfile::tempdir().unwrap();
    let db = Database::open(&temp.path().join("db")).unwrap();
    for (id, state) in [
        ("unfinished", "running"),
        ("cancelled", "cancelled"),
        ("failed", "running"),
    ] {
        let mut r = run(id);
        r.state = state.into();
        r.account = id.into();
        db.create_review(r.clone(), vec![1]).await.unwrap();
        if id == "failed" {
            let key = crate::domain::mail_review::identity(id, "INBOX", 1, 1);
            db.fail_unread_mail(&key, "fixture").await.unwrap();
        }
        db.finalize_review(r.clone(), "normal".into())
            .await
            .unwrap();
        assert!(db.review_delivery(id).await.unwrap().is_none());
        assert_ne!(db.review(id).await.unwrap().state, "completed");
    }
    assert!(db.jobs().await.unwrap().is_empty());
}
#[tokio::test]
async fn old_scope_and_overlong_queued_review_recover_without_losing_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = Database::open(&path).unwrap();
    let r = run("legacy-language");
    db.create_review(r.clone(), vec![1, 2]).await.unwrap();
    finish(&db, &r, 1).await;
    finish(&db, &r, 2).await;
    db.finalize_review(r.clone(), "normal".into())
        .await
        .unwrap();
    let id = db.review_delivery(&r.id).await.unwrap().unwrap();
    db.edit_job(&id, |j| {
        j.text = "长".repeat(2400);
        j.status = "queued".into();
        Ok(())
    })
    .await
    .unwrap();
    db.finalize_review(r.clone(), "normal".into())
        .await
        .unwrap();
    let compact = db.job(&id).await.unwrap();
    assert!(compact.text.chars().count() <= 540);
    assert!(!compact.text.is_empty());
    db.edit_job(&id, |j| {
        j.status = "completed".into();
        j.output_language.clear();
        Ok(())
    })
    .await
    .unwrap();
    let legacy = token_hash(
        &encode(&(
            &r.account,
            "INBOX",
            r.uid_validity,
            &r.from,
            &r.through,
            vec![1_u32, 2],
        ))
        .unwrap(),
    );
    db.call(move |c| {
        c.execute(
            "UPDATE mail_review_scope_delivery SET scope_key=?1",
            [legacy],
        )
        .map_err(error)?;
        c.execute(
            "UPDATE mail_reviews SET data=json_remove(data,'$.output_language')",
            [],
        )
        .map_err(error)?;
        Ok(())
    })
    .await
    .unwrap();
    let reopened = Database::open(&path).unwrap();
    let replay = reopened
        .replay_review_summary(&r.id, &uuid::Uuid::new_v4().to_string())
        .await
        .unwrap();
    let replay = reopened.job(&replay).await.unwrap();
    assert_eq!(replay.output_language, "zh");
    assert_eq!(replay.text, compact.text);
    assert_eq!(replay.status, "queued");
}

#[test]
fn review_budget_includes_context_and_only_one_omission_note() {
    for language in ["zh", "en"] {
        let mut r = run("budget");
        r.output_language = language.into();
        let content = if language == "en" {
            "x".repeat(500)
        } else {
            "字".repeat(180)
        };
        let items: Vec<_> = (1..=25)
            .map(|uid| {
                (
                    uid,
                    MailMessage {
                        uid,
                        subject: "Title".into(),
                        from: "Sender".repeat(12),
                        date: "2026-10-01T10:00:00Z".into(),
                        body: "Evidence".into(),
                    },
                    Analysis {
                        presentation: Some(crate::domain::model::MailPresentation {
                            event_id: String::new(),
                            title: "Fixture".into(),
                            sender: "测试发件人".into(),
                            body: "Fixture body".into(),
                        }),
                        output_language: language.into(),
                        purpose: None,
                        verification: None,
                        basis: "body".into(),
                        fallback_reason: None,
                        category: "action".into(),
                        summary: content.clone(),
                        reason: "Evidence".into(),
                        evidence: "Evidence".into(),
                        deadline: None,
                    },
                )
            })
            .collect();
        let (spoken, _) = summary(&r, &items, 2);
        assert!(crate::domain::spoken::validate_length(&spoken, language, 3).is_ok());
        assert!(spoken.contains(&content));
        let tail = if language == "en" {
            "See the review for the remaining items."
        } else {
            "其余事项请查看本次回顾结果。"
        };
        assert_eq!(spoken.matches(tail).count(), 1);
    }
}
