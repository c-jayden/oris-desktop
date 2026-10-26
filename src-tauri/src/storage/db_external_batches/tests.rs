// Check that external batching preserves receipts through retries, filtering and recovery.
use super::*;
fn source(id: &str, enabled: bool, ai: bool) -> Source {
    Source {
        revision: 0,
        id: id.into(),
        name: id.into(),
        kind: "webhook".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: ai,
        token_hint: None,
        created_at: 1,
        config: serde_json::json!({"debounce_enabled":enabled,"debounce_seconds":5}),
    }
}
async fn add(db: &Database, s: &Source, key: &str, body: &str) -> (Job, bool) {
    db.ingest(
        s.clone(),
        Incoming {
            title: "Fixture".into(),
            body: body.into(),
            ..Default::default()
        },
        "event".into(),
        Some(key.into()),
        0,
    )
    .await
    .unwrap()
}
#[tokio::test]
async fn exact_speech_bypasses_event_batching_even_when_source_uses_ai() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let s = source("exact", true, true);
    db.save_source(&s, None).await.unwrap();
    let text = "Exact speech stays unchanged. 相同消息共收到2次。";
    let (job, _) = db
        .ingest(
            s,
            Incoming {
                text: text.into(),
                ..Default::default()
            },
            "speak".into(),
            Some("exact".into()),
            5,
        )
        .await
        .unwrap();
    assert_eq!(job.kind, "speak");
    assert_eq!(job.text, text);
    assert_eq!(job.status, "queued");
    assert!(db
        .claim_external_batch(now_ms() + 60_000)
        .await
        .unwrap()
        .is_none());
    db.begin_backlog().await.unwrap();
    assert!(db.prepare_briefings().await.unwrap().is_empty());
}
#[tokio::test]
async fn ai_batch_uses_one_summary_and_is_never_reclaimed_as_a_return_briefing() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let s = source("batch-ai", true, true);
    db.save_source(&s, None).await.unwrap();
    add(&db, &s, "one", "Codex 本轮处理已结束").await;
    add(&db, &s, "two", "另一个会话收到完成提醒").await;
    let batch = db
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .unwrap();
    assert!(batch.use_ai);
    assert_eq!(batch.events.len(), 2);
    let result = SummaryResult {
        content: None,
        mail_presentations: Vec::new(),
        output_language: "zh".into(),
        text: "收到 Codex 会话的处理结束提醒，请查看结果。".into(),
        covered_event_ids: batch.events.iter().map(|e| e.id.clone()).collect(),
    };
    let job = db
        .finish_external_batch(batch, Some(Ok(result)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.summary_mode.as_deref(), Some("ai"));
    assert_eq!(job.text, "收到 Codex 会话的处理结束提醒，请查看结果。");
    assert_ne!(job.text, job.original_text);
    db.begin_backlog().await.unwrap();
    assert!(db.prepare_briefings().await.unwrap().is_empty());
    assert_eq!(db.pending_jobs().await.unwrap().len(), 1);
}
#[tokio::test]
async fn opt_in_stages_before_queue_and_deduplicates_content_without_losing_distinct_messages() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let s = source("batch", true, false);
    db.save_source(&s, None).await.unwrap();
    let (first, _) = add(&db, &s, "a", "one").await;
    let (duplicate, fresh) = add(&db, &s, "a", "one").await;
    assert_eq!(first.id, duplicate.id);
    assert!(!fresh);
    let (repeat, _) = add(&db, &s, "b", "one").await;
    assert_eq!(repeat.id, first.id);
    let (different, _) = add(&db, &s, "c", "two").await;
    assert_eq!(different.id, first.id);
    assert_eq!(first.status, "buffered");
    assert!(db.jobs().await.unwrap().is_empty());
    assert_eq!(db.unspoken_count().await.unwrap(), 0);
    assert!(db.claim_external_batch(now_ms()).await.unwrap().is_none());
    let batch = db
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(batch.events.len(), 2);
    assert!(batch.events.iter().any(|e| e.body.contains("共收到2次")));
    let job = db
        .finish_external_batch(batch.clone(), None)
        .await
        .unwrap()
        .unwrap();
    assert!(job.text.is_empty());
    assert!(job.original_text.contains("one"));
    assert!(job.original_text.contains("two"));
    assert!(!job.text.contains("共收到2次"));
    assert!(job.original_text.contains("共收到2次"));
    assert_eq!(job.status, "pending_summary");
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    assert_eq!(job.event_ids.len(), 2);
    assert_eq!(job.summary_mode.as_deref(), Some("pending"));
    assert!(db
        .finish_external_batch(batch, None)
        .await
        .unwrap()
        .is_none());
    let (retried, new) = add(&db, &s, "a", "one").await;
    assert!(!new);
    assert_eq!(retried.id, job.id);
    assert!(db
        .ingest(
            s,
            Incoming {
                title: "Fixture".into(),
                body: "different".into(),
                ..Default::default()
            },
            "event".into(),
            Some("a".into()),
            0
        )
        .await
        .unwrap_err()
        .contains("IDEMPOTENCY_CONFLICT"));
}
#[tokio::test]
async fn frozen_claims_isolate_sources_and_new_arrivals_and_restart_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = Database::open(&path).unwrap();
    let a = source("a", true, true);
    let b = source("b", true, false);
    db.save_source(&a, None).await.unwrap();
    db.save_source(&b, None).await.unwrap();
    let (first, _) = add(&db, &a, "a1", "A").await;
    let (second, _) = add(&db, &b, "b1", "B").await;
    assert_ne!(first.id, second.id);
    let claimed = db
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .unwrap();
    let (new, _) = add(&db, &claimed.source, "new", "next").await;
    assert_ne!(new.id, claimed.id);
    let restarted = Database::open(&path).unwrap();
    restarted.recover_external_batches().await.unwrap();
    assert!(db
        .finish_external_batch(claimed.clone(), None)
        .await
        .unwrap()
        .is_none());
    let resumed = restarted
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(resumed.claim, claimed.claim);
    assert!(!resumed.use_ai);
    let job = restarted
        .finish_external_batch(resumed, Some(Err("fixture service unavailable".into())))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.status, "pending_summary");
    if job.source_id == "a" {
        assert!(job.error.as_deref().unwrap().contains("等待重新整理"));
        assert!(job.original_text.contains("上次合并处理中断"));
    }
    assert_eq!(restarted.jobs().await.unwrap().len(), 1);
}
#[tokio::test]
async fn policy_changes_flush_and_default_off_keeps_existing_behavior() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let mut s = source("toggle", false, false);
    db.save_source(&s, None).await.unwrap();
    add(&db, &s, "plain1", "one").await;
    add(&db, &s, "plain2", "two").await;
    assert_eq!(db.jobs().await.unwrap().len(), 2);
    s.config["debounce_enabled"] = serde_json::json!(true);
    db.save_source(&s, None).await.unwrap();
    let (held, _) = add(&db, &s, "held", "held body").await;
    assert_eq!(db.jobs().await.unwrap().len(), 2);
    s.config["debounce_enabled"] = serde_json::json!(false);
    db.save_source(&s, None).await.unwrap();
    let batch = db.claim_external_batch(now_ms()).await.unwrap().unwrap();
    assert_eq!(batch.id, held.id);
    db.finish_external_batch(batch, None).await.unwrap();
    assert_eq!(db.jobs().await.unwrap().len(), 3);
    s.config["debounce_enabled"] = serde_json::json!(true);
    db.save_source(&s, None).await.unwrap();
    add(&db, &s, "disabled", "retained").await;
    s.enabled = false;
    db.save_source(&s, None).await.unwrap();
    let batch = db.claim_external_batch(now_ms()).await.unwrap().unwrap();
    let job = db
        .finish_external_batch(batch, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.status, "pending_summary");
    assert!(job.wait_reason.unwrap().contains("已停用"));
}
#[tokio::test]
async fn maximum_wait_and_capacity_seal_batches_without_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let s = source("bounded", true, false);
    db.save_source(&s, None).await.unwrap();
    let (first, _) = add(&db, &s, "first", "first").await;
    let id = first.id.clone();
    db.call(move |c| {
        c.execute(
            "UPDATE external_batches SET first_at=?2 WHERE id=?1",
            params![id, now_ms() - 31_000],
        )
        .map(|_| ())
        .map_err(error)
    })
    .await
    .unwrap();
    let (next, _) = add(&db, &s, "second", "second").await;
    assert_ne!(first.id, next.id);
    for index in 0..25 {
        add(
            &db,
            &s,
            &format!("item-{index}"),
            &format!("distinct-{index}"),
        )
        .await;
    }
    let mut combined = String::new();
    while let Some(batch) = db.claim_external_batch(now_ms() + 120_000).await.unwrap() {
        let job = db
            .finish_external_batch(batch, None)
            .await
            .unwrap()
            .unwrap();
        combined.push_str(&job.original_text);
    }
    for index in 0..25 {
        assert!(combined.contains(&format!("distinct-{index}")));
    }
    assert!(combined.contains("first"));
    assert!(combined.contains("second"));
    assert!(db.jobs().await.unwrap().len() >= 3);
}
#[tokio::test]
async fn incomplete_ai_coverage_falls_back_and_cleared_or_expired_batches_never_reappear() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let s = source("ai", true, true);
    db.save_source(&s, None).await.unwrap();
    add(&db, &s, "one", "first original").await;
    add(&db, &s, "two", "second original").await;
    let batch = db
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .unwrap();
    let result = SummaryResult {
        content: None,
        mail_presentations: Vec::new(),
        output_language: "zh".into(),
        text: "incomplete".into(),
        covered_event_ids: vec![batch.events[0].id.clone()],
    };
    let job = db
        .finish_external_batch(batch, Some(Ok(result)))
        .await
        .unwrap()
        .unwrap();
    assert!(job.text.is_empty());
    assert!(job.original_text.contains("first original"));
    assert!(job.original_text.contains("second original"));
    assert!(job.error.unwrap().contains("未覆盖全部"));
    add(&db, &s, "clear", "clear me").await;
    let batch = db
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .unwrap();
    db.clear_history().await.unwrap();
    assert!(db
        .finish_external_batch(batch, None)
        .await
        .unwrap()
        .is_none());
    assert!(db.jobs().await.unwrap().is_empty());
    db.ingest(
        s,
        Incoming {
            body: "expired".into(),
            ttl_seconds: Some(0),
            ..Default::default()
        },
        "event".into(),
        Some("ttl".into()),
        0,
    )
    .await
    .unwrap();
    assert!(db
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .is_none());
    assert!(db.jobs().await.unwrap().is_empty());
}
#[tokio::test]
async fn successful_ai_batch_produces_one_summary_and_retains_all_originals() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let s = source("success", true, true);
    db.save_source(&s, None).await.unwrap();
    add(&db, &s, "one", "first body").await;
    add(&db, &s, "two", "second body").await;
    let batch = db
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .unwrap();
    assert!(batch.use_ai);
    let result = SummaryResult {
        content: None,
        mail_presentations: Vec::new(),
        output_language: "zh".into(),
        text: "合成批次摘要".into(),
        covered_event_ids: batch.events.iter().map(|e| e.id.clone()).collect(),
    };
    let job = db
        .finish_external_batch(batch, Some(Ok(result)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.text, "合成批次摘要");
    assert!(job.error.is_none());
    assert!(job.original_text.contains("first body"));
    assert!(job.original_text.contains("second body"));
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    assert_eq!(job.event_ids.len(), 2);
    add(&db, &s, "error", "preserved on service error").await;
    let failed = db
        .claim_external_batch(now_ms() + 6000)
        .await
        .unwrap()
        .unwrap();
    assert!(failed.use_ai);
    let fallback = db
        .finish_external_batch(failed, Some(Err("fixture service unavailable".into())))
        .await
        .unwrap()
        .unwrap();
    assert!(fallback.text.is_empty());
    assert!(fallback
        .original_text
        .contains("preserved on service error"));
    assert!(fallback
        .original_text
        .contains("fixture service unavailable"));
    assert_eq!(fallback.summary_mode.as_deref(), Some("pending"));
    assert!(fallback.error.unwrap().contains("等待重新整理"));
}
