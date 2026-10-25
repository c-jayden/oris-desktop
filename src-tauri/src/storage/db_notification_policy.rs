//! Apply notification speech changes to unfinished work without replacing originals.
use super::*;
use crate::domain::notification_policy as policy;

pub(super) fn reconcile(
    conn: &Connection,
    old: Option<&Source>,
    source: &Source,
) -> Result<(), String> {
    if source.kind != "notification" || old.is_none_or(|old| !policy::policy_changed(old, source)) {
        return Ok(());
    }
    if policy::sender_only(source) {
        // Explicit original reads and replays retain their original event links.
        // Cancel unfinished copies too, while preserving completed history.
        let mut statement=conn.prepare("SELECT data FROM jobs WHERE source_id<>?1 AND status NOT IN ('completed','cancelled','skipped','expired') AND NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.briefing_job_id=jobs.id AND bm.episode_id LIKE 'timeline:%') AND EXISTS(SELECT 1 FROM events e,json_each(jobs.data,'$.event_ids') ids WHERE e.id=ids.value AND e.source_id=?1)").map_err(error)?;
        let copies = statement
            .query_map([&source.id], |row| row.get::<_, String>(0))
            .map_err(error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error)?;
        drop(statement);
        for raw in copies {
            let mut copy: Job = decode(raw)?;
            copy.status = "cancelled".into();
            copy.wait_reason = Some("通知已改为仅播报发件人，旧正文播报已取消".into());
            copy.speech = Default::default();
            copy.updated_at = now_ms();
            conn.execute("DELETE FROM speech_audio WHERE job_id=?1", [&copy.id])
                .map_err(error)?;
            write_job(conn, &copy)?;
        }
    }

    let mut statement = conn.prepare("SELECT data FROM jobs WHERE source_id=?1 AND status NOT IN ('completed','cancelled','skipped','expired') AND COALESCE(json_extract(data,'$.handled'),0)=0 AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND COALESCE(json_extract(data,'$.archived'),0)=0").map_err(error)?;
    let rows = statement
        .query_map([&source.id], |row| row.get::<_, String>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(statement);
    for raw in rows {
        let mut job: Job = decode(raw)?;
        job.status = "pending_summary".into();
        job.text.clear();
        job.summary_mode = None;
        job.summary_retry = Default::default();
        job.content = Default::default();
        job.speech = Default::default();
        job.error = None;
        job.wait_reason = None;
        job.updated_at = now_ms();
        conn.execute("DELETE FROM speech_audio WHERE job_id=?1", [&job.id])
            .map_err(error)?;
        write_job(conn, &job)?;
    }
    Ok(())
}

pub(super) fn events(conn: &Connection, job: &Job) -> Result<Vec<EventRecord>, String> {
    let mut rows = Vec::new();
    for id in &job.event_ids {
        let raw: Option<String> = conn
            .query_row("SELECT data FROM events WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(error)?;
        if let Some(raw) = raw {
            rows.push(decode::<EventRecord>(raw)?);
        }
    }
    rows.sort_by_key(|event| event.created_at);
    Ok(rows)
}
pub(super) fn order_originals(conn: &Connection, job: &mut Job) -> Result<(), String> {
    let originals = events(conn, job)?;
    if originals.len() != job.event_ids.len() {
        return Err("通知原始记录不完整，暂不合并".into());
    }
    job.event_ids = originals.iter().map(|event| event.id.clone()).collect();
    job.original_text = originals
        .iter()
        .map(|event| event.body.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok(())
}

fn private_sources(conn: &Connection, job: &Job) -> Result<Vec<Source>, String> {
    let mut statement = conn.prepare("SELECT DISTINCT s.data FROM sources s WHERE (s.id=?2 OR s.id IN (SELECT source_id FROM events WHERE id IN (SELECT value FROM json_each(?1))) OR s.id IN (SELECT source_id FROM jobs WHERE id=?3)) AND json_extract(s.data,'$.kind')='notification' AND json_extract(s.data,'$.config.sender_only')=1").map_err(error)?;
    let rows = statement
        .query_map(
            params![encode(&job.event_ids)?, job.source_id, job.replay_of],
            |row| row.get::<_, String>(0),
        )
        .map_err(error)?;
    rows.map(|row| decode(row.map_err(error)?)).collect()
}
fn missing_notification_source(conn: &Connection, job: &Job) -> Result<bool, String> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM events e WHERE e.id IN (SELECT value FROM json_each(?1)) AND json_extract(e.data,'$.source_kind')='notification' AND NOT EXISTS(SELECT 1 FROM sources s WHERE s.id=e.source_id))",[encode(&job.event_ids)?],|row|row.get(0)).map_err(error)
}
pub(super) fn has_private(conn: &Connection, job: &Job) -> Result<bool, String> {
    Ok(missing_notification_source(conn, job)? || !private_sources(conn, job)?.is_empty())
}
pub(super) fn allowed(conn: &Connection, job: &Job) -> Result<bool, String> {
    if missing_notification_source(conn, job)? {
        return Ok(false);
    }
    if return_timeline::is_timeline(conn, job.replay_of.as_deref().unwrap_or(&job.id))? {
        return return_timeline::speech_matches(conn, job);
    }
    let sources = private_sources(conn, job)?;
    if sources.is_empty() {
        return Ok(true);
    }
    if sources.len() != 1 || job.summary_mode.as_deref() != Some("notification_sender") {
        return Ok(false);
    }
    let events = events(conn, job)?;
    Ok(!events.is_empty()
        && events.iter().all(|event| event.source_id == sources[0].id)
        && job.text == policy::announcement(&sources[0], &events, &job.output_language))
}
impl Database {
    pub async fn job_has_private_notifications(&self, job: &Job) -> Result<bool, String> {
        let job = job.clone();
        self.call(move |conn| has_private(conn, &job)).await
    }
    pub async fn notification_playback_allowed(&self, job: &Job) -> Result<bool, String> {
        let job = job.clone();
        self.call(move |conn| allowed(conn, &job)).await
    }
    pub async fn prepare_notification_notice(
        &self,
        id: &str,
        language: &str,
    ) -> Result<bool, String> {
        let id = id.to_owned();
        let language = language.to_owned();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let mut job = job_from(&tx, &id)?;
            let raw: Option<String> = tx
                .query_row(
                    "SELECT data FROM sources WHERE id=?1",
                    [&job.source_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(error)?;
            let Some(raw) = raw else {
                return Ok(false);
            };
            let source: Source = decode(raw)?;
            if !source.enabled
                || !policy::sender_only(&source)
                || job.terminal()
                || job.handled
                || job.deleted
                || job.archived
                || job.ready_at > now_ms()
            {
                return Ok(false);
            }
            let events = events(&tx, &job)?;
            if events.is_empty() {
                return Ok(false);
            }
            job.text = policy::announcement(&source, &events, &language);
            job.output_language = language;
            job.summary_mode = Some("notification_sender".into());
            job.summary_event_ids = job.event_ids.clone();
            job.summary_retry = Default::default();
            job.content = Default::default();
            job.speech = Default::default();
            job.content.translation_state = "not_needed".into();
            job.status = "queued".into();
            job.error = None;
            job.wait_reason = None;
            job.updated_at = now_ms();
            tx.execute("DELETE FROM speech_audio WHERE job_id=?1", [&id])
                .map_err(error)?;
            write_job(&tx, &job)?;
            tx.commit().map_err(error)?;
            Ok(true)
        })
        .await
    }
}

#[cfg(test)]
#[path = "db_notification_policy/tests.rs"]
mod tests;
