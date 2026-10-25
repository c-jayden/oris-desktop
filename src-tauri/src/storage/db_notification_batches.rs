//! Consolidate waiting notifications at policy changes and the return boundary.
use super::*;
use crate::domain::notification_policy as policy;

// Called inside the caller's transaction, serialized with ingestion and claims.
// Receipts move with the originals so repeated OS snapshots cannot recreate rows.
pub(super) fn consolidate(conn: &Connection, source: &Source) -> Result<(), String> {
    if source.kind != "notification" {
        return Ok(());
    }
    let mut statement = conn.prepare("SELECT data FROM jobs WHERE source_id=?1 AND status IN ('pending_summary','queued','failed') AND NOT EXISTS(SELECT 1 FROM briefing_members WHERE original_job_id=jobs.id) AND NOT EXISTS(SELECT 1 FROM playback_runs WHERE job_id=jobs.id AND completed_at IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM playback_baselines WHERE job_id=jobs.id AND earlier_unknown=1) ORDER BY created_at,id").map_err(error)?;
    let rows = statement
        .query_map([&source.id], |row| row.get::<_, String>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(statement);
    let now = now_ms();
    let mut groups: Vec<(String, Vec<Job>)> = Vec::new();
    for raw in rows {
        let job: Job = decode(raw)?;
        if job.kind != "event"
            || job.handled
            || job.deleted
            || job.archived
            || job.expires_at.is_some_and(|at| at <= now)
        {
            continue;
        }
        let originals = notification_policy::events(conn, &job)?;
        if originals.is_empty()
            || originals.len() != job.event_ids.len()
            || originals
                .iter()
                .any(|event| event.handled || event.source_id != source.id)
        {
            continue;
        }
        let Some(sender) = policy::event_sender(source, &originals[0]) else {
            continue;
        };
        if !originals
            .iter()
            .all(|event| policy::event_sender(source, event).as_deref() == Some(&sender))
        {
            continue;
        }
        // Keep priority and the existing bounded AI input. Expired rows were excluded.
        let group = groups.iter_mut().rev().find(|(name, members)| {
            name == &sender
                && members[0].priority == job.priority
                && members.iter().map(|j| j.event_ids.len()).sum::<usize>() + job.event_ids.len()
                    <= 20
                && members
                    .iter()
                    .map(|j| j.original_text.chars().count() + 2)
                    .sum::<usize>()
                    + job.original_text.chars().count()
                    <= 10_000
        });
        if let Some((_, members)) = group {
            members.push(job);
        } else {
            groups.push((sender, vec![job]));
        }
    }
    for (sender, mut members) in groups {
        if members.len() < 2 {
            continue;
        }
        let mut target = members.remove(0);
        for absorbed in members {
            // A batch stays valid until its newest member expires. No expired
            // input is revived, and a member without a TTL keeps the batch durable.
            target.expires_at = match (target.expires_at, absorbed.expires_at) {
                (Some(left), Some(right)) => Some(left.max(right)),
                _ => None,
            };
            target.event_ids.extend(absorbed.event_ids);
            conn.execute(
                "UPDATE receipts SET job_id=?1 WHERE job_id=?2",
                params![target.id, absorbed.id],
            )
            .map_err(error)?;
            // Preserve unsuccessful attempt history when its waiting row disappears.
            conn.execute("UPDATE playback_runs SET job_id=?1,executor_id=CASE WHEN executor_id=?2 THEN ?1 ELSE executor_id END WHERE job_id=?2", params![target.id, absorbed.id]).map_err(error)?;
            conn.execute("DELETE FROM jobs WHERE id=?1", [&absorbed.id])
                .map_err(error)?;
        }
        notification_policy::order_originals(conn, &mut target)?;
        conn.execute("UPDATE playback_runs SET finished_at=COALESCE(finished_at,?2) WHERE job_id=?1 AND completed_at IS NULL", params![target.id, now]).map_err(error)?;
        target.playback_run_id.clear();
        target.title = sender;
        target.source_name = source.name.clone();
        target.status = "pending_summary".into();
        target.text.clear();
        target.summary_mode = None;
        target.summary_event_ids.clear();
        target.summary_retry = Default::default();
        target.content = Default::default();
        target.speech = Default::default();
        target.error = None;
        target.wait_reason = None;
        target.ready_at = now;
        target.merge_until = now;
        target.updated_at = now;
        conn.execute("DELETE FROM speech_audio WHERE job_id=?1", [&target.id])
            .map_err(error)?;
        write_job(conn, &target)?;
    }
    Ok(())
}

pub(super) fn consolidate_pending(conn: &Connection) -> Result<(), String> {
    for source in list_json::<Source>(
        conn,
        "SELECT data FROM sources WHERE json_extract(data,'$.kind')='notification'",
    )? {
        consolidate(conn, &source)?;
    }
    Ok(())
}

impl Database {
    // Business queue changes must run after installation recovery has audited
    // its conserved ledgers, never from Database::recover or file reconciliation.
    pub async fn consolidate_notifications(&self, source_id: Option<&str>) -> Result<(), String> {
        let source_id = source_id.map(str::to_owned);
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            if let Some(id) = source_id {
                briefings::invalidate_source(&tx, &id)?;
                let raw: String = tx
                    .query_row("SELECT data FROM sources WHERE id=?1", [id], |row| {
                        row.get(0)
                    })
                    .map_err(error)?;
                consolidate(&tx, &decode::<Source>(raw)?)?;
                briefings::set_pending(&tx)?;
            } else {
                consolidate_pending(&tx)?;
            }
            tx.commit().map_err(error)
        })
        .await
    }
}
