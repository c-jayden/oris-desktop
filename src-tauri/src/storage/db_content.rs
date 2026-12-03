// Persist content-step caches, translation claims and resumable speech checkpoints.
use super::*;
use crate::domain::content::{ContentState, SpeechPart, SpeechProgress};
pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS content_steps(job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,input_key TEXT NOT NULL,step TEXT NOT NULL,data TEXT NOT NULL,PRIMARY KEY(job_id,input_key,step));
    CREATE TABLE IF NOT EXISTS speech_audio(job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,part_key TEXT NOT NULL,audio BLOB NOT NULL,PRIMARY KEY(job_id,part_key));").map_err(error)
}
impl Database {
    pub async fn camera_candidates(&self) -> Result<Vec<Job>, String> {
        self.call(|c|list_json(c,"SELECT j.data FROM jobs j JOIN sources s ON s.id=j.source_id WHERE j.status IN ('pending_summary','queued','synthesizing','playing','paused') AND COALESCE(json_extract(j.data,'$.deleted'),0)=0 AND COALESCE(json_extract(j.data,'$.archived'),0)=0 AND COALESCE(json_extract(j.data,'$.handled'),0)=0 AND COALESCE(json_extract(s.data,'$.enabled'),0)=1 AND (json_extract(j.data,'$.kind') NOT IN ('event','webhook_batch') OR COALESCE(json_extract(s.data,'$.summary_enabled'),0)=1) AND (json_extract(j.data,'$.replay_of') IS NULL OR EXISTS(SELECT 1 FROM jobs original WHERE original.id=json_extract(j.data,'$.replay_of') AND COALESCE(json_extract(original.data,'$.deleted'),0)=0))")).await
    }

    pub async fn pending_summary_work(&self) -> Result<bool, String> {
        self.call(|c|c.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE status='pending_summary' AND COALESCE(json_extract(data,'$.handled'),0)=0 AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND json_extract(data,'$.summary_retry.attempt_id') IS NOT NULL)",[],|r|r.get(0)).map_err(error)).await
    }

