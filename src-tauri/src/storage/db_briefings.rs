use super::*;
use std::collections::HashSet;

const MAX_EVENTS: usize = 50;

fn set_pending(conn: &Connection) -> Result<(), String> {
    conn.execute("INSERT INTO meta(key,value) VALUES('backlog_pending','true') ON CONFLICT(key) DO UPDATE SET value='true'", []).map_err(error)?;
    conn.execute(
        "INSERT OR IGNORE INTO meta(key,value) VALUES('backlog_episode',?1)",
        [uuid::Uuid::new_v4().to_string()],
    )
    .map_err(error)?;
    Ok(())
}

fn members(conn: &Connection, id: &str) -> Result<Vec<Job>, String> {
    let mut statement = conn.prepare("SELECT j.data FROM briefing_members bm JOIN jobs j ON j.id=bm.original_job_id WHERE bm.briefing_job_id=?1 ORDER BY bm.ordinal").map_err(error)?;
    let rows = statement
        .query_map([id], |row| row.get::<_, String>(0))
        .map_err(error)?;
    rows.map(|row| decode(row.map_err(error)?)).collect()
}

// Invalidating a draft releases only its untouched members. Explicitly cancelled
// or handled originals remain cancelled; the other messages can form a new draft.
fn invalidate(conn: &Connection, id: &str, reason: &str) -> Result<(), String> {
    let mut briefing = job_from(conn, id)?;
    if briefing.terminal() {
        return Ok(());
    }
    for mut original in members(conn, id)? {
        if original.status == "briefing_member" && !original.handled {
            if original.expires_at.is_some_and(|at| at <= now_ms()) {
                original.status = "expired".into();
                original.wait_reason = None;
            } else {
                original.status = "pending_summary".into();
                original.text.clear();
                original.wait_reason = Some("等待重新整理简报".into());
            }
            original.updated_at = now_ms();
            write_job(conn, &original)?;
        }
    }
    conn.execute(
        "DELETE FROM briefing_members WHERE briefing_job_id=?1",
        [id],
    )
    .map_err(error)?;
    briefing.status = "cancelled".into();
    briefing.wait_reason = Some(reason.into());
    briefing.updated_at = now_ms();
    write_job(conn, &briefing)?;
    set_pending(conn)
}

pub(super) fn invalidate_source(conn: &Connection, source_id: &str) -> Result<(), String> {
    let mut statement = conn.prepare("SELECT DISTINCT bm.briefing_job_id FROM briefing_members bm JOIN jobs original ON original.id=bm.original_job_id JOIN jobs briefing ON briefing.id=bm.briefing_job_id WHERE original.source_id=?1 AND briefing.status NOT IN ('completed','cancelled','skipped','expired')").map_err(error)?;
    let ids = statement
        .query_map([source_id], |row| row.get::<_, String>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(statement);
    for id in ids {
        invalidate(conn, &id, "来源已改变，简报需要重新整理")?;
    }
    Ok(())
}

pub(super) fn after_job_edit(conn: &Connection, job: &Job) -> Result<(), String> {
    if job.kind == "briefing" {
        // Explicit skip/cancel applies to the selected briefing and its originals.
        // Releasing them here would immediately recreate the item the user skipped.
        if matches!(job.status.as_str(), "cancelled" | "skipped" | "expired") {
            for mut original in members(conn, &job.id)? {
                if original.status == "briefing_member" {
                    original.status = job.status.clone();
                    original.handled |= job.handled;
                    original.wait_reason = None;
                    original.updated_at = now_ms();
                    write_job(conn, &original)?;
                }
            }
        }
    } else if job.status != "briefing_member" || job.handled {
        let parent: Option<String> = conn
            .query_row(
                "SELECT briefing_job_id FROM briefing_members WHERE original_job_id=?1",
                [&job.id],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)?;
        if let Some(parent) = parent {
            invalidate(conn, &parent, "原消息已改变，简报需要重新整理")?;
        }
    }
    Ok(())
}

fn validate(conn: &Connection, id: &str) -> Result<bool, String> {
    let briefing = job_from(conn, id)?;
    if briefing.kind != "briefing" {
        return Ok(true);
    }
    if briefing.terminal() || briefing.handled {
        return Ok(false);
    }
    let originals = members(conn, id)?;
    let mut valid = !originals.is_empty();
    let mut event_ids = Vec::new();
    for original in &originals {
        let enabled: Option<bool> = conn.query_row("SELECT (json_extract(data,'$.enabled') AND COALESCE(json_extract(data,'$.summary_enabled'),0)) FROM sources WHERE id=?1", [&original.source_id], |row| row.get(0)).optional().map_err(error)?;
        valid &= original.status == "briefing_member"
            && !original.handled
            && enabled == Some(true)
            && original.expires_at.is_none_or(|at| at > now_ms());
        for event_id in &original.event_ids {
            let exists: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE id=?1 AND COALESCE(json_extract(data,'$.handled'),0)=0)", [event_id], |row| row.get(0)).map_err(error)?;
            valid &= exists;
            event_ids.push(event_id.clone());
        }
    }
    valid &= event_ids == briefing.event_ids;
    if !valid {
        invalidate(conn, id, "简报中的消息已过期或发生改变，等待重新整理")?;
    }
    Ok(valid)
}

