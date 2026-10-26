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
            if notification_policy::has_private(c, &job)?
                || job.status != "pending_summary"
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
                && (job.status != "interrupted" || job.speech.parts.is_empty())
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
            job.wait_reason = Some("summary_retry_requested".into());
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
#[path = "db_summary/tests.rs"]
mod tests;
