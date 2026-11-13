// Drive attempt clocks explicitly to check retry limits, leases and stale-result rejection.
use super::*;
use crate::{domain::summary_retry::FailureKind, integrations::services::SummaryResult};
async fn fixture() -> (tempfile::TempDir, Database, Job) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let source = Source {
        revision: 0,
        id: "summary-source".into(),
        name: "Fixture".into(),
        kind: "webhook".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: true,
        token_hint: None,
        config: serde_json::json!({}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    let job = db
        .ingest(
            source,
            Incoming {
                text: "Immutable original evidence".into(),
                ..Default::default()
            },
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap()
        .0;
    (dir, db, job)
}
fn summary(attempt: &SummaryAttempt) -> SummaryResult {
    SummaryResult {
        content: None,
        mail_presentations: Vec::new(),
        output_language: "zh".into(),
        text: "整理成功。".into(),
        covered_event_ids: attempt.event_ids.clone(),
    }
}
#[tokio::test]
async fn timeout_backoff_attempt_success_and_final_failure_are_durable_and_bounded() {
    let (_dir, db, job) = fixture().await;
    let mut now = now_ms() + 1;
    let first = db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    assert!(db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .is_none());
    db.fail_summary_attempt(&first, SummaryFailure::timeout(), now)
        .await
        .unwrap();
    let waiting = db.job(&job.id).await.unwrap();
    assert_eq!(waiting.status, "pending_summary");
    assert_eq!(waiting.ready_at, now + 30_000);
    assert!(waiting.error.is_some());
    assert_eq!(
        waiting.wait_reason.as_deref(),
        Some("summary_retry_scheduled")
    );
    assert!(db
        .claim_summary(&job.id, job.event_ids.clone(), waiting.ready_at - 1)
        .await
        .unwrap()
        .is_none());
    now = waiting.ready_at;
    let second = db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    let running = db.job(&job.id).await.unwrap();
    assert!(running.error.is_none());
    assert_eq!(running.wait_reason.as_deref(), Some("summary_in_progress"));
    assert_eq!(second.number, 2);
    db.fail_summary_attempt(&second, SummaryFailure::timeout(), now)
        .await
        .unwrap();
    assert_eq!(db.job(&job.id).await.unwrap().ready_at, now + 120_000);
    now += 120_000;
    let third = db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    db.fail_summary_attempt(&third, SummaryFailure::timeout(), now)
        .await
        .unwrap();
    let failed = db.job(&job.id).await.unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.summary_retry.attempts, 3);
    assert!(failed.text.is_empty());
    assert_eq!(failed.original_text, job.original_text);
    assert!(db
        .claim_summary(&job.id, job.event_ids.clone(), now + 1_000_000)
        .await
        .unwrap()
        .is_none());
    assert!(db.retry_job(&job.id, now).await.unwrap());
    assert!(!db.retry_job(&job.id, now).await.unwrap());
    let manual = db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(manual.number, 1);
    assert!(!db
        .save_summary_attempt(&third, summary(&third))
        .await
        .unwrap());
    assert!(db
        .save_summary_attempt(&manual, summary(&manual))
        .await
        .unwrap());
    let done = db.job(&job.id).await.unwrap();
    assert_eq!(done.status, "queued");
    assert!(done.error.is_none());
    assert!(done.wait_reason.is_none());
    assert_eq!(done.text, "整理成功。");
    assert_eq!(done.original_text, job.original_text);
    assert_eq!(db.jobs().await.unwrap().len(), 1);
}
#[tokio::test]
async fn authentication_configuration_and_rejections_stop_after_one_request() {
    for kind in [
        FailureKind::Authentication,
        FailureKind::Configuration,
        FailureKind::Rejected,
    ] {
        let (_dir, db, job) = fixture().await;
        let now = now_ms() + 1;
        let attempt = db
            .claim_summary(&job.id, job.event_ids.clone(), now)
            .await
            .unwrap()
            .unwrap();
        db.fail_summary_attempt(&attempt, SummaryFailure::new(kind, "Fixture failure"), now)
            .await
            .unwrap();
        let failed = db.job(&job.id).await.unwrap();
        assert_eq!(failed.status, "failed");
        assert_eq!(failed.summary_retry.attempts, 1);
        assert!(db
            .claim_summary(&job.id, job.event_ids.clone(), now + 900_000)
            .await
            .unwrap()
            .is_none());
    }
}
#[tokio::test]
async fn active_manual_retry_is_rejected_and_expired_attempts_cannot_overwrite_replacements() {
    let (_dir, db, job) = fixture().await;
    let now = now_ms() + 1;
    let old = db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    assert!(db.retry_job(&job.id, now).await.is_err());
    assert!(db.retry_job(&job.id, now + ATTEMPT_LEASE_MS).await.unwrap());
    let current = db
        .claim_summary(&job.id, job.event_ids.clone(), now + ATTEMPT_LEASE_MS)
        .await
        .unwrap()
        .unwrap();
    assert!(!db
        .fail_summary_attempt(&old, SummaryFailure::timeout(), now + ATTEMPT_LEASE_MS)
        .await
        .unwrap());
    assert!(!db.save_summary_attempt(&old, summary(&old)).await.unwrap());
    assert!(db
        .save_summary_attempt(&current, summary(&current))
        .await
        .unwrap());
    assert!(!db
        .save_summary_attempt(&current, summary(&current))
        .await
        .unwrap());
}
#[tokio::test]
async fn restart_recovers_claims_without_resetting_budget_and_legacy_errors_require_manual_recovery(
) {
    let (dir, db, job) = fixture().await;
    let now = now_ms() + 1;
    db.claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    let reopened = Database::open(&dir.path().join("db")).unwrap();
    reopened.recover().await.unwrap();
    let recovered = reopened.job(&job.id).await.unwrap();
    assert_eq!(recovered.summary_retry.attempts, 1);
    assert!(recovered.summary_retry.attempt_id.is_none());
    assert_eq!(
        recovered.wait_reason.as_deref(),
        Some("summary_retry_scheduled")
    );
    db.edit_job(&job.id, |job| {
        job.summary_retry = SummaryRetry::default();
        job.error = Some("Provider request timed out; it was not automatically retried".into());
        Ok(())
    })
    .await
    .unwrap();
    reopened.recover().await.unwrap();
    assert_eq!(reopened.job(&job.id).await.unwrap().status, "failed");
    assert_eq!(
        reopened.job(&job.id).await.unwrap().summary_retry.attempts,
        0
    );
    reopened.begin_backlog().await.unwrap();
    assert!(reopened.prepare_briefings().await.unwrap().is_empty());
}
#[tokio::test]
async fn retry_budget_survives_backlog_and_completed_messages_never_reenter_the_queue() {
    let (_dir, db, job) = fixture().await;
    let now = now_ms() + 1;
    let attempt = db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    db.fail_summary_attempt(
        &attempt,
        SummaryFailure::new(FailureKind::Authentication, "Provider returned HTTP 401"),
        now,
    )
    .await
    .unwrap();
    db.begin_backlog().await.unwrap();
    assert!(db.prepare_briefings().await.unwrap().is_empty());
    assert_eq!(db.job(&job.id).await.unwrap().status, "failed");
    db.retry_job(&job.id, now).await.unwrap();
    let attempt = db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    db.save_summary_attempt(&attempt, summary(&attempt))
        .await
        .unwrap();
    db.complete_job(&job.id).await.unwrap();
    assert!(db.retry_job(&job.id, now).await.is_err());
    assert_eq!(db.jobs().await.unwrap().len(), 1);
}
#[tokio::test]
async fn independent_jobs_can_be_in_flight_and_finish_without_waiting_for_a_slow_job() {
    let (_dir, db, first) = fixture().await;
    let source = db.source(&first.source_id).await.unwrap();
    let second = db
        .ingest(
            source,
            Incoming {
                text: "Second independent update".into(),
                ..Default::default()
            },
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap()
        .0;
    let now = now_ms() + 1;
    let slow = db
        .claim_summary(&first.id, first.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    let fast = db
        .claim_summary(&second.id, second.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    assert!(db
        .save_summary_attempt(&fast, summary(&fast))
        .await
        .unwrap());
    assert_eq!(db.job(&second.id).await.unwrap().status, "queued");
    assert_eq!(
        db.job(&first.id)
            .await
            .unwrap()
            .summary_retry
            .attempt_id
            .as_deref(),
        Some(slow.token.as_str())
    );
}
#[tokio::test]
async fn an_abandoned_worker_lease_expires_without_resetting_the_attempt_budget() {
    let (_dir, db, job) = fixture().await;
    let now = now_ms() + 1;
    let abandoned = db
        .claim_summary(&job.id, job.event_ids.clone(), now)
        .await
        .unwrap()
        .unwrap();
    assert!(db
        .claim_summary(&job.id, job.event_ids.clone(), now + ATTEMPT_LEASE_MS)
        .await
        .unwrap()
        .is_none());
    let waiting = db.job(&job.id).await.unwrap();
    assert_eq!(waiting.summary_retry.attempts, 1);
    assert!(waiting.summary_retry.attempt_id.is_none());
    assert!(!db
        .save_summary_attempt(&abandoned, summary(&abandoned))
        .await
        .unwrap());
    let next = db
        .claim_summary(&job.id, job.event_ids.clone(), waiting.ready_at)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next.number, 2);
}
#[test]
fn throttling_respects_bounded_server_backoff() {
    let mut failure = SummaryFailure::new(FailureKind::RateLimited, "Provider returned HTTP 429");
    failure.retry_after_seconds = Some(9999);
    assert_eq!(retry_delay_ms(1, &failure), Some(300_000));
    assert_eq!(retry_delay_ms(3, &failure), None);
}

#[tokio::test]
async fn summary_finishing_after_ttl_does_not_enter_playback_queue() {
    let (_dir, db, job) = fixture().await;
    let attempt = db
        .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 1)
        .await
        .unwrap()
        .unwrap();
    db.edit_job(&job.id, |j| {
        j.expires_at = Some(now_ms() - 1);
        Ok(())
    })
    .await
    .unwrap();
    assert!(!db
        .save_summary_attempt(&attempt, summary(&attempt))
        .await
        .unwrap());
    assert_eq!(db.job(&job.id).await.unwrap().status, "expired");
}
