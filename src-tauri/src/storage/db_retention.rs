//! History clearing and bounded retention.
use super::*;
impl Database {
    pub async fn clear_history(&self) -> Result<(), String> {
        self.call(|c| {
            let tx = c.transaction().map_err(error)?;
            receipts::retire_all(&tx)?;
            tx.execute_batch("DELETE FROM mail_language_cache;DELETE FROM external_batches;DELETE FROM mail_visibility;DELETE FROM mail_review_scope_delivery;DELETE FROM mail_review_members;DELETE FROM mail_reviews;UPDATE mail_ledger SET message_json=NULL,header_json=NULL,body_state='expired',body_error=NULL,analysis_json=NULL,error=NULL,claimed_run=NULL,reminded_at=NULL,analysis_state=CASE WHEN analysis_state='done' THEN 'expired' ELSE 'pending' END;DELETE FROM briefing_members;DELETE FROM events WHERE NOT EXISTS(SELECT 1 FROM jobs j,json_each(j.data,'$.event_ids') ids WHERE ids.value=events.id AND json_extract(j.data,'$.kind')='reminder');DELETE FROM jobs WHERE json_extract(data,'$.kind')!='reminder';UPDATE control_operations SET state='cancelled' WHERE principal='automation' AND state='accepted';UPDATE automation_dispatches SET rule_json=NULL,payload_json=NULL;DELETE FROM automation_runs;DELETE FROM meta WHERE key IN ('backlog_pending','backlog_episode');").map_err(error)?;
            search::prune_orphans(&tx)?;
            tx.commit().map_err(error)?;
            let mode: i64 = c
                .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
                .unwrap_or(0);
            if mode == 2 {
                let _ = c.execute_batch("PRAGMA incremental_vacuum(64);");
            } else {
                let _ = c.execute_batch("PRAGMA auto_vacuum=INCREMENTAL; VACUUM;");
            }
            Ok(())
        }).await
    }
    // Remove old records, but leave jobs that are currently playing or preparing audio.
    pub async fn prune(&self, days: u32) -> Result<(), String> {
        // Zero is an explicit unlimited retention setting, never an immediate cutoff.
        if days == 0 {
            return Ok(());
        }
        let cutoff = now_ms() - (days as i64) * 86400000;
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            tx.execute("UPDATE mail_ledger SET message_json=NULL,header_json=NULL,body_state='expired',body_error=NULL,analysis_json=NULL,error=NULL,analysis_state=CASE WHEN analysis_state='done' THEN 'expired' ELSE analysis_state END WHERE synced_at<?1 AND analysis_state!='working'",[cutoff]).map_err(error)?;
            tx.execute("DELETE FROM mail_language_cache WHERE key IN (SELECT key FROM mail_ledger WHERE analysis_json IS NULL)",[]).map_err(error)?;
            tx.execute("DELETE FROM automation_runs WHERE created_at<?1", [cutoff])
                .map_err(error)?;
            tx.execute("DELETE FROM briefing_members WHERE briefing_job_id IN (SELECT id FROM jobs WHERE created_at<?1 AND COALESCE(json_extract(data,'$.archived'),0)=0 AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND status IN ('completed','cancelled','skipped','expired'))", [cutoff]).map_err(error)?;
            tx.execute(
                "DELETE FROM jobs WHERE NOT (json_extract(data,'$.kind')='reminder' AND COALESCE(json_extract(data,'$.handled'),0)=0 AND status!='cancelled') AND created_at<?1 AND COALESCE(json_extract(data,'$.archived'),0)=0 AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND status IN ('completed','cancelled','skipped','expired') AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id OR bm.briefing_job_id=jobs.id)",
                [cutoff],
            )
            .map_err(error)?;
            tx.execute("DELETE FROM events WHERE created_at<?1 AND NOT EXISTS (SELECT 1 FROM external_batch_members m JOIN external_batches b ON b.id=m.batch_id WHERE m.event_id=events.id AND b.state IN ('collecting','ready','recovering','processing')) AND NOT EXISTS (SELECT 1 FROM jobs j, json_each(j.data,'$.event_ids') ids WHERE ids.value=events.id)", [cutoff]).map_err(error)?;
            tx.execute("DELETE FROM external_batches WHERE first_at<?1 AND state IN ('done','cancelled','filtered','expired') AND NOT EXISTS(SELECT 1 FROM jobs WHERE jobs.id=external_batches.id)",[cutoff]).map_err(error)?;
            tx.execute("UPDATE mail_review_scope_delivery SET summary_text=NULL,detail_text=NULL WHERE NOT EXISTS(SELECT 1 FROM jobs WHERE jobs.id=mail_review_scope_delivery.job_id OR jobs.id=mail_review_scope_delivery.last_replay_job)",[]).map_err(error)?;
            receipts::retire_missing(&tx)?;
            search::prune_orphans(&tx)?;
            usage::prune_old(&tx, 30)?;
            tx.commit().map_err(error)?;
            let _ = c.execute_batch("PRAGMA incremental_vacuum(64);");
            Ok(())
        })
        .await
    }
}
