//! Content-free acknowledgements outlive history retention. Forgetting a visible
//! message must not turn a source's retry into a new playback or script intent.
use super::*;

pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS receipt_tombstones(
        job_id TEXT PRIMARY KEY,source_id TEXT NOT NULL,created_at INTEGER NOT NULL,state TEXT NOT NULL);").map_err(error)
}
pub(super) fn retire_all(c: &Connection) -> Result<(), String> {
    c.execute("INSERT OR IGNORE INTO receipt_tombstones SELECT job_id,source_id,MIN(created_at),'cancelled' FROM receipts GROUP BY job_id", []).map_err(error)?;
    Ok(())
}
pub(super) fn retire_missing(c: &Connection) -> Result<(), String> {
    c.execute("INSERT OR IGNORE INTO receipt_tombstones SELECT r.job_id,r.source_id,MIN(r.created_at),'expired' FROM receipts r WHERE NOT EXISTS(SELECT 1 FROM jobs j WHERE j.id=r.job_id) AND NOT EXISTS(SELECT 1 FROM external_batches b WHERE b.id=r.job_id) GROUP BY r.job_id", []).map_err(error)?;
    Ok(())
}
pub(super) fn acknowledgement(c: &Connection, id: &str) -> Result<Job, String> {
    let (source, created, state): (String, i64, String) = c
        .query_row(
            "SELECT source_id,created_at,state FROM receipt_tombstones WHERE job_id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(error)?;
    Ok(Job {
        replay_of: None,
        playback_run_id: String::new(),
        playback_history: Default::default(),
        content: Default::default(),
        speech: Default::default(),
        summary_retry: Default::default(),
        mail_presentations: Vec::new(),
        output_language: String::new(),
        summary_event_ids: Vec::new(),
        summary_mode: None,
        delivery_mode: None,
        archived: false,
        deleted: true,
        id: id.into(),
        source_id: source,
        source_name: String::new(),
        kind: "receipt".into(),
        title: String::new(),
        text: String::new(),
        original_text: String::new(),
        event_ids: Vec::new(),
        status: state,
        wait_reason: None,
        error: None,
        priority: "normal".into(),
        sensitivity: "normal".into(),
        created_at: created,
        updated_at: created,
        ready_at: 0,
        merge_until: 0,
        expires_at: None,
        handled: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    async fn setup(debounce: bool) -> (tempfile::TempDir, Database, Source) {
        let directory = tempfile::tempdir().unwrap();
        let db = Database::open(&directory.path().join("oris.sqlite")).unwrap();
        let source = Source {
            revision: 0,
            id: "fixture".into(),
            name: "Fixture source".into(),
            kind: "webhook".into(),
            enabled: true,
            summary_enabled: false,
            token_hint: None,
            sensitivity: "normal".into(),
            config: serde_json::json!({"debounce_enabled":debounce}),
            created_at: now_ms(),
        };
        db.save_source(&source, None).await.unwrap();
        (directory, db, source)
    }
    #[tokio::test]
    async fn clear_keeps_retry_acknowledgements_for_jobs_and_buffered_batches() {
        for debounce in [false, true] {
            let (directory, db, source) = setup(debounce).await;
            let input = Incoming {
                text: "Private fixture body".into(),
                ..Default::default()
            };
            let (first, _) = db
                .ingest(
                    source.clone(),
                    input.clone(),
                    "event".into(),
                    Some("fixed-key".into()),
                    5,
                )
                .await
                .unwrap();
            db.clear_history().await.unwrap();
            drop(db);
            let db = Database::open(&directory.path().join("oris.sqlite")).unwrap();
            let (retry, new) = db
                .ingest(
                    source.clone(),
                    input.clone(),
                    "event".into(),
                    Some("fixed-key".into()),
                    5,
                )
                .await
                .unwrap();
            assert!(!new);
            assert_eq!(retry.id, first.id);
            assert!(retry.deleted);
            assert_eq!(retry.status, "cancelled");
            assert!(retry.original_text.is_empty());
            assert!(db.jobs().await.unwrap().is_empty());
            assert!(db
                .ingest(
                    source,
                    Incoming {
                        text: "Changed".into(),
                        ..input
                    },
                    "event".into(),
                    Some("fixed-key".into()),
                    5
                )
                .await
                .unwrap_err()
                .starts_with("IDEMPOTENCY_CONFLICT"));
            assert!(db.claim_script().await.unwrap().is_none());
        }
    }
    #[tokio::test]
    async fn retention_keeps_receipts_without_retaining_message_content() {
        let (_directory, db, source) = setup(false).await;
        let input = Incoming {
            text: "Private fixture body".into(),
            ..Default::default()
        };
        let (job, _) = db
            .ingest(
                source.clone(),
                input.clone(),
                "speak".into(),
                Some("fixed-key".into()),
                0,
            )
            .await
            .unwrap();
        let id = job.id.clone();
        db.call(move |c| {
            c.execute(
                "UPDATE jobs SET created_at=0,status='completed' WHERE id=?1",
                [id],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
        .unwrap();
        db.prune(1).await.unwrap();
        let (retry, new) = db
            .ingest(source, input, "speak".into(), Some("fixed-key".into()), 0)
            .await
            .unwrap();
        assert!(!new);
        assert_eq!(retry.id, job.id);
        assert_eq!(retry.status, "expired");
        assert!(retry.text.is_empty());
        assert!(db.jobs().await.unwrap().is_empty());
    }
}