impl Database {
    pub async fn begin_backlog(&self) -> Result<(), String> {
        self.call(|conn| {
            let tx = conn.transaction().map_err(error)?;
            set_pending(&tx)?;
            tx.commit().map_err(error)
        })
        .await
    }

    pub async fn backlog_pending(&self) -> Result<bool, String> {
        Ok(self.meta("backlog_pending").await?.as_deref() == Some("true"))
    }

    // The database actor serializes this transaction with ingestion. Its fixed
    // membership is the cutoff; timestamps and later arrivals cannot change it.
    pub async fn prepare_briefings(&self) -> Result<Vec<Job>, String> {
        self.call(|conn| {
            let tx = conn.transaction().map_err(error)?;
            let pending: Option<String> = tx.query_row("SELECT value FROM meta WHERE key='backlog_pending'", [], |row| row.get(0)).optional().map_err(error)?;
            if pending.as_deref() != Some("true") {
                return Ok(Vec::new());
            }
            let episode: String = tx.query_row("SELECT value FROM meta WHERE key='backlog_episode'", [], |row| row.get(0)).map_err(error)?;
            let candidates: Vec<Job> = list_json(&tx, "SELECT data FROM jobs WHERE status IN ('pending_summary','queued','failed') AND json_extract(data,'$.kind')='event' AND COALESCE(json_extract(data,'$.handled'),0)=0 AND NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at,id")?;
            let mut groups: Vec<Vec<Job>> = Vec::new();
            let mut current = Vec::new();
            let mut count = 0;
            for mut original in candidates {
                if original.summary_retry.attempts > 0 || original.summary_retry.failure_kind.is_some() || tx.query_row("SELECT EXISTS(SELECT 1 FROM mail_summary_inputs WHERE job_id=?1)",[&original.id],|r|r.get::<_,bool>(0)).map_err(error)? { continue; }
                if mail_visibility::project(&tx,original.clone())?.is_none() {continue;}
                if original.expires_at.is_some_and(|at| at <= now_ms()) {
                    original.status = "expired".into();
                    original.wait_reason = None;
                    write_job(&tx, &original)?;
                    continue;
                }
                let enabled: Option<bool> = tx.query_row("SELECT (json_extract(data,'$.enabled') AND COALESCE(json_extract(data,'$.summary_enabled'),0)) FROM sources WHERE id=?1", [&original.source_id], |row| row.get(0)).optional().map_err(error)?;
                if enabled != Some(true) { continue; }
                if original.event_ids.is_empty() || original.event_ids.len() > MAX_EVENTS {
                    original.status = "failed".into();
                    original.error = Some("原消息批次大小无效，无法生成简报；原文已保留".into());
                    write_job(&tx, &original)?;
                    continue;
                }
                if count + original.event_ids.len() > MAX_EVENTS {
                    groups.push(std::mem::take(&mut current));
                    count = 0;
                }
                count += original.event_ids.len();
                current.push(original);
            }
            if !current.is_empty() { groups.push(current); }
            let mut output = Vec::new();
            for (segment, originals) in groups.into_iter().enumerate() {
                let now = now_ms();
                let job = Job { replay_of:None,playback_run_id:String::new(),playback_history:Default::default(), content:Default::default(), speech:Default::default(), summary_retry: Default::default(), mail_presentations: Vec::new(), output_language: String::new(),
                summary_event_ids: Vec::new(), summary_mode: None, archived: false, deleted: false,
                    id: uuid::Uuid::new_v4().to_string(), source_id: "local-ui".into(),
                    source_name: "ORIS".into(), kind: "briefing".into(),
                    title: format!("返回简报 · {} 条消息", originals.iter().map(|job| job.event_ids.len()).sum::<usize>()),
                    text: String::new(), original_text: originals.iter().map(|job| format!("{}：{}", job.source_name, job.original_text)).collect::<Vec<_>>().join("\n\n"),
                    event_ids: originals.iter().flat_map(|job| job.event_ids.clone()).collect(),
                    status: "pending_summary".into(), wait_reason: Some("等待整理积累的消息".into()), error: None,
                    priority: if originals.iter().any(|job| job.priority == "urgent") { "urgent" } else { "normal" }.into(),
                    sensitivity: "normal".into(), created_at: now + segment as i64, updated_at: now,
                    ready_at: now, merge_until: now,
                    expires_at: None, handled: false,
                };
                write_job(&tx, &job)?;
                for (ordinal, mut original) in originals.into_iter().enumerate() {
                    tx.execute("INSERT INTO briefing_members(briefing_job_id,original_job_id,episode_id,ordinal) VALUES(?1,?2,?3,?4)", params![job.id,original.id,episode,ordinal as i64]).map_err(error)?;
                    original.status = "briefing_member".into();
                    original.wait_reason = Some("已纳入返回简报".into());
                    original.updated_at = now;
                    write_job(&tx, &original)?;
                }
                output.push(job);
            }
            tx.execute("DELETE FROM meta WHERE key IN ('backlog_pending','backlog_episode')", []).map_err(error)?;
            tx.commit().map_err(error)?;
            Ok(output)
        }).await
    }

