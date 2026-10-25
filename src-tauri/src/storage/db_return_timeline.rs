//! Freeze a return batch, prepare its members normally, then speak one ordered script.
use super::*;
use crate::domain::notification_policy as policy;
use chrono::{Local, TimeZone};

pub(super) fn is_timeline(conn: &Connection, id: &str) -> Result<bool, String> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM briefing_members WHERE briefing_job_id=?1 AND episode_id LIKE 'timeline:%')", [id], |row| row.get(0)).map_err(error)
}
fn source(conn: &Connection, job: &Job) -> Result<Option<Source>, String> {
    conn.query_row(
        "SELECT data FROM sources WHERE id=?1",
        [&job.source_id],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(error)?
    .map(decode)
    .transpose()
}
pub(super) fn eligible(conn: &Connection, job: &Job) -> Result<bool, String> {
    Ok(job.kind == "event" && !job.handled && !job.archived && !job.deleted
        && matches!(job.status.as_str(), "pending_summary" | "queued")
        && job.expires_at.is_none_or(|at| at > now_ms())
        && job.speech.next == 0
        && source(conn, job)?.is_some_and(|source| source.enabled && (source.summary_enabled || policy::sender_only(&source)))
        && !conn.query_row("SELECT EXISTS(SELECT 1 FROM playback_runs WHERE job_id=?1 AND completed_at IS NOT NULL)", [&job.id], |row| row.get::<_,bool>(0)).map_err(error)?)
}
pub(super) fn needed(conn: &Connection, jobs: &[Job]) -> Result<bool, String> {
    let mut count = 0;
    let mut reuse_prepared = false;
    for job in jobs {
        if eligible(conn, job)? {
            count += 1;
            reuse_prepared |= source(conn, job)?
                .is_some_and(|source| source.kind == "notification")
                || job.status == "queued"
                || job.summary_retry.attempts > 0;
        }
    }
    Ok(count > 1 && reuse_prepared)
}
pub(super) fn first_time(conn: &Connection, job: &Job) -> Result<i64, String> {
    Ok(notification_policy::events(conn, job)?
        .first()
        .map_or(job.created_at, |event| event.created_at))
}
fn script(conn: &Connection, members: &[Job], language: &str) -> Result<Option<String>, String> {
    let mut ordered = Vec::new();
    for job in members {
        let Some(source) = source(conn, job)? else {
            return Ok(None);
        };
        if !source.enabled || job.deleted || job.archived {
            return Ok(None);
        }
        let events = notification_policy::events(conn, job)?;
        if events.is_empty()
            || events.len() != job.event_ids.len()
            || events.iter().any(|event| event.source_id != source.id)
        {
            return Ok(None);
        }
        let text = if policy::sender_only(&source) {
            policy::announcement(&source, &events, language)
        } else {
            if !source.summary_enabled
                || job.text.trim().is_empty()
                || job.output_language != language
                || job.summary_mode.as_deref() != Some("ai")
            {
                return Ok(None);
            }
            format!(
                "{}{}{}",
                source.name,
                if language == "en" { ": " } else { "：" },
                job.text
            )
        };
        let time = events[0].created_at;
        let label = Local
            .timestamp_millis_opt(time)
            .single()
            .map(|date| {
                date.format(if language == "en" {
                    "%m/%d %H:%M"
                } else {
                    "%m月%d日 %H:%M"
                })
                .to_string()
            })
            .unwrap_or_default();
        ordered.push((
            time,
            job.id.clone(),
            format!(
                "{label}{}{text}",
                if language == "en" { ", " } else { "，" }
            ),
        ));
    }
    ordered.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(Some(
        ordered
            .into_iter()
            .map(|(_, _, text)| text)
            .collect::<Vec<_>>()
            .join("\n\n"),
    ))
}
pub(super) fn speech_matches(conn: &Connection, job: &Job) -> Result<bool, String> {
    let owner = job.replay_of.as_deref().unwrap_or(&job.id);
    let members = briefings::members(conn, owner)?;
    let mut ids: Vec<_> = members
        .iter()
        .flat_map(|member| member.event_ids.iter().cloned())
        .collect();
    let mut expected = job.event_ids.clone();
    ids.sort();
    expected.sort();
    Ok(!members.is_empty()
        && ids == expected
        && job.summary_mode.as_deref() == Some("timeline")
        && script(conn, &members, &job.output_language)?.is_some_and(|text| text == job.text))
}
impl Database {
    pub async fn timeline_member(&self, id: &str) -> Result<bool, String> {
        let id = id.to_owned();
        self.call(move |conn| conn.query_row("SELECT EXISTS(SELECT 1 FROM briefing_members WHERE original_job_id=?1 AND episode_id LIKE 'timeline:%')", [id], |row| row.get(0)).map_err(error)).await
    }
    pub async fn summary_jobs(&self) -> Result<Vec<Job>, String> {
        self.call(|conn| {
            let jobs: Vec<Job> = list_json(conn,"SELECT j.data FROM jobs j WHERE j.status='pending_summary' AND (NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=j.id) OR EXISTS(SELECT 1 FROM briefing_members bm JOIN jobs parent ON parent.id=bm.briefing_job_id WHERE bm.original_job_id=j.id AND bm.episode_id LIKE 'timeline:%' AND parent.status='pending_summary' AND COALESCE(json_extract(parent.data,'$.handled'),0)=0)) ORDER BY j.created_at,j.id")?;
            jobs.into_iter().filter_map(|job| match mail_visibility::project(conn, job) {Ok(Some(job))=>Some(Ok(job)),Ok(None)=>None,Err(error)=>Some(Err(error))}).collect()
        }).await
    }
    pub async fn return_batch_pending(&self) -> Result<bool, String> {
        self.call(|conn| conn.query_row("SELECT EXISTS(SELECT 1 FROM jobs j JOIN briefing_members bm ON bm.briefing_job_id=j.id WHERE j.status='pending_summary' AND bm.episode_id LIKE 'timeline:%' AND COALESCE(json_extract(j.data,'$.handled'),0)=0)", [], |row| row.get(0)).map_err(error)).await
    }
    // Some means this is a timeline parent, even when its members are still preparing.
    pub async fn prepare_return_timeline(
        &self,
        id: &str,
        language: &str,
    ) -> Result<Option<bool>, String> {
        let (id, language) = (id.to_owned(), language.to_owned());
        self.call(move |conn| prepare(conn, &id, &language)).await
    }
}

fn prepare(conn: &mut Connection, id: &str, language: &str) -> Result<Option<bool>, String> {
    let (id, language) = (id.to_owned(), language.to_owned());
    let tx = conn.transaction().map_err(error)?;
    if !is_timeline(&tx, &id)? {
        return Ok(None);
    }
    let mut parent = job_from(&tx, &id)?;
    if parent.status != "pending_summary" || parent.handled {
        return Ok(Some(false));
    }
    // A failed member stays visible for explicit retry; it is never read raw.
    let mut members = briefings::members(&tx, &id)?;
    for job in &members {
        if job.status == "failed" {
            tx.execute(
                "DELETE FROM briefing_members WHERE briefing_job_id=?1 AND original_job_id=?2",
                params![id, job.id],
            )
            .map_err(error)?;
        }
    }
    let mut changed = members.iter().any(|job| job.status == "failed");
    members.retain(|job| job.status != "failed");
    if changed {
        parent.event_ids = members
            .iter()
            .flat_map(|job| job.event_ids.clone())
            .collect();
        notification_policy::order_originals(&tx, &mut parent)?;
        parent.title = format!("返回简报 · {} 条消息", parent.event_ids.len());
        parent.updated_at = now_ms();
        write_job(&tx, &parent)?;
    }
    if !briefings::validate(&tx, &id)? {
        tx.commit().map_err(error)?;
        return Ok(Some(true));
    }
    let mut waiting = false;
    for job in &mut members {
        let source = source(&tx, job)?.ok_or("来源不存在")?;
        if policy::sender_only(&source) {
            let events = notification_policy::events(&tx, job)?;
            let notice = policy::announcement(&source, &events, &language);
            if job.text == notice
                && job.output_language == language
                && job.summary_mode.as_deref() == Some("notification_sender")
                && job.status == "queued"
                && job.mail_presentations.is_empty()
            {
                continue;
            }
            changed = true;
            job.text = notice;
            job.output_language = language.clone();
            job.summary_mode = Some("notification_sender".into());
            job.summary_event_ids = job.event_ids.clone();
            job.summary_retry = Default::default();
            job.mail_presentations.clear();
            job.content = Default::default();
            job.content.translation_state = "not_needed".into();
            job.speech = Default::default();
            job.status = "queued".into();
            write_job(&tx, job)?;
        } else if job.status != "queued"
            || job.output_language != language
            || job.summary_mode.as_deref() != Some("ai")
        {
            waiting = true;
            if job.status == "queued" {
                job.status = "pending_summary".into();
                job.text.clear();
                job.summary_retry = Default::default();
                job.content = Default::default();
                job.speech = Default::default();
                changed = true;
                write_job(&tx, job)?;
            }
        }
    }
    if !waiting {
        if let Some(text) = script(&tx, &members, &language)? {
            parent.text = text;
            parent.output_language = language;
            parent.summary_mode = Some("timeline".into());
            parent.summary_event_ids = parent.event_ids.clone();
            parent.summary_retry = Default::default();
            parent.content = Default::default();
            parent.content.coverage = members
                .iter()
                .flat_map(|member| member.content.coverage.clone())
                .collect();
            parent.content.extended = members.iter().any(|member| member.content.extended);
            parent.mail_presentations = members
                .iter()
                .flat_map(|member| {
                    member
                        .mail_presentations
                        .iter()
                        .cloned()
                        .map(|mut presentation| {
                            if presentation.event_id.is_empty() && member.event_ids.len() == 1 {
                                presentation.event_id = member.event_ids[0].clone();
                            }
                            presentation
                        })
                })
                .collect();
            parent.content.translation_state = "not_needed".into();
            parent.speech = Default::default();
            parent.status = "queued".into();
            parent.ready_at = now_ms();
            parent.updated_at = now_ms();
            parent.wait_reason = None;
            parent.error = None;
            tx.execute("DELETE FROM speech_audio WHERE job_id=?1", [&id])
                .map_err(error)?;
            write_job(&tx, &parent)?;
        }
    }
    tx.commit().map_err(error)?;
    Ok(Some(changed || !waiting))
}

#[cfg(test)]
#[path = "db_return_timeline/tests.rs"]
mod tests;
