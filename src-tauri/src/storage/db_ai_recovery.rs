//! Runtime-only recovery; offline installation preparation never reclassifies mail.
use super::*;
use crate::domain::{mail_review::Analysis, summary_retry::SummaryAttempt};

pub(super) fn unclassified(c: &Connection, job: &Job) -> Result<bool, String> {
    if !matches!(job.kind.as_str(), "event" | "briefing") {
        return Ok(false);
    }
    c.query_row("SELECT EXISTS(SELECT 1 FROM json_each(?1) ids JOIN events e ON e.id=ids.value JOIN live_mail_decisions d ON d.key=json_extract(e.data,'$.mail_identity') JOIN mail_ledger l ON l.key=d.key WHERE d.state IN ('processing','uncertain') AND (l.analysis_state<>'done' OR l.analysis_json IS NULL))", [encode(&job.event_ids)?], |row| row.get(0)).map_err(error)
}

impl Database {
    pub async fn recover_ai_work(&self) -> Result<bool, String> {
        self.call(|c| {
            let tx = c.transaction().map_err(error)?;
            let jobs: Vec<Job> = list_json(&tx, "SELECT data FROM jobs WHERE status IN ('queued','failed') AND COALESCE(json_extract(data,'$.handled'),0)=0 AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND COALESCE(json_extract(data,'$.archived'),0)=0")?;
            let mut changed = false;
            for mut job in jobs {
                if job.expires_at.is_some_and(|at| at <= now_ms()) { continue; }
                if job.status == "queued" && unclassified(&tx, &job)? {
                    job.status = "pending_summary".into();
                    job.text.clear();
                    job.speech = Default::default();
                    job.summary_retry = Default::default();
                    job.wait_reason = Some("summary_retry_requested".into());
                    job.ready_at = now_ms();
                    job.error = None;
                } else if job.status == "failed" && job.summary_retry.failure_kind.as_deref() == Some("invalid_response") && job.summary_retry.attempts < crate::domain::summary_retry::MAX_ATTEMPTS {
                    job.status = "pending_summary".into();
                    job.summary_retry.attempt_id = None;
                    job.summary_retry.started_at = None;
                    job.wait_reason = Some("summary_retry_scheduled".into());
                    job.ready_at = now_ms() + 30_000;
                } else { continue; }
                job.updated_at = now_ms();
                write_job(&tx, &job)?;
                changed = true;
            }
            tx.commit().map_err(error)?;
            Ok(changed)
        }).await
    }

    pub async fn mail_needs_classification(&self, event: &EventRecord) -> Result<bool, String> {
        let key = event.mail_identity.clone();
        self.call(move |c| c.query_row("SELECT EXISTS(SELECT 1 FROM live_mail_decisions d JOIN mail_ledger l ON l.key=d.key WHERE d.key=?1 AND d.state IN ('processing','uncertain') AND (l.analysis_state<>'done' OR l.analysis_json IS NULL))", [key], |r| r.get(0)).map_err(error)).await
    }