    pub async fn validate_briefing(&self, id: &str) -> Result<bool, String> {
        let id = id.to_string();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let valid = validate(&tx, &id)?;
            tx.commit().map_err(error)?;
            Ok(valid)
        })
        .await
    }

    // Commit a provider result only while both its input and its membership are
    // unchanged. Every claimed message must be represented before it can be consumed.
    #[cfg(test)]
    pub async fn save_summary(
        &self,
        id: &str,
        expected_events: Vec<String>,
        text: String,
        covered_event_ids: Vec<String>,
        output_language: String,
    ) -> Result<bool, String> {
        self.save_localized_summary(
            id,
            expected_events,
            text,
            covered_event_ids,
            output_language,
            Vec::new(),
        )
        .await
    }
    #[cfg(test)]
    pub async fn save_localized_summary(
        &self,
        id: &str,
        expected_events: Vec<String>,
        text: String,
        covered_event_ids: Vec<String>,
        output_language: String,
        mail_presentations: Vec<MailPresentation>,
    ) -> Result<bool, String> {
        self.save_summary_checked(
            id,
            expected_events,
            text,
            covered_event_ids,
            output_language,
            mail_presentations,
            None,
            None,
        )
        .await
    }
    pub async fn save_summary_attempt(
        &self,
        attempt: &crate::domain::summary_retry::SummaryAttempt,
        result: crate::integrations::services::SummaryResult,
    ) -> Result<bool, String> {
        self.save_summary_checked(
            &attempt.job_id,
            attempt.event_ids.clone(),
            result.text,
            result.covered_event_ids,
            result.output_language,
            result.mail_presentations,
            Some(attempt.token.clone()),
            result.content,
        )
        .await
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "Persist the audited summary and evidence fields together in one transaction."
    )]
    async fn save_summary_checked(
        &self,
        id: &str,
        expected_events: Vec<String>,
        text: String,
        covered_event_ids: Vec<String>,
        output_language: String,
        mail_presentations: Vec<MailPresentation>,
        expected_attempt: Option<String>,
        content: Option<crate::domain::content::ContentState>,
    ) -> Result<bool, String> {
        let id = id.to_string();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let mut job = job_from(&tx, &id)?;
            if job.status != "pending_summary"
                || job.handled
                || job.event_ids != expected_events
                || job.summary_retry.attempt_id != expected_attempt
            {
                return Ok(false);
            }
            if job.kind == "briefing" {
                let visible_events = mail_visibility::visible_event_ids(&tx, &job)?;
                let expected: HashSet<_> = visible_events.iter().collect();
                let covered: HashSet<_> = covered_event_ids.iter().collect();
                if expected != covered || covered_event_ids.len() != expected.len() {
                    return Err("简报未覆盖全部消息，保留原消息等待重试".into());
                }
                if !validate(&tx, &id)? {
                    tx.commit().map_err(error)?;
                    return Ok(false);
                }
            }
            if matches!(job.kind.as_str(), "event" | "webhook_batch") {
                let raw: Option<String> = tx
                    .query_row(
                        "SELECT data FROM sources WHERE id=?1",
                        [&job.source_id],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(error)?;
                if !raw
                    .map(decode::<Source>)
                    .transpose()?
                    .is_some_and(|source| source.enabled && source.summary_enabled)
                {
                    return Ok(false);
                }
            }
            job.summary_retry.attempt_id = None;
            job.summary_retry.started_at = None;
            job.summary_retry.failure_kind = None;
            if let Some(content) = content {
                job.content = content;
                job.speech = Default::default();
            }
            job.mail_presentations = mail_presentations;
            job.output_language = output_language;
            job.summary_event_ids = covered_event_ids;
            job.text = text;
            job.summary_mode = Some("ai".into());
            job.status = "queued".into();
            job.wait_reason = None;
            job.error = None;
            job.updated_at = now_ms();
            write_job(&tx, &job)?;
            let identity = expected_attempt.unwrap_or_else(|| {
                token_hash(&serde_json::json!([job.id, job.event_ids, job.text]).to_string())
            });
            automation::publish(
                &tx,
                &format!("summary.ready:{identity}"),
                "summary.ready",
                Some(&job.source_id),
                serde_json::json!({"job_id":job.id,"summary":job.text}),
            )?;
            tx.commit().map_err(error)?;
            Ok(true)
        })
        .await
    }

    pub async fn complete_job(&self, id: &str) -> Result<bool, String> {
        let id = id.to_string();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let mut job = job_from(&tx, &id)?;
            if job.terminal() || job.handled {
                return Ok(false);
            }
            if job.kind == "briefing" {
                if !validate(&tx, &id)? {
                    tx.commit().map_err(error)?;
                    return Ok(false);
                }
                for mut original in members(&tx, &id)? {
                    original.status = "completed".into();
                    original.wait_reason = Some("已通过简报播报".into());
                    original.error = None;
                    original.updated_at = now_ms();
                    write_job(&tx, &original)?;
                }
            }
            if !playback::finish(&tx, &job)? {
                job.status = "cancelled".into();
                write_job(&tx, &job)?;
                tx.commit().map_err(error)?;
                return Ok(false);
            }
            job.status = "completed".into();
            job.wait_reason = None;
            job.error = None;
            job.updated_at = now_ms();
            write_job(&tx, &job)?;
            if job.replay_of.is_none() {
                automation::publish(
                    &tx,
                    &format!("speech.completed:{}:{}", job.id, job.playback_run_id),
                    "speech.completed",
                    Some(&job.source_id),
                    serde_json::json!({"job_id":job.id}),
                )?;
            }
            tx.commit().map_err(error)?;
            Ok(job.replay_of.is_none())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str) -> Source {
        Source {
            revision: 0,
            id: id.into(),
            name: id.into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "private".into(),
            summary_enabled: true,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: now_ms(),
        }
    }

    async fn add(db: &Database, source: &Source, id: &str, kind: &str) -> Job {
        db.ingest(
            source.clone(),
            Incoming {
                text: format!("Message {id}"),
                conversation_id: "conversation".into(),
                event_id: Some(id.into()),
                ..Default::default()
            },
            kind.into(),
            None,
            0,
        )
        .await
        .unwrap()
        .0
    }

    #[tokio::test]
    async fn history_keeps_only_parent_and_preserves_receipts_on_delete() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        let source = source("history");
        db.save_source(&source, None).await.unwrap();
        let first = add(&db, &source, "first", "event").await;
        add(&db, &source, "second", "event").await;
        db.begin_backlog().await.unwrap();
        let summary = db.prepare_briefings().await.unwrap().remove(0);
        db.save_summary(
            &summary.id,
            summary.event_ids.clone(),
            "Summary".into(),
            summary.event_ids.clone(),
            "zh".into(),
        )
        .await
        .unwrap();
        db.complete_job(&summary.id).await.unwrap();
        let visible = db.jobs().await.unwrap();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, summary.id);
        assert_eq!(db.job_events(&summary).await.unwrap().len(), 2);
        db.set_history_visibility(&summary.id, "archive")
            .await
            .unwrap();
        db.prune(0).await.unwrap();
        assert!(db.jobs().await.unwrap()[0].archived);
        db.set_history_visibility(&summary.id, "restore")
            .await
            .unwrap();
        assert!(!db.jobs().await.unwrap()[0].archived);
        db.set_history_visibility(&summary.id, "delete")
            .await
            .unwrap();
        db.prune(0).await.unwrap();
        assert!(db.jobs().await.unwrap().is_empty());
        assert_eq!(add(&db, &source, "first", "event").await.id, first.id);
        assert!(db.pending_jobs().await.unwrap().is_empty());
        assert_eq!(db.job_events(&summary).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn handling_playing_summary_is_interrupted_not_cancelled_or_completed() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        let source = source("handling");
        db.save_source(&source, None).await.unwrap();
        add(&db, &source, "first", "event").await;
        db.begin_backlog().await.unwrap();
        let summary = db.prepare_briefings().await.unwrap().remove(0);
        db.edit_job(&summary.id, |j| {
            j.status = "playing".into();
            Ok(())
        })
        .await
        .unwrap();
        db.mark_handled(&summary.id, true).await.unwrap();
        let stopped = db.job(&summary.id).await.unwrap();
        assert!(stopped.handled);
        assert_eq!(stopped.status, "interrupted");
        assert!(!db.complete_job(&summary.id).await.unwrap());
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        db.mark_handled(&summary.id, false).await.unwrap();
        assert_eq!(db.job(&summary.id).await.unwrap().status, "interrupted");
        assert!(db.validate_briefing(&summary.id).await.unwrap());
    }

    #[tokio::test]
    async fn repeated_recovery_claims_once_and_never_rewrites_exact_speech() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        let source = source("source");
        db.save_source(&source, None).await.unwrap();
        let first = add(&db, &source, "first", "event").await;
        let second = add(&db, &source, "second", "event").await;
        let exact = add(&db, &source, "exact", "speak").await;
        db.begin_backlog().await.unwrap();
        db.begin_backlog().await.unwrap();
        let briefings = db.prepare_briefings().await.unwrap();
        assert_eq!(briefings.len(), 1);
        assert_eq!(briefings[0].event_ids.len(), 2);
        assert!(db.prepare_briefings().await.unwrap().is_empty());
        db.begin_backlog().await.unwrap();
        assert!(db.prepare_briefings().await.unwrap().is_empty());
        assert_eq!(db.job(&first.id).await.unwrap().status, "briefing_member");
        assert_eq!(db.job(&second.id).await.unwrap().status, "briefing_member");
        assert_eq!(db.job(&exact.id).await.unwrap().text, exact.text);
        let ready = db.pending_jobs().await.unwrap();
        assert_eq!(ready.len(), 2);
        assert!(!ready
            .iter()
            .any(|job| job.id == first.id || job.id == second.id));
    }

    #[tokio::test]
    async fn localized_summary_persists_without_replacing_original_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let db = Database::open(&path).unwrap();
        let source = source("localized");
        db.save_source(&source, None).await.unwrap();
        let job = add(&db, &source, "mail", "event").await;
        let original = job.original_text.clone();
        let presentation = MailPresentation {
            event_id: job.event_ids[0].clone(),
            title: "邮件标题".into(),
            sender: "服务团队".into(),
            body: "邮件译文".into(),
        };
        assert!(db
            .save_localized_summary(
                &job.id,
                job.event_ids.clone(),
                "中文播报".into(),
                job.event_ids.clone(),
                "zh".into(),
                vec![presentation]
            )
            .await
            .unwrap());
        let reloaded = Database::open(&path).unwrap().job(&job.id).await.unwrap();
        assert_eq!(reloaded.mail_presentations[0].title, "邮件标题");
        assert_eq!(reloaded.original_text, original);
        assert_eq!(
            db.job_events(&reloaded).await.unwrap()[0].body,
            "Message mail"
        );
    }

    #[tokio::test]
    async fn summary_coverage_and_completion_are_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        let source = source("source");
        db.save_source(&source, None).await.unwrap();
        let first = add(&db, &source, "first", "event").await;
        let second = add(&db, &source, "second", "event").await;
        db.begin_backlog().await.unwrap();
        let briefing = db.prepare_briefings().await.unwrap().remove(0);
        assert!(db
            .save_summary(
                &briefing.id,
                briefing.event_ids.clone(),
                "Incomplete".into(),
                vec![briefing.event_ids[0].clone()],
                "zh".into()
            )
            .await
            .is_err());
        assert_eq!(
            db.job(&briefing.id).await.unwrap().status,
            "pending_summary"
        );
        assert!(db
            .save_summary(
                &briefing.id,
                briefing.event_ids.clone(),
                "Two updates".into(),
                briefing.event_ids.clone(),
                "zh".into()
            )
            .await
            .unwrap());
        assert!(db.complete_job(&briefing.id).await.unwrap());
        assert!(!db.complete_job(&briefing.id).await.unwrap());
        for id in [first.id, second.id] {
            let original = db.job(&id).await.unwrap();
            assert_eq!(original.status, "completed");
            assert!(!original.handled);
        }
        db.begin_backlog().await.unwrap();
        assert!(db.prepare_briefings().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancellation_during_summary_releases_only_remaining_messages() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        let source = source("source");
        db.save_source(&source, None).await.unwrap();
        let first = add(&db, &source, "first", "event").await;
        let second = add(&db, &source, "second", "event").await;
        db.begin_backlog().await.unwrap();
        let draft = db.prepare_briefings().await.unwrap().remove(0);
        db.edit_job(&first.id, |job| {
            job.status = "cancelled".into();
            Ok(())
        })
        .await
        .unwrap();
        assert!(!db
            .save_summary(
                &draft.id,
                draft.event_ids.clone(),
                "Stale draft".into(),
                draft.event_ids,
                "zh".into()
            )
            .await
            .unwrap());
        assert_eq!(db.job(&first.id).await.unwrap().status, "cancelled");
        assert_eq!(db.job(&second.id).await.unwrap().status, "pending_summary");
        let replacement = db.prepare_briefings().await.unwrap();
        assert_eq!(replacement.len(), 1);
        assert_eq!(replacement[0].event_ids, second.event_ids);
    }

    #[tokio::test]
    async fn disabled_sources_and_expired_members_invalidate_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        let mut source_a = source("a");
        let source_b = source("b");
        db.save_source(&source_a, None).await.unwrap();
        db.save_source(&source_b, None).await.unwrap();
        add(&db, &source_a, "a", "event").await;
        let original_b = add(&db, &source_b, "b", "event").await;
        db.begin_backlog().await.unwrap();
        let draft = db.prepare_briefings().await.unwrap().remove(0);
        source_a.enabled = false;
        db.save_source(&source_a, None).await.unwrap();
        assert!(!db.validate_briefing(&draft.id).await.unwrap());
        let new_draft = db.prepare_briefings().await.unwrap().remove(0);
        assert_eq!(new_draft.event_ids, original_b.event_ids);
        db.edit_job(&original_b.id, |job| {
            job.expires_at = Some(now_ms() - 1);
            Ok(())
        })
        .await
        .unwrap();
        assert!(!db.validate_briefing(&new_draft.id).await.unwrap());
        assert_eq!(db.job(&original_b.id).await.unwrap().status, "expired");
    }

    #[tokio::test]
    async fn claimed_jobs_do_not_merge_and_interrupted_briefings_stay_claimed() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        let source = source("source");
        db.save_source(&source, None).await.unwrap();
        let incoming = Incoming {
            text: "First".into(),
            conversation_id: "same".into(),
            ..Default::default()
        };
        let first = db
            .ingest(source.clone(), incoming.clone(), "event".into(), None, 30)
            .await
            .unwrap()
            .0;
        db.begin_backlog().await.unwrap();
        let draft = db.prepare_briefings().await.unwrap().remove(0);
        let later = db
            .ingest(source, incoming, "event".into(), None, 30)
            .await
            .unwrap()
            .0;
        assert_ne!(first.id, later.id);
        db.edit_job(&draft.id, |job| {
            job.status = "playing".into();
            Ok(())
        })
        .await
        .unwrap();
        db.recover().await.unwrap();
        assert_eq!(db.job(&draft.id).await.unwrap().status, "interrupted");
        db.begin_backlog().await.unwrap();
        let next = db.prepare_briefings().await.unwrap();
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].event_ids, later.event_ids);
        assert_eq!(db.job(&first.id).await.unwrap().status, "briefing_member");
    }

    #[tokio::test]
    async fn oversized_backlogs_split_without_losing_originals() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        let source = source("source");
        db.save_source(&source, None).await.unwrap();
        for index in 0..51 {
            add(&db, &source, &index.to_string(), "event").await;
        }
        db.begin_backlog().await.unwrap();
        let drafts = db.prepare_briefings().await.unwrap();
        assert_eq!(drafts.len(), 2);
        assert_eq!(
            drafts
                .iter()
                .map(|draft| draft.event_ids.len())
                .sum::<usize>(),
            51
        );
        assert!(drafts
            .iter()
            .all(|draft| draft.event_ids.len() <= MAX_EVENTS));
        db.prune(0).await.unwrap();
        for draft in drafts {
            assert!(db.validate_briefing(&draft.id).await.unwrap());
        }
    }
    #[tokio::test]
    async fn disabled_summary_never_enters_a_return_briefing_or_accepts_late_summary() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let mut s = source("no-ai");
        s.summary_enabled = false;
        db.save_source(&s, None).await.unwrap();
        let body = "Verify your account. アカウントを確認してください。".repeat(80);
        let (job, _) = db
            .ingest(
                s.clone(),
                Incoming {
                    body: body.clone(),
                    ..Default::default()
                },
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap();
        assert_eq!(job.status, "pending_summary");
        assert!(job.text.is_empty());
        assert_eq!(job.original_text, body);
        db.begin_backlog().await.unwrap();
        assert!(db.prepare_briefings().await.unwrap().is_empty());
        assert!(!db
            .save_summary(
                &job.id,
                job.event_ids.clone(),
                "Late summary".into(),
                job.event_ids.clone(),
                "en".into()
            )
            .await
            .unwrap());
        s.summary_enabled = true;
        db.save_source(&s, None).await.unwrap();
        db.begin_backlog().await.unwrap();
        let summaries = db.prepare_briefings().await.unwrap();
        assert_eq!(summaries.len(), 1);
        s.summary_enabled = false;
        db.save_source(&s, None).await.unwrap();
        assert!(!db.validate_briefing(&summaries[0].id).await.unwrap());
    }
}