    pub async fn content_step(
        &self,
        id: &str,
        key: &str,
        step: &str,
    ) -> Result<Option<serde_json::Value>, String> {
        let (id, key, step) = (id.to_owned(), key.to_owned(), step.to_owned());
        self.call(move |c| {
            let raw: Option<String> = c
                .query_row(
                    "SELECT data FROM content_steps WHERE job_id=?1 AND input_key=?2 AND step=?3",
                    params![id, key, step],
                    |r| r.get(0),
                )
                .optional()
                .map_err(error)?;
            raw.map(decode).transpose()
        })
        .await
    }
    pub async fn discard_content_step(
        &self,
        attempt: &crate::domain::summary_retry::SummaryAttempt,
        key: &str,
        step: &str,
    ) -> Result<(), String> {
        let (attempt, key, step) = (attempt.clone(), key.to_owned(), step.to_owned());
        self.call(move |c| {
            let mut job = job_from(c, &attempt.job_id)?;
            if job.content.input_key != key || job.status != "pending_summary"
                || job.summary_retry.attempt_id.as_deref() != Some(&attempt.token)
                || job.handled
                || job.deleted
            {
                return Err("整理任务已更新，旧步骤已停止".into());
            }
            c.execute(
                "DELETE FROM content_steps WHERE job_id=?1 AND input_key=?2 AND (step=?3 OR step LIKE 'merging:%' OR step='compressing:once')",
                params![attempt.job_id, key, step],
            )
            .map_err(error)?;
            job.content.completed_steps = c.query_row("SELECT COUNT(*) FROM content_steps WHERE job_id=?1 AND input_key=?2", params![attempt.job_id,key], |row|row.get(0)).map_err(error)?;
            write_job(c, &job)?;
            Ok(())
        })
        .await
    }
    pub async fn save_content_step(
        &self,
        id: &str,
        key: &str,
        step: &str,
        value: serde_json::Value,
        token: Option<&str>,
    ) -> Result<bool, String> {
        let (id, key, step, token) = (
            id.to_owned(),
            key.to_owned(),
            step.to_owned(),
            token.map(str::to_owned),
        );
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            let valid = if let Some(ref token) = token {
                job.status == "pending_summary"
                    && !job.handled
                    && !job.deleted
                    && job.summary_retry.attempt_id.as_deref() == Some(token)
            } else {
                (job.content.input_key == key || job.content.translation_key == key) && !job.deleted
            };
            if !valid {
                return Ok(false);
            }
            let raw = encode(&value)?;
            let bytes: i64 = c
                .query_row(
                    "SELECT COALESCE(SUM(length(data)),0) FROM content_steps WHERE job_id=?1",
                    [&id],
                    |r| r.get(0),
                )
                .map_err(error)?;
            if bytes + raw.len() as i64 > 4 * 1024 * 1024 {
                return Err("内容缓存达到资源预算，已保留已完成步骤".into());
            }
            c.execute(
                "INSERT OR IGNORE INTO content_steps VALUES(?1,?2,?3,?4)",
                params![id, key, step, raw],
            )
            .map_err(error)?;
            job.content.completed_steps = c
                .query_row(
                    "SELECT COUNT(*) FROM content_steps WHERE job_id=?1 AND input_key=?2",
                    params![id, key],
                    |r| r.get(0),
                )
                .map_err(error)?;
            if token.is_some() {
                job.summary_retry.started_at = Some(now_ms());
            }
            write_job(c, &job)?;
            Ok(true)
        })
        .await
    }
    pub async fn content_stage(
        &self,
        id: &str,
        token: &str,
        key: &str,
        stage: &str,
    ) -> Result<(), String> {
        let (id, token, key, stage) = (
            id.to_owned(),
            token.to_owned(),
            key.to_owned(),
            stage.to_owned(),
        );
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if notification_policy::has_private(c, &job)?
                || job.status != "pending_summary"
                || job.handled
                || job.deleted
                || job.summary_retry.attempt_id.as_deref() != Some(&token)
            {
                return Err("整理任务已更新，旧步骤已停止".into());
            }
            if job.content.input_key != key {
                c.execute("DELETE FROM content_steps WHERE job_id=?1", [&id])
                    .map_err(error)?;
                job.content = ContentState {
                    input_key: key,
                    ..Default::default()
                };
            }
            if job.content.stage != stage
                || job.content.stage_started_at.is_none()
                || job.content.stage_attempt_id != token
            {
                job.content.stage_started_at = Some(now_ms());
                job.content.stage_attempt_id = token.clone();
            }
            job.content.stage = stage;
            job.summary_retry.started_at = Some(now_ms());
            write_job(c, &job)
        })
        .await
    }
    pub async fn translation_jobs(&self) -> Result<Vec<Job>, String> {
        self.call(|c|list_json(c,"SELECT data FROM jobs WHERE json_extract(data,'$.replay_of') IS NULL AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND status NOT IN ('skipped','cancelled','expired') AND COALESCE(json_extract(data,'$.content.translation_state'),'') IN ('pending','running','retry','failed') ORDER BY created_at")).await
    }
    // A translation claim belongs to one content/configuration revision and can expire after interruption.
    pub async fn claim_translation(
        &self,
        id: &str,
        key: &str,
        config_key: String,
        now: i64,
    ) -> Result<Option<String>, String> {
        let (id, key) = (id.to_owned(), key.to_owned());
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if notification_policy::has_private(c, &job)?
                || job.content.input_key != key
                || job.deleted
            {
                return Ok(None);
            }
            if job.content.translation_key != config_key {
                if job.content.translation_claim.is_some()
                    && job
                        .content
                        .translation_started_at
                        .is_some_and(|at| now.saturating_sub(at) < 90_000)
                {
                    return Ok(None);
                }
                job.content.translation_key = config_key;
                for h in &mut job.mail_presentations {
                    h.body.clear();
                }
                job.content.translation_state = "pending".into();
                job.content.translation_attempts = 0;
                job.content.translation_ready_at = 0;
                job.content.translation_claim = None;
                job.content.translation_error = None;
                job.content.translation_done = 0;
            }
            if job.content.translation_state == "failed" || job.content.translation_ready_at > now {
                return Ok(None);
            }
            if job.content.translation_claim.is_some()
                && job
                    .content
                    .translation_started_at
                    .is_some_and(|at| now.saturating_sub(at) < 90_000)
            {
                return Ok(None);
            }
            if job.content.translation_attempts >= 3 {
                job.content.translation_state = "failed".into();
                job.content.translation_claim = None;
                write_job(c, &job)?;
                return Ok(None);
            }
            let token = uuid::Uuid::new_v4().to_string();
            job.content.translation_claim = Some(token.clone());
            job.content.translation_started_at = Some(now);
            job.content.translation_state = "running".into();
            job.content.translation_attempts += 1;
            write_job(c, &job)?;
            Ok(Some(token))
        })
        .await
    }
    pub async fn translation_scope(
        &self,
        id: &str,
        key: &str,
        token: &str,
        complete: bool,
    ) -> Result<bool, String> {
        let (id, key, token) = (id.to_owned(), key.to_owned(), token.to_owned());
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if job.content.input_key != key
                || job.content.translation_claim.as_deref() != Some(&token)
            {
                return Ok(false);
            }
            job.content.translation_scope_complete = complete;
            write_job(c, &job)?;
            Ok(true)
        })
        .await
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "Commit the explicit revision, content and language inputs as one guarded operation."
    )]
    pub async fn update_translation(
        &self,
        id: &str,
        key: &str,
        token: &str,
        presentations: Vec<MailPresentation>,
        done: usize,
        total: usize,
        failure: Option<(String, bool)>,
    ) -> Result<bool, String> {
        let (id, key, token) = (id.to_owned(), key.to_owned(), token.to_owned());
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if job.content.input_key != key
                || job.content.translation_claim.as_deref() != Some(&token)
                || job.deleted
                || matches!(job.status.as_str(), "skipped" | "cancelled" | "expired")
            {
                return Ok(false);
            }
            job.mail_presentations = presentations;
            job.content.translation_done = done;
            job.content.translation_total = total;
            job.content.translation_started_at = Some(now_ms());
            if let Some((error, retryable)) = failure {
                job.content.translation_error = Some(error);
                job.content.translation_claim = None;
                job.content.translation_state =
                    if retryable && job.content.translation_attempts < 3 {
                        "retry"
                    } else {
                        "failed"
                    }
                    .into();
                job.content.translation_ready_at = now_ms() + 30_000;
            } else if done >= total {
                job.content.translation_state = if job.content.translation_scope_complete {
                    "completed"
                } else {
                    "partial"
                }
                .into();
                job.content.translation_claim = None;
                job.content.translation_error = None;
            }
            write_job(c, &job)?;
            Ok(true)
        })
        .await
    }
    pub async fn retry_translation(&self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if job.content.translation_claim.is_some() {
                return Err("全文正在翻译，请稍候".into());
            }
            job.content.translation_state = "pending".into();
            job.content.translation_attempts = 0;
            job.content.translation_error = None;
            job.content.translation_ready_at = now_ms();
            write_job(c, &job)
        })
        .await
    }
    pub async fn speech_plan(
        &self,
        id: &str,
        key: String,
        parts: Vec<SpeechPart>,
        welcome: Option<(i64, String)>,
    ) -> Result<SpeechProgress, String> {
        let id = id.to_owned();
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            let text_key = token_hash(&format!("{}:{}", job.output_language, job.text));
            if job.speech.key != key {
                let old_body = job
                    .speech
                    .parts
                    .iter()
                    .filter(|part| !part.welcome)
                    .map(|part| part.text.as_str())
                    .collect::<String>();
                let new_body = parts
                    .iter()
                    .map(|part| part.text.as_str())
                    .collect::<String>();
                let can_resume = job.speech.text_key == text_key && old_body == new_body;
                let mut prefix = if can_resume {
                    job.speech
                        .parts
                        .iter()
                        .take(job.speech.next)
                        .cloned()
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                let completed_bytes = prefix
                    .iter()
                    .filter(|part| !part.welcome)
                    .map(|part| part.text.len())
                    .sum::<usize>();
                for part in &mut prefix {
                    if !part.welcome {
                        part.key = token_hash(&format!("{key}:{}", part.text));
                    }
                }
                let completed = prefix.len();
                let mut offset = 0;
                let mut remaining = Vec::new();
                for mut part in parts {
                    let end = offset + part.text.len();
                    if end > completed_bytes {
                        if offset < completed_bytes {
                            part.text = part.text[completed_bytes - offset..].to_owned();
                            part.key = token_hash(&format!("{key}:{}", part.text));
                        }
                        remaining.push(part);
                    }
                    offset = end;
                }
                prefix.extend(remaining);
                if prefix.len() > 64 {
                    return Err("语音恢复分段超过资源预算，已完成位置保留".into());
                }
                job.speech = SpeechProgress {
                    key: key.clone(),
                    text_key,
                    parts: prefix,
                    next: completed,
                    welcome_token: None,
                };
            }
            if welcome.as_ref().map(|(token, _)| *token) != job.speech.welcome_token {
                let prefix = job.speech.parts[..job.speech.next].to_vec();
                let suffix = job.speech.parts[job.speech.next..]
                    .iter()
                    .filter(|p| !p.welcome)
                    .cloned()
                    .collect::<Vec<_>>();
                job.speech.parts = prefix.into_iter().chain(suffix).collect();
            }
            if let Some((token, text)) = welcome {
                if job.speech.welcome_token != Some(token) {
                    let part_key = token_hash(&format!("{key}:{text}"));
                    job.speech.parts.insert(
                        job.speech.next,
                        SpeechPart {
                            text,
                            key: part_key,
                            welcome: true,
                        },
                    );
                    job.speech.welcome_token = Some(token);
                }
            }
            let plan = job.speech.clone();
            write_job(c, &job)?;
            Ok(plan)
        })
        .await
    }
    pub async fn speech_audio(&self, id: &str, key: &str) -> Result<Option<Vec<u8>>, String> {
        let (id, key) = (id.to_owned(), key.to_owned());
        self.call(move |c| {
            c.query_row(
                "SELECT audio FROM speech_audio WHERE part_key=?2 AND (job_id=?1 OR job_id=(SELECT json_extract(data,'$.replay_of') FROM jobs WHERE id=?1)) ORDER BY (job_id=?1) DESC LIMIT 1",
                params![id, key],
                |r| r.get(0),
            )
            .optional()
            .map_err(error)
        })
        .await
    }
    pub async fn discard_speech_audio(&self, id: &str, key: &str) -> Result<(), String> {
        let (id, key) = (id.to_owned(), key.to_owned());
        self.call(move |c| {
            c.execute(
                "DELETE FROM speech_audio WHERE (job_id=?1 OR job_id=(SELECT json_extract(data,'$.replay_of') FROM jobs WHERE id=?1)) AND part_key=?2",
                params![id, key],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
    }
    pub async fn cache_speech_audio(
        &self,
        id: &str,
        key: &str,
        audio: Vec<u8>,
    ) -> Result<(), String> {
        self.cache_speech_audio_with_budget(id, key, audio, 256 * 1024 * 1024)
            .await
    }
    pub(crate) async fn cache_speech_audio_with_budget(
        &self,
        id: &str,
        key: &str,
        audio: Vec<u8>,
        budget: i64,
    ) -> Result<(), String> {
        let (id, key) = (id.to_owned(), key.to_owned());
        self.call(move |c| {
            let owner = job_from(c, &id)?;
            if owner.terminal() || owner.handled || owner.deleted {
                return Ok(());
            }
            let mut total: i64 = c
                .query_row(
                    "SELECT COALESCE(SUM(length(audio)),0) FROM speech_audio",
                    [],
                    |r| r.get(0),
                )
                .map_err(error)?;
            while total + audio.len() as i64 > budget {
                let victim: Option<String> = c
                    .query_row(
                        "SELECT a.job_id FROM speech_audio a JOIN jobs j ON j.id=a.job_id WHERE j.status IN ('completed','skipped','expired','cancelled') AND a.job_id<>?1 ORDER BY COALESCE(CAST(json_extract(j.data,'$.updated_at') AS INTEGER), j.created_at), j.id LIMIT 1",
                        [&id],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(error)?;
                let Some(victim) = victim else { break };
                c.execute("DELETE FROM speech_audio WHERE job_id=?1", [victim])
                    .map_err(error)?;
                total = c
                    .query_row(
                        "SELECT COALESCE(SUM(length(audio)),0) FROM speech_audio",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(error)?;
            }
            let mut bytes: i64 = c
                .query_row(
                    "SELECT COALESCE(SUM(length(audio)),0) FROM speech_audio",
                    [],
                    |r| r.get(0),
                )
                .map_err(error)?;
            if bytes + audio.len() as i64 > budget {
                let mut query = c
                    .prepare("SELECT part_key,length(audio) FROM speech_audio WHERE job_id=?1")
                    .map_err(error)?;
                let obsolete = query
                    .query_map([&id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                    .map_err(error)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(error)?;
                drop(query);
                for (old_key, length) in obsolete {
                    if bytes + audio.len() as i64 <= budget {
                        break;
                    }
                    if !owner.speech.parts.iter().any(|part| part.key == old_key) {
                        c.execute(
                            "DELETE FROM speech_audio WHERE job_id=?1 AND part_key=?2",
                            params![id, old_key],
                        )
                        .map_err(error)?;
                        bytes -= length;
                    }
                }
            }
            if audio.len() > 20 * 1024 * 1024 || bytes + audio.len() as i64 > budget {
                return Err("语音缓存达到资源预算，成功片段已保留".into());
            }
            c.execute(
                "INSERT OR IGNORE INTO speech_audio VALUES(?1,?2,?3)",
                params![id, key, audio],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
    }
    pub async fn speech_checkpoint(
        &self,
        id: &str,
        key: &str,
        index: usize,
        started: bool,
    ) -> Result<bool, String> {
        let (id, key) = (id.to_owned(), key.to_owned());
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if job.speech.key != key || job.speech.next > index + 1 {
                return Ok(false);
            }
            if job.speech.next == index
                && (!started || job.speech.parts.get(index).is_some_and(|p| p.welcome))
            {
                job.speech.next += 1;
            }
            let finished = job.speech.next >= job.speech.parts.len();
            if finished&&!started&&!job.playback_run_id.is_empty(){c.execute("UPDATE playback_runs SET finished_at=COALESCE(finished_at,?1) WHERE run_id=?2 AND executor_id=?3",params![now_ms(),job.playback_run_id,job.id]).map_err(error)?;}
            write_job(c, &job)?;
            Ok(finished)
        })
        .await
    }
}

impl Database {
    pub async fn invalidate_translation_tasks(&self) -> Result<(), String> {
        self.call(|c|{let jobs:Vec<Job>=list_json(c,"SELECT data FROM jobs WHERE json_extract(data,'$.content.translation_state') IN ('pending','running','retry','failed')")?;for mut job in jobs{job.content.translation_claim=None;job.content.translation_state="pending".into();job.content.translation_ready_at=0;job.content.translation_attempts=0;write_job(c,&job)?;}Ok(())}).await
    }
}

#[cfg(test)]
#[path = "db_content/tests.rs"]
mod tests;
