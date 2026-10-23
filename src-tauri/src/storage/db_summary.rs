// Durable attempt ownership prevents duplicate requests and stale result writes.
use super::*;
use crate::domain::summary_retry::{
    retry_delay_ms, SummaryAttempt, SummaryFailure, SummaryRetry, ATTEMPT_LEASE_MS, MAX_ATTEMPTS,
};

pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS mail_summary_inputs(job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,message_json TEXT NOT NULL,refreshed_at INTEGER NOT NULL,PRIMARY KEY(job_id,event_id));").map_err(error)
}

fn record_failure(job: &mut Job, failure: SummaryFailure, now: i64) {
    job.summary_retry.attempt_id = None;
    job.summary_retry.started_at = None;
    job.summary_retry.failure_kind = Some(failure.kind.name().into());
    let delay = retry_delay_ms(job.summary_retry.attempts, &failure);
    job.error = Some(failure.message);
    if let Some(delay) = delay {
        job.status = "pending_summary".into();
        job.wait_reason = Some("summary_retry_scheduled".into());
        job.ready_at = now.saturating_add(delay);
    } else {
        job.status = "failed".into();
        job.wait_reason = Some(
            if failure.kind.retryable() {
                "summary_retry_exhausted"
            } else {
                "summary_needs_attention"
            }
            .into(),
        );
    }
    job.updated_at = now;
}
impl Database {
    pub async fn claim_summary(
        &self,
        id: &str,
        expected_events: Vec<String>,
        now: i64,
    ) -> Result<Option<SummaryAttempt>, String> {
        let id = id.to_owned();
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if job.status != "pending_summary"
                || job.handled
                || job.event_ids != expected_events
                || job.ready_at > now
            {
                return Ok(None);
            }
            if job.summary_retry.mail_reload_id.is_some() {
                return Ok(None);
            }
            if job.summary_retry.attempt_id.is_some() {
                if job
                    .summary_retry
                    .started_at
                    .is_none_or(|at| now.saturating_sub(at) >= ATTEMPT_LEASE_MS)
                {
                    record_failure(&mut job, SummaryFailure::timeout(), now);
                    write_job(c, &job)?;
                }
                return Ok(None);
            }
            if job.summary_retry.attempts >= MAX_ATTEMPTS {
                record_failure(&mut job, SummaryFailure::timeout(), now);
                write_job(c, &job)?;
                return Ok(None);
            }
            job.summary_retry.attempts += 1;
            let token = uuid::Uuid::new_v4().to_string();
            job.summary_retry.attempt_id = Some(token.clone());
            job.summary_retry.started_at = Some(now);
            job.summary_retry.failure_kind = None;
            job.error = None;
            job.wait_reason = Some("summary_in_progress".into());
            job.updated_at = now;
            let attempt = SummaryAttempt {
                job_id: id,
                event_ids: job.event_ids.clone(),
                token,
                number: job.summary_retry.attempts,
            };
            write_job(c, &job)?;
            Ok(Some(attempt))
        })
        .await
    }
    pub async fn fail_summary_attempt(
        &self,
        attempt: &SummaryAttempt,
        failure: SummaryFailure,
        now: i64,
    ) -> Result<bool, String> {
        let attempt = attempt.clone();
        self.call(move |c| {
            let mut job = job_from(c, &attempt.job_id)?;
            if job.status != "pending_summary"
                || job.handled
                || job.event_ids != attempt.event_ids
                || job.summary_retry.attempt_id.as_deref() != Some(&attempt.token)
            {
                return Ok(false);
            }
            record_failure(&mut job, failure, now);
            write_job(c, &job)?;
            Ok(true)
        })
        .await
    }
    pub async fn retry_job(&self, id: &str, now: i64) -> Result<bool, String> {
        let id = id.to_owned();
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if job.handled || job.terminal() || job.deleted {
                return Err("已处理或结束的记录不能重试，请使用重播".into());
            }
            if job.summary_retry.mail_reload_id.is_some() {
                return Err("正在重新读取原文，请稍候".into());
            }
            if job.summary_retry.attempt_id.is_some()
                && job
                    .summary_retry
                    .started_at
                    .is_some_and(|at| now.saturating_sub(at) < ATTEMPT_LEASE_MS)
            {
                return Err("AI 正在整理，请等待本次请求结束".into());
            }
            if job.status == "pending_summary"
                && job.summary_retry.attempt_id.is_none()
                && job.error.is_none()
            {
                return Ok(false);
            }
            if job.status != "failed"
                && job.status != "pending_summary"
                && !(job.status == "interrupted" && !job.speech.parts.is_empty())
            {
                return Err("当前状态不能重试".into());
            }
            job.status = if job.text.is_empty()
                && matches!(job.kind.as_str(), "event" | "briefing" | "webhook_batch")
            {
                "pending_summary"
            } else {
                "queued"
            }
            .into();
            job.summary_retry = SummaryRetry::default();
            job.error = None;
            job.wait_reason = None;
            job.ready_at = now;
            job.updated_at = now;
            write_job(c, &job)?;
            Ok(true)
        })
        .await
    }
    pub(super) fn recover_summary_jobs(c: &Connection) -> Result<(), String> {
        let jobs: Vec<Job> = list_json(
            c,
            "SELECT data FROM jobs WHERE status IN ('pending_summary','failed')",
        )?;
        for mut job in jobs {
            if job.summary_retry.mail_reload_id.take().is_some() {
                job.summary_retry.mail_reload_started_at = None;
                job.summary_retry.mail_reload_error = Some("上次原文重读已中断，请重试".into());
                job.status = "failed".into();
                job.wait_reason = Some("summary_needs_attention".into());
                job.summary_retry.failure_kind = Some("mail_read".into());
                write_job(c, &job)?;
            } else if job.summary_retry.attempt_id.is_some() {
                record_failure(&mut job, SummaryFailure::timeout(), now_ms());
                write_job(c, &job)?;
            } else if job.status == "pending_summary"
                && job.error.is_some()
                && job.summary_retry.attempts == 0
                && matches!(job.kind.as_str(), "event" | "briefing" | "webhook_batch")
            {
                // Old releases retried these errors forever. Start no fresh paid
                // cycle on upgrade; expose explicit recovery on the same record.
                job.status = "failed".into();
                job.wait_reason = Some("summary_needs_attention".into());
                job.summary_retry.failure_kind = Some("legacy_failure".into());
                write_job(c, &job)?;
            }
        }
        Ok(())
    }
}

