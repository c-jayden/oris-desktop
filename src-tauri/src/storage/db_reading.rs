// Lease reading-point work and save derived steps only for the current content revision.
use super::*;
use crate::domain::reading::{Reading, ReadingPoint, VERSION};
pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS reading_steps(job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,derived_key TEXT NOT NULL,step INTEGER NOT NULL,data TEXT NOT NULL,PRIMARY KEY(job_id,derived_key,step));").map_err(error)
}
impl Database {
    pub async fn claim_reading(
        &self,
        id: &str,
        key: String,
        language: String,
        retry: bool,
    ) -> Result<Option<String>, String> {
        let id = id.to_owned();
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if notification_policy::has_private(c, &job)? {
                return Err("此应用仅播报发件人，不对正文使用 AI".into());
            }
            if job.deleted || job.replay_of.is_some() {
                return Err("原记录不可用".into());
            }
            let old = &job.content.reading;
            if old.key == key
                && old.version == VERSION
                && (old.state == "ready"
                    || (!retry && old.state == "failed")
                    || (old.state == "pending"
                        && old.started_at.is_some_and(|at| now_ms() - at < 90_000)))
            {
                return Ok(None);
            }
            let token = uuid::Uuid::new_v4().to_string();
            job.content.reading = Reading {
                version: VERSION.into(),
                key,
                language,
                state: "pending".into(),
                token: Some(token.clone()),
                started_at: Some(now_ms()),
                ..Default::default()
            };
            write_job(c, &job)?;
            Ok(Some(token))
        })
        .await
    }
    pub async fn reading_step(
        &self,
        id: &str,
        key: &str,
        step: usize,
    ) -> Result<Option<serde_json::Value>, String> {
        let (id, key) = (id.to_owned(), key.to_owned());
        self.call(move |c| {
            let raw: Option<String> = c
                .query_row(
                    "SELECT data FROM reading_steps WHERE job_id=?1 AND derived_key=?2 AND step=?3",
                    params![id, key, step],
                    |r| r.get(0),
                )
                .optional()
                .map_err(error)?;
            raw.map(decode).transpose()
        })
        .await
    }
    pub async fn save_reading_step(
        &self,
        id: &str,
        key: &str,
        token: &str,
        step: usize,
        value: serde_json::Value,
    ) -> Result<bool, String> {
        let (id, key, token) = (id.to_owned(), key.to_owned(), token.to_owned());
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if notification_policy::has_private(c, &job)?
                || job.deleted
                || job.content.reading.key != key
                || job.content.reading.token.as_deref() != Some(&token)
            {
                return Ok(false);
            }
            let raw = encode(&value)?;
            let bytes: i64 = c
                .query_row(
                    "SELECT COALESCE(SUM(length(data)),0) FROM reading_steps WHERE job_id=?1",
                    [&id],
                    |r| r.get(0),
                )
                .map_err(error)?;
            if bytes + raw.len() as i64 > 2 * 1024 * 1024 {
                return Err("要点缓存达到预算，原文证据保留".into());
            }
            c.execute(
                "INSERT OR IGNORE INTO reading_steps VALUES(?1,?2,?3,?4)",
                params![id, key, step, raw],
            )
            .map_err(error)?;
            job.content.reading.started_at = Some(now_ms());
            write_job(c, &job)?;
            Ok(true)
        })
        .await
    }
    pub async fn touch_reading(&self, id: &str, key: &str, token: &str) -> Result<bool, String> {
        let (id, key, token) = (id.to_owned(), key.to_owned(), token.to_owned());
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if notification_policy::has_private(c, &job)?
                || job.deleted
                || job.content.reading.key != key
                || job.content.reading.token.as_deref() != Some(&token)
            {
                return Ok(false);
            }
            job.content.reading.started_at = Some(now_ms());
            write_job(c, &job)?;
            Ok(true)
        })
        .await
    }
    pub async fn finish_reading(
        &self,
        id: &str,
        key: &str,
        token: &str,
        result: Result<Vec<ReadingPoint>, String>,
    ) -> Result<bool, String> {
        let (id, key, token) = (id.to_owned(), key.to_owned(), token.to_owned());
        self.call(move |c| {
            let mut job = job_from(c, &id)?;
            if notification_policy::has_private(c, &job)?
                || job.deleted
                || job.content.reading.key != key
                || job.content.reading.token.as_deref() != Some(&token)
            {
                return Ok(false);
            }
            job.content.reading.token = None;
            match result {
                Ok(points) => {
                    job.content.reading.points = points;
                    job.content.reading.state = "ready".into();
                    job.content.reading.error = None
                }
                Err(message) => {
                    job.content.reading.state = "failed".into();
                    job.content.reading.error = Some(message)
                }
            }
            write_job(c, &job)?;
            Ok(true)
        })
        .await
    }
}
