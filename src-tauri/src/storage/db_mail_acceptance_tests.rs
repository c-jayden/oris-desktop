// Verify mail filtering, code handling and ledger reuse using synthetic mail records.
use super::*;
use crate::{
    domain::{
        mail_policy::{self, Purpose},
        mail_review::{parse_analysis, Analysis, ReviewRun},
    },
    integrations::mail::MailMessage,
};
fn source() -> Source {
    Source {
        revision: 0,
        id: "mail".into(),
        name: "Fixture mailbox".into(),
        kind: "mail".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: false,
        token_hint: None,
        created_at: 1,
        config: serde_json::json!({"host":"imap.example.test","username":"fixture@example.test","port":993,"mailbox":"INBOX"}),
    }
}
fn run(id: &str, total: usize) -> ReviewRun {
    ReviewRun {
        output_language: "zh".into(),
        id: id.into(),
        source_id: "mail".into(),
        source_name: "Fixture".into(),
        account_label: "Fixture".into(),
        account: "account".into(),
        mailbox: "INBOX".into(),
        uid_validity: 1,
        from: "2026-10-01".into(),
        through: "2026-10-16".into(),
        state: "ready".into(),
        total,
        completed: 0,
        failed: 0,
        error: None,
        created_at: 1,
        updated_at: 1,
        attempt: String::new(),
        model: String::new(),
    }
}
fn mail(uid: u32, subject: &str, body: &str) -> MailMessage {
    MailMessage {
        uid,
        subject: subject.into(),
        from: "Example <sender@example.test>".into(),
        date: "2026-10-16T04:00:00Z".into(),
        body: body.into(),
    }
}
fn analysis(category: &str, reason: &str, evidence: &str) -> Analysis {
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
        category: category.into(),
        summary: evidence.into(),
        reason: reason.into(),
        evidence: evidence.into(),
        deadline: None,
    }
}
async fn analyzed(db: &Database, run: &ReviewRun, message: MailMessage, a: Analysis) -> String {
    let key = db
        .cache_mail(&run.account, &run.mailbox, run.uid_validity, message)
        .await
        .unwrap();
    assert!(db.claim_mail(&key, &run.id).await.unwrap());
    db.finish_mail(&key, &run.id, Ok(a)).await.unwrap();
    key
}
#[tokio::test]
async fn history_requires_started_work_and_deduplicates_exact_scopes_without_deleting_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let draft = run("draft", 1);
    db.create_review(draft.clone(), vec![1]).await.unwrap();
    assert!(db.review_history().await.unwrap().is_empty());
    assert!(db.review("draft").await.is_ok());
    db.queue_review("draft").await.unwrap();
    assert_eq!(db.review_history().await.unwrap().len(), 1);
    db.cancel_review("draft").await.unwrap();
    assert_eq!(db.review_history().await.unwrap()[0].state, "cancelled");
    let mut legacy = run("legacy", 1);
    legacy.state = "completed".into();
    legacy.completed = 1;
    legacy.updated_at = 5;
    db.create_review(legacy, vec![1]).await.unwrap();
    assert_eq!(db.review_history().await.unwrap().len(), 1);
    let old = run("old-ready-with-real-analysis", 1);
    db.create_review(old.clone(), vec![2]).await.unwrap();
    analyzed(
        &db,
        &old,
        mail(2, "Update", "Useful update"),
        analysis("important", "Useful update", "Useful update"),
    )
    .await;
    assert!(db.review_started(&old.id).await.unwrap());
    let expanded = run("checked-only", 2);
    db.create_review(expanded.clone(), vec![2, 3])
        .await
        .unwrap();
    assert!(!db.review_started(&expanded.id).await.unwrap());
    assert!(db.reuse_review_results(&expanded.id).await.is_err());
    let reuse = run("reuse-only", 1);
    db.create_review(reuse.clone(), vec![2]).await.unwrap();
    assert!(!db.review_started(&reuse.id).await.unwrap());
    let reused = db.reuse_review_results(&reuse.id).await.unwrap();
    assert_eq!(reused.state, "completed");
    assert!(db.review_started(&reuse.id).await.unwrap());
    assert_eq!(db.review_history().await.unwrap().len(), 2);
    assert!(db.review("checked-only").await.is_ok());
}
#[tokio::test]
async fn primary_results_skip_known_promotions_across_pages_but_keep_low_and_mixed_account_items() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = Database::open(&path).unwrap();
    let r = run("results", 55);
    db.create_review(r.clone(), (1..=55).collect())
        .await
        .unwrap();
    for uid in 1..=55 {
        let body = if uid == 3 {
            "促销内容。您的申请通过，请完成账户设置。"
        } else if uid == 2 {
            "一般产品更新，无需操作。"
        } else if uid == 1 {
            "普通业务进度。"
        } else {
            "欢迎体验新功能。"
        };
        let reason = if uid <= 2 {
            "一般信息"
        } else {
            "这是一封营销邮件"
        };
        analyzed(
            &db,
            &r,
            mail(uid, &format!("Mail {uid}"), body),
            analysis("low", reason, body),
        )
        .await;
    }
    let items = db.review_page(&r.id, None, None).await.unwrap();
    assert_eq!(
        items.iter().map(|i| i.uid).collect::<Vec<_>>(),
        vec![3, 2, 1]
    );
    let raw_count: i64 = db
        .call(|c| {
            c.query_row("SELECT COUNT(*) FROM mail_ledger", [], |r| r.get(0))
                .map_err(error)
        })
        .await
        .unwrap();
    assert_eq!(raw_count, 55);
    let reopened = Database::open(&path).unwrap();
    assert_eq!(
        reopened.review_page(&r.id, None, None).await.unwrap().len(),
        3
    );
}
#[tokio::test]
async fn existing_queued_mail_is_filtered_without_reanalysis_or_erasing_original_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let s = source();
    db.save_source(&s, None).await.unwrap();
    let r = run("existing", 2);
    db.create_review(r.clone(), vec![1, 2]).await.unwrap();
    let m = mail(1, "探索新功能", "欢迎体验新功能。");
    let key = db
        .cache_mail("account", "INBOX", 1, m.clone())
        .await
        .unwrap();
    let (job, _) = db
        .ingest(
            s.clone(),
            Incoming {
                mail_identity: Some(key.clone()),
                title: m.subject.clone(),
                body: format!("发件人：{}\n{}", m.from, m.body),
                conversation_id: "same".into(),
                ..Default::default()
            },
            "event".into(),
            Some("one".into()),
            30,
        )
        .await
        .unwrap();
    let useful = mail(2, "账户审核结果", "您的申请通过，请完成账户设置。");
    let useful_key = db
        .cache_mail("account", "INBOX", 1, useful.clone())
        .await
        .unwrap();
    let (merged, _) = db
        .ingest(
            s,
            Incoming {
                mail_identity: Some(useful_key),
                title: useful.subject.clone(),
                body: format!("发件人：{}\n{}", useful.from, useful.body),
                conversation_id: "same".into(),
                ..Default::default()
            },
            "event".into(),
            Some("two".into()),
            30,
        )
        .await
        .unwrap();
    assert_eq!(job.id, merged.id);
    analyzed(
        &db,
        &r,
        m,
        analysis("low", "产品功能营销邮件", "欢迎体验新功能。"),
    )
    .await;
    analyzed(
        &db,
        &r,
        useful,
        analysis(
            "important",
            "账户状态变化",
            "您的申请通过，请完成账户设置。",
        ),
    )
    .await;
    let projected = db.job(&job.id).await.unwrap();
    assert!(projected.text.is_empty());
    assert!(!projected.text.contains("欢迎体验"));
    assert_eq!(projected.summary_mode.as_deref(), Some("filtered"));
    let raw = db.call(move |c| job_from(c, &job.id)).await.unwrap();
    assert!(raw.original_text.contains("欢迎体验"));
    assert!(raw.text.is_empty());
    let events = db.job_events(&raw).await.unwrap();
    assert_eq!(events.len(), 1);
    assert!(events[0].body.contains("申请通过"));
    db.call(|c| {
        c.execute("UPDATE mail_ledger SET synced_at=0", [])
            .map(|_| ())
            .map_err(error)
    })
    .await
    .unwrap();
    db.prune(0).await.unwrap();
    let retained = db.job(&raw.id).await.unwrap();
    assert!(retained.text.is_empty());
    assert!(!retained.text.contains("欢迎体验"));
    assert_eq!(db.review_page(&r.id, None, None).await.unwrap().len(), 1);
}
#[tokio::test]
async fn synthetic_ai_code_to_durable_delivery_never_replays_or_persists_an_extracted_code() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = Database::open(&path).unwrap();
    let m = mail(1, "登录验证", "请使用验证码：482916。有效期5分钟。");
    let key = db
        .cache_mail("account", "INBOX", 1, m.clone())
        .await
        .unwrap();
    let (a, b) = tokio::join!(db.claim_live_mail(&key), db.claim_live_mail(&key));
    assert_eq!(usize::from(a.unwrap().0) + usize::from(b.unwrap().0), 1);
    let reply = serde_json::json!({"category":"action","summary":"请验证登录","reason":"一次性验证","evidence":"验证码","deadline":null,"purpose":{"kind":"verification_code","evidence":"验证码","substantive_notice":false},"verification":{"code":"482916","evidence":"请使用验证码：482916。","valid_for_seconds":300,"expiry_evidence":"有效期5分钟","expired":false}});
    let a = parse_analysis(&reply.to_string(), &m).unwrap();
    let now = chrono::DateTime::parse_from_rfc3339("2026-10-16T04:01:00Z")
        .unwrap()
        .timestamp_millis();
    let code = mail_policy::fresh_code(&m, a.verification.as_ref().unwrap(), now).unwrap();
    assert_eq!(code.code, "482916");
    assert!(!serde_json::to_string(&a).unwrap().contains("482916"));
    db.finish_live_mail(&key, "verification", Some(a))
        .await
        .unwrap();
    assert_eq!(
        db.claim_live_mail(&key).await.unwrap(),
        (false, "verification".into())
    );
    let reopened = Database::open(&path).unwrap();
    assert_eq!(
        reopened.claim_live_mail(&key).await.unwrap(),
        (false, "verification".into())
    );
    let item = reopened.review_item(&key).await.unwrap();
    assert!(item.message.unwrap().body.contains("482916"));
    assert!(item.analysis.unwrap().verification.is_none());
    if let Ok(path) = std::env::var("ORIS_CODE_FIXTURE_OUTPUT") {
        std::fs::write(path,serde_json::json!({"id":"validated-synthetic","source":m.from,"subject":"登录验证 · 合成样本","code":code.code,"expires_at":code.expires_at,"fixture_now":now}).to_string()).unwrap();
    }
}
#[tokio::test]
async fn historical_code_analysis_and_interrupted_claims_cannot_become_new_clipboard_events() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let r = run("history", 1);
    db.create_review(r.clone(), vec![1]).await.unwrap();
    let m = mail(1, "旧验证码", "请使用验证码：482916。");
    let mut a = analysis("low", "一次性验证码", "验证码");
    a.purpose = Some(Purpose {
        kind: "verification_code".into(),
        evidence: "验证码".into(),
        substantive_notice: false,
    });
    let key = analyzed(&db, &r, m, a).await;
    assert_eq!(
        db.claim_live_mail(&key).await.unwrap(),
        (false, "verification".into())
    );
    let other = db
        .cache_mail("account", "INBOX", 1, mail(2, "New", "验证码：731842"))
        .await
        .unwrap();
    assert!(db.claim_live_mail(&other).await.unwrap().0);
    assert_eq!(
        db.claim_live_mail(&other).await.unwrap(),
        (false, "processing".into())
    );
}
#[tokio::test]
async fn unreadable_legacy_classification_is_retained_for_retry_without_blocking_startup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = Database::open(&path).unwrap();
    let r = run("legacy-format", 1);
    db.create_review(r.clone(), vec![1]).await.unwrap();
    let key = db
        .cache_mail("account", "INBOX", 1, mail(1, "业务邮件", "请核对账户状态"))
        .await
        .unwrap();
    let saved = key.clone();
    db.call(move|c|c.execute("UPDATE mail_ledger SET analysis_state='done',analysis_json='{\"unsupported\":true}',summary_owner='legacy-format' WHERE key=?1",[saved]).map(|_|()).map_err(error)).await.unwrap();
    let reopened = Database::open(&path).unwrap();
    let items = reopened.review_page(&r.id, None, None).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].state, "failed");
    assert!(items[0].analysis.is_none());
    assert_eq!(items[0].message.as_ref().unwrap().body, "请核对账户状态");
    assert_eq!(
        reopened.claim_live_mail(&key).await.unwrap(),
        (false, "uncertain".into())
    );
    assert!(reopened.queue_review(&r.id).await.is_ok());
    let original: String = reopened
        .call(move |c| {
            c.query_row(
                "SELECT analysis_json FROM mail_ledger WHERE key=?1",
                [key],
                |row| row.get(0),
            )
            .map_err(error)
        })
        .await
        .unwrap();
    assert!(original.contains("unsupported"));
}