impl Database {
    pub async fn expire_mail_recoveries(&self, now: i64) -> Result<(), String> {
        self.call(move|c|{
            let jobs:Vec<Job>=list_json(c,"SELECT data FROM jobs WHERE status IN ('pending_summary','failed') AND json_extract(data,'$.summary_retry.mail_reload_id') IS NOT NULL")?;
            for mut job in jobs {if job.summary_retry.mail_reload_started_at.is_none_or(|at|now.saturating_sub(at)>=ATTEMPT_LEASE_MS){
                job.summary_retry.mail_reload_id=None;job.summary_retry.mail_reload_started_at=None;job.summary_retry.mail_reload_error=Some("原文重读已超时或中断，请重试".into());job.summary_retry.failure_kind=Some("mail_read".into());job.status="failed".into();job.wait_reason=Some("summary_needs_attention".into());job.error=Some("原文重读失败，未发起新的 AI 请求".into());write_job(c,&job)?;
            }}Ok(())
        }).await
    }
    pub async fn begin_mail_recovery(
        &self,
        job_id: &str,
        event_id: &str,
        now: i64,
    ) -> Result<crate::domain::summary_retry::MailRecoveryClaim, String> {
        use crate::domain::summary_retry::MailRecoveryClaim;
        let job_id = job_id.to_owned();
        let event_id = event_id.to_owned();
        self.call(move |c| {
            let mut job = job_from(c, &job_id)?;
            if job.handled
                || job.deleted
                || !matches!(job.status.as_str(), "pending_summary" | "failed" | "queued")
                || job
                    .speech
                    .parts
                    .iter()
                    .take(job.speech.next)
                    .any(|part| !part.welcome)
                || !matches!(job.kind.as_str(), "event" | "briefing")
            {
                return Err("此记录无需重新整理；已播报或处理的消息不会重新入队".into());
            }
            if job.summary_retry.mail_reload_id.is_some() {
                return Err("正在重新读取原文，请稍候".into());
            }
            if job.summary_retry.attempt_id.is_some()
                && job
                    .summary_retry
                    .started_at
                    .is_some_and(|at| now.saturating_sub(at) < ATTEMPT_LEASE_MS)
            {
                return Err("AI 正在整理，请等待本次请求结束".into());
            }
            if !job.event_ids.contains(&event_id) {
                return Err("消息不属于此播报记录".into());
            }
            let raw: String = c
                .query_row("SELECT data FROM events WHERE id=?1", [&event_id], |r| {
                    r.get(0)
                })
                .map_err(error)?;
            let event: EventRecord = decode(raw)?;
            let key = event
                .mail_identity
                .ok_or("旧邮件缺少服务器定位信息，请在邮箱中查看")?;
            let token = uuid::Uuid::new_v4().to_string();
            job.summary_retry.attempt_id = None;
            job.summary_retry.started_at = None;
            job.summary_retry.mail_reload_id = Some(token.clone());
            job.summary_retry.mail_reload_started_at = Some(now);
            job.summary_retry.mail_reload_error = None;
            job.wait_reason = Some("mail_refresh_in_progress".into());
            job.updated_at = now;
            let claim = MailRecoveryClaim {
                job_id,
                event_id,
                token,
                event_ids: job.event_ids.clone(),
                mail_key: key,
                text_snapshot: job.text.clone(),
            };
            job.status = "pending_summary".into();
            write_job(c, &job)?;
            Ok(claim)
        })
        .await
    }
    pub async fn finish_mail_recovery(
        &self,
        claim: &crate::domain::summary_retry::MailRecoveryClaim,
        message: crate::integrations::mail::MailMessage,
        now: i64,
    ) -> Result<bool, String> {
        let claim = claim.clone();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;let mut job=job_from(&tx,&claim.job_id)?;
            if job.summary_retry.mail_reload_id.as_deref()!=Some(&claim.token) || job.handled || job.deleted || job.event_ids!=claim.event_ids || job.text!=claim.text_snapshot || !matches!(job.status.as_str(),"pending_summary"|"failed"|"queued") || job.speech.parts.iter().take(job.speech.next).any(|p|!p.welcome){return Ok(false);}
            let (account,validity,uid):(String,u32,u32)=tx.query_row("SELECT account,uid_validity,uid FROM mail_ledger WHERE key=?1",[&claim.mail_key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(error)?;
            let raw:String=tx.query_row("SELECT s.data FROM sources s JOIN events e ON e.source_id=s.id WHERE e.id=?1",[&claim.event_id],|r|r.get(0)).map_err(error)?;
            let source:Source=decode(raw)?;let config:MailConfig=serde_json::from_value(source.config).map_err(error)?;
            if source.kind!="mail" || crate::domain::mail_review::account(&config)!=account || crate::domain::mail_review::identity(&account,&config.mailbox,validity,uid)!=claim.mail_key {return Err("邮箱账号或文件夹已改变，请重新检查范围".into());}
            if message.uid!=uid || !crate::integrations::mail::body_usable(&message){return Err("重读的邮件身份或正文不可用，未发起 AI 整理".into());}
            tx.execute("INSERT INTO mail_summary_inputs(job_id,event_id,message_json,refreshed_at) VALUES(?1,?2,?3,?4) ON CONFLICT(job_id,event_id) DO UPDATE SET message_json=excluded.message_json,refreshed_at=excluded.refreshed_at",params![claim.job_id,claim.event_id,encode(&message)?,now]).map_err(error)?;
            job.status="pending_summary".into();job.summary_retry=SummaryRetry::default();job.error=None;job.wait_reason=Some("summary_queued_after_reload".into());job.ready_at=now;job.updated_at=now;job.text.clear();job.mail_presentations.clear();job.summary_event_ids.clear();job.summary_mode=None;job.output_language.clear();job.content=Default::default();job.speech=Default::default();
            write_job(&tx,&job)?;tx.commit().map_err(error)?;Ok(true)
        }).await
    }
    pub async fn fail_mail_recovery(
        &self,
        claim: &crate::domain::summary_retry::MailRecoveryClaim,
        failure: String,
        now: i64,
    ) -> Result<(), String> {
        let claim = claim.clone();
        self.call(move |c| {
            let mut job = job_from(c, &claim.job_id)?;
            if job.summary_retry.mail_reload_id.as_deref() != Some(&claim.token)
                || job.handled
                || job.deleted
                || !matches!(job.status.as_str(), "pending_summary" | "failed")
            {
                return Ok(());
            }
            job.summary_retry.mail_reload_id = None;
            job.summary_retry.mail_reload_started_at = None;
            job.summary_retry.mail_reload_error = Some(failure);
            job.summary_retry.failure_kind = Some("mail_read".into());
            job.status = "failed".into();
            job.error = Some("原文重读失败，未发起新的 AI 请求".into());
            job.wait_reason = Some("summary_needs_attention".into());
            job.updated_at = now;
            write_job(c, &job)
        })
        .await
    }
    pub async fn summary_events(&self, job: &Job) -> Result<(Vec<EventRecord>, bool), String> {
        let mut events = self.job_events(job).await?;
        let job_id = job.id.clone();
        self.call(move|c|{
            let mut refreshed=false;
            for event in &mut events {
                let raw:Option<String>=c.query_row("SELECT message_json FROM mail_summary_inputs WHERE job_id=?1 AND event_id=?2",params![job_id,event.id],|r|r.get(0)).optional().map_err(error)?;
                if let Some(raw)=raw {let message:crate::integrations::mail::MailMessage=decode(raw)?;event.mail_date=Some(message.date);event.title=message.subject;event.body=format!("发件人：{}\n{}",message.from,message.body);refreshed=true;}
                else if event.mail_date.is_none(){if let Some(key)=&event.mail_identity{event.mail_date=c.query_row("SELECT json_extract(COALESCE(header_json,message_json),'$.date') FROM mail_ledger WHERE key=?1",[key],|r|r.get::<_,Option<String>>(0)).optional().map_err(error)?.flatten();}}
            }
            Ok((events,refreshed))
        }).await
    }
}

#[cfg(test)]
mod tests {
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
    async fn authentication_configuration_and_invalid_results_stop_after_one_request() {
        for kind in [
            FailureKind::Authentication,
            FailureKind::Configuration,
            FailureKind::InvalidResponse,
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
        let mut failure =
            SummaryFailure::new(FailureKind::RateLimited, "Provider returned HTTP 429");
        failure.retry_after_seconds = Some(9999);
        assert_eq!(retry_delay_ms(1, &failure), Some(300_000));
        assert_eq!(retry_delay_ms(3, &failure), None);
    }
}
