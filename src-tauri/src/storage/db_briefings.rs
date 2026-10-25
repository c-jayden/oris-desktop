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
        let enabled: Option<bool> = conn.query_row("SELECT (json_extract(data,'$.enabled') AND COALESCE(json_extract(data,'$.summary_enabled'),0) AND json_extract(data,'$.kind')<>'notification') FROM sources WHERE id=?1", [&original.source_id], |row| row.get(0)).optional().map_err(error)?;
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
            notification_batches::consolidate_pending(&tx)?;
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
                let enabled: Option<bool> = tx.query_row("SELECT (json_extract(data,'$.enabled') AND COALESCE(json_extract(data,'$.summary_enabled'),0) AND json_extract(data,'$.kind')<>'notification') FROM sources WHERE id=?1", [&original.source_id], |row| row.get(0)).optional().map_err(error)?;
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
                    .is_some_and(|source| {
                        source.enabled
                            && source.summary_enabled
                            && !crate::domain::notification_policy::sender_only(&source)
                    })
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
#[path = "db_briefings/tests.rs"]
mod tests;