    pub async fn save_recovered_mail_classification(
        &self,
        attempt: &SummaryAttempt,
        event: &EventRecord,
        analysis: Analysis,
    ) -> Result<bool, String> {
        let (attempt, event) = (attempt.clone(), event.clone());
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let mut job = job_from(&tx, &attempt.job_id)?;
            if job.status != "pending_summary" || job.summary_retry.attempt_id.as_deref() != Some(&attempt.token) || job.handled || job.deleted || !job.event_ids.contains(&event.id) {
                return Err("整理任务已更新，旧分类已停止".into());
            }
            let allowed: bool = tx.query_row("SELECT COALESCE(json_extract(data,'$.enabled'),0) AND COALESCE(json_extract(data,'$.summary_enabled'),0) FROM sources WHERE id=?1", [&event.source_id], |r|r.get(0)).map_err(error)?;
            if !allowed { return Err("邮件来源已停用，旧分类已停止".into()); }
            let key = event.mail_identity.as_deref().ok_or("邮件缺少原文身份")?;
            let changed = tx.execute("UPDATE mail_ledger SET analysis_state='done',analysis_json=?2,error=NULL,summary_owner=COALESCE(summary_owner,'live') WHERE key=?1 AND analysis_state IN ('pending','failed')",params![key,encode(&analysis)?]).map_err(error)?;
            if changed == 0 {
                let ready: bool = tx.query_row("SELECT analysis_state='done' AND analysis_json IS NOT NULL FROM mail_ledger WHERE key=?1", [key], |r| r.get(0)).map_err(error)?;
                if !ready { return Err("邮件正在由其他整理任务处理，请稍后重试".into()); }
            }
            let (sender, body) = crate::domain::spoken::email_parts(&event.body).unwrap_or(("", &event.body));
            let mail = crate::integrations::mail::MailMessage { uid: 0, subject: event.title.clone(), from: sender.into(), body: body.into(), date: event.mail_date.clone().unwrap_or_default() };
            if changed > 0 {
            mail_visibility::remember(&tx, key, &analysis, Some(&mail))?;
            let kind = if crate::domain::mail_policy::is_promotion(&analysis, Some(&mail)) { "promotion" } else if crate::domain::mail_policy::is_verification_mail(&analysis, Some(&mail)) { "verification" } else { "ordinary" };
            tx.execute("UPDATE live_mail_decisions SET state=?2,updated_at=?3 WHERE key=?1",params![key,kind,now_ms()]).map_err(error)?;
            }
            let suppressed = mail_visibility::visible_event_ids(&tx, &job)?.is_empty();
            if suppressed {
                job.status = "cancelled".into();
                job.error = None;
                job.wait_reason = Some("邮件已分类过滤，原文保留在邮箱记录中".into());
                job.summary_retry.attempt_id = None;
                job.summary_retry.started_at = None;
                write_job(&tx, &job)?;
                briefings::after_job_edit(&tx, &job)?;
            }
            tx.commit().map_err(error)?;
            Ok(suppressed)
        }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        mail_policy::Purpose,
        summary_retry::{FailureKind, SummaryFailure},
    };
    use crate::integrations::mail::MailMessage;

    async fn fixture() -> (tempfile::TempDir, Database, Job, EventRecord) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let source = Source {
            revision: 0,
            id: "mail".into(),
            name: "Mail".into(),
            kind: "mail".into(),
            enabled: true,
            summary_enabled: true,
            sensitivity: "normal".into(),
            token_hint: None,
            config: serde_json::json!({"host":"imap.example.test","username":"fixture@example.test"}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let mail = MailMessage {
            uid: 1,
            subject: "Optional product invitation".into(),
            from: "Team <sender@example.test>".into(),
            date: String::new(),
            body: "Explore optional features. Your account is unchanged.".into(),
        };
        let key = db
            .cache_mail("account", "INBOX", 1, mail.clone())
            .await
            .unwrap();
        assert!(db.claim_live_mail(&key).await.unwrap().0);
        db.finish_live_mail(&key, "uncertain", None).await.unwrap();
        let job = db
            .ingest(
                source,
                Incoming {
                    title: mail.subject,
                    body: format!("发件人：{}\n{}", mail.from, mail.body),
                    mail_identity: Some(key),
                    ..Default::default()
                },
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap()
            .0;
        let event = db.job_events(&job).await.unwrap().remove(0);
        (dir, db, job, event)
    }
    fn analysis(promotion: bool) -> Analysis {
        Analysis {
            presentation: None,
            output_language: "zh".into(),
            purpose: Some(Purpose {
                kind: if promotion { "promotion" } else { "other" }.into(),
                evidence: "Explore optional features.".into(),
                substantive_notice: false,
            }),
            verification: None,
            basis: "body".into(),
            fallback_reason: None,
            category: "low".into(),
            summary: "介绍可选功能。".into(),
            reason: "自愿使用邀请。".into(),
            evidence: "Explore optional features.".into(),
            deadline: None,
        }
    }
    #[tokio::test]
    async fn uncertain_mail_cannot_play_and_promotion_recovery_preserves_all_originals() {
        let (_dir, db, job, event) = fixture().await;
        db.edit_job(&job.id, |j| {
            j.status = "queued".into();
            j.text = "Old unclassified summary".into();
            Ok(())
        })
        .await
        .unwrap();
        assert!(db.pending_jobs().await.unwrap().is_empty());
        assert!(db.recover_ai_work().await.unwrap());
        assert!(!db.recover_ai_work().await.unwrap());
        let queued = db.job(&job.id).await.unwrap();
        assert_eq!(queued.status, "pending_summary");
        assert!(queued.text.is_empty());
        let attempt = db
            .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 1)
            .await
            .unwrap()
            .unwrap();
        db.save_recovered_mail_classification(&attempt, &event, analysis(true))
            .await
            .unwrap();
        let saved_id = job.id.clone();
        let status: String = db
            .call(move |c| {
                c.query_row("SELECT status FROM jobs WHERE id=?1", [saved_id], |row| {
                    row.get(0)
                })
                .map_err(error)
            })
            .await
            .unwrap();
        assert_eq!(status, "cancelled");
        assert!(db.jobs().await.unwrap().is_empty());
        let id = event.id.clone();
        let original: String = db
            .call(move |c| {
                c.query_row("SELECT data FROM events WHERE id=?1", [id], |r| r.get(0))
                    .map_err(error)
            })
            .await
            .unwrap();
        assert_eq!(decode::<EventRecord>(original).unwrap().body, event.body);
        assert!(!db.mail_needs_classification(&event).await.unwrap());
    }
    #[tokio::test]
    async fn low_priority_is_not_automatically_promotion_and_stale_results_cannot_hide_mail() {
        let (_dir, db, job, event) = fixture().await;
        let attempt = db
            .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 1)
            .await
            .unwrap()
            .unwrap();
        let mut stale = attempt.clone();
        stale.token = "wrong-owner".into();
        assert!(db
            .save_recovered_mail_classification(&stale, &event, analysis(true))
            .await
            .is_err());
        assert!(db.mail_needs_classification(&event).await.unwrap());
        db.save_recovered_mail_classification(&attempt, &event, analysis(false))
            .await
            .unwrap();
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        assert!(!db.mail_needs_classification(&event).await.unwrap());
        assert_eq!(db.job_events(&job).await.unwrap()[0].body, event.body);
    }
    #[tokio::test]
    async fn invalid_results_retry_automatically_and_exhaustion_survives_restart() {
        let (dir, db, job, _) = fixture().await;
        let mut now = now_ms() + 1;
        for number in 1..=3 {
            let attempt = db
                .claim_summary(&job.id, job.event_ids.clone(), now)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(attempt.number, number);
            db.fail_summary_attempt(
                &attempt,
                SummaryFailure::new(FailureKind::InvalidResponse, "Invalid evidence"),
                now,
            )
            .await
            .unwrap();
            let current = db.job(&job.id).await.unwrap();
            if number < 3 {
                assert_eq!(current.status, "pending_summary");
                assert!(current.ready_at > now);
                now = current.ready_at;
            } else {
                assert_eq!(current.status, "failed");
            }
        }
        assert!(!db.recover_ai_work().await.unwrap());
        let reopened = Database::open(&dir.path().join("db")).unwrap();
        assert!(!reopened.recover_ai_work().await.unwrap());
        assert_eq!(
            reopened.job(&job.id).await.unwrap().summary_retry.attempts,
            3
        );
        assert_eq!(
            reopened.job(&job.id).await.unwrap().original_text,
            job.original_text
        );
    }
    #[tokio::test]
    async fn legacy_validation_failure_recovers_without_resetting_budget() {
        let (_dir, db, job, _) = fixture().await;
        db.edit_job(&job.id, |j| {
            j.status = "failed".into();
            j.summary_retry.failure_kind = Some("invalid_response".into());
            j.summary_retry.attempts = 1;
            j.error = Some("Invalid quote".into());
            Ok(())
        })
        .await
        .unwrap();
        assert!(db.recover_ai_work().await.unwrap());
        let current = db.job(&job.id).await.unwrap();
        assert_eq!(current.summary_retry.attempts, 1);
        assert_eq!(
            current.wait_reason.as_deref(),
            Some("summary_retry_scheduled")
        );
        assert!(!db.recover_ai_work().await.unwrap());
    }
    #[tokio::test]
    async fn promotion_in_a_frozen_return_batch_releases_other_originals() {
        let (_dir, db, job, event) = fixture().await;
        let source = Source {
            revision: 0,
            id: "private".into(),
            name: "Private app".into(),
            kind: "notification".into(),
            enabled: true,
            summary_enabled: false,
            sensitivity: "normal".into(),
            token_hint: None,
            config: serde_json::json!({"bundle_id":"test.private","sender_only":true,"debounce_enabled":false}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let notification = db
            .ingest(
                source,
                Incoming {
                    title: "Alice".into(),
                    body: "PRIVATE ORIGINAL".into(),
                    ..Default::default()
                },
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap()
            .0;
        db.begin_backlog().await.unwrap();
        let parent = db.prepare_briefings().await.unwrap().remove(0);
        assert!(db.timeline_member(&job.id).await.unwrap());
        let attempt = db
            .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 1)
            .await
            .unwrap()
            .unwrap();
        assert!(db
            .save_recovered_mail_classification(&attempt, &event, analysis(true))
            .await
            .unwrap());
        assert!(!db.timeline_member(&notification.id).await.unwrap());
        assert!(!db.job(&notification.id).await.unwrap().terminal());
        assert_eq!(
            db.job_events(&notification).await.unwrap()[0].body,
            "PRIVATE ORIGINAL"
        );
        let id = parent.id;
        let status: String = db
            .call(move |c| {
                c.query_row("SELECT status FROM jobs WHERE id=?1", [id], |r| r.get(0))
                    .map_err(error)
            })
            .await
            .unwrap();
        assert_eq!(status, "cancelled");
    }
}
