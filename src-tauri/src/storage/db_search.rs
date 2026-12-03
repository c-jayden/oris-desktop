//! Full-text search index (SQLite FTS5 trigram) and generated-column indexes for jobs.
use super::*;

const FTS_INDEX_VERSION: &str = "2";

fn existing_columns(
    conn: &Connection,
    table: &str,
) -> Result<std::collections::HashSet<String>, String> {
    // Use table_xinfo because PRAGMA table_info omits VIRTUAL generated columns.
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_xinfo({table})"))
        .map_err(error)?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(error)?;
    let mut columns = std::collections::HashSet::new();
    for row in rows {
        columns.insert(row.map_err(error)?);
    }
    Ok(columns)
}

pub(super) fn initialize(conn: &Connection) -> Result<(), String> {
    let cols = existing_columns(conn, "jobs")?;
    if cols.contains("created_at") && cols.contains("data") {
        let generated = [
            (
                "is_deleted",
                "ALTER TABLE jobs ADD COLUMN is_deleted INTEGER GENERATED ALWAYS AS (COALESCE(json_extract(data,'$.deleted'),0)) VIRTUAL",
            ),
            (
                "is_archived",
                "ALTER TABLE jobs ADD COLUMN is_archived INTEGER GENERATED ALWAYS AS (COALESCE(json_extract(data,'$.archived'),0)) VIRTUAL",
            ),
            (
                "is_handled",
                "ALTER TABLE jobs ADD COLUMN is_handled INTEGER GENERATED ALWAYS AS (COALESCE(json_extract(data,'$.handled'),0)) VIRTUAL",
            ),
            (
                "job_kind",
                "ALTER TABLE jobs ADD COLUMN job_kind TEXT GENERATED ALWAYS AS (COALESCE(json_extract(data,'$.kind'),'')) VIRTUAL",
            ),
        ];
        for (name, sql) in generated {
            if !cols.contains(name) {
                conn.execute(sql, []).map_err(error)?;
            }
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS jobs_visible_created ON jobs(is_deleted, is_archived, is_handled, created_at DESC, id DESC);
             CREATE INDEX IF NOT EXISTS jobs_kind_handled ON jobs(job_kind, is_deleted, is_handled, ready_at DESC);",
        )
        .map_err(error)?;
    }

    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS jobs_fts USING fts5(job_id UNINDEXED, content, tokenize='trigram');
         CREATE TABLE IF NOT EXISTS jobs_fts_indexed(job_id TEXT PRIMARY KEY);",
    )
    .map_err(error)?;

    let current_version: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key='fts5_index_version'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(error)?;
    if current_version.as_deref() != Some(FTS_INDEX_VERSION) {
        conn.execute_batch("DELETE FROM jobs_fts; DELETE FROM jobs_fts_indexed;")
            .map_err(error)?;
        let all_active: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT data FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0")
                .map_err(error)?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(error)?;
            rows.map(|r| r.map_err(error)).collect::<Result<_, _>>()?
        };
        // Tables were just cleared: insert directly in O(N) without per-row DELETE scans on UNINDEXED job_id.
        for raw in all_active {
            if let Ok(job) = decode::<Job>(raw) {
                insert_job_unchecked(conn, &job)?;
            }
        }
        conn.execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES('fts5_index_version',?1)",
            [FTS_INDEX_VERSION],
        )
        .map_err(error)?;
        return Ok(());
    }

    // Backfill only active jobs absent from the primary-keyed jobs_fts_indexed table (O(log N) probe).
    let missing: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT j.data FROM jobs j
                 LEFT JOIN jobs_fts_indexed i ON i.job_id=j.id
                 WHERE COALESCE(json_extract(j.data,'$.deleted'),0)=0
                 AND i.job_id IS NULL",
            )
            .map_err(error)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(error)?;
        rows.map(|r| r.map_err(error)).collect::<Result<_, _>>()?
    };
    for raw in missing {
        if let Ok(job) = decode::<Job>(raw) {
            sync_job(conn, &job)?;
        }
    }
    Ok(())
}

fn build_fts_content(conn: &Connection, job: &Job) -> String {
    let mut content = String::new();
    for piece in [&job.title, &job.text, &job.source_name] {
        let trimmed = piece.trim();
        if !trimmed.is_empty() {
            if !content.is_empty() {
                content.push('\n');
            }
            content.push_str(trimmed);
        }
    }
    let original = job.original_text.trim();
    if !original.is_empty() && original != job.text.trim() {
        if !content.is_empty() {
            content.push('\n');
        }
        content.push_str(original);
    }
    for event_id in &job.event_ids {
        let raw: Option<String> = conn
            .query_row("SELECT data FROM events WHERE id=?1", [event_id], |row| {
                row.get(0)
            })
            .optional()
            .ok()
            .flatten();
        if let Some(raw) = raw {
            if let Ok(event) = decode::<EventRecord>(raw) {
                for piece in [&event.title, &event.body, &event.source] {
                    let trimmed = piece.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if !content.is_empty() {
                        content.push('\n');
                    }
                    content.push_str(trimmed);
                }
            }
        }
    }
    content
}

fn insert_job_unchecked(conn: &Connection, job: &Job) -> Result<(), String> {
    if job.deleted {
        return Ok(());
    }
    let content = build_fts_content(conn, job);
    conn.execute(
        "INSERT INTO jobs_fts(job_id, content) VALUES(?1, ?2)",
        params![job.id, content],
    )
    .map_err(error)?;
    conn.execute(
        "INSERT OR REPLACE INTO jobs_fts_indexed(job_id) VALUES(?1)",
        [&job.id],
    )
    .map_err(error)?;
    Ok(())
}

pub(super) fn sync_job(conn: &Connection, job: &Job) -> Result<(), String> {
    // Skip quietly in minimal unit-test fixtures that do not initialize jobs_fts.
    let fts_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='jobs_fts')",
            [],
            |row| row.get(0),
        )
        .map_err(error)?;
    if !fts_exists {
        return Ok(());
    }
    conn.execute("DELETE FROM jobs_fts WHERE job_id=?1", [&job.id])
        .map_err(error)?;
    conn.execute("DELETE FROM jobs_fts_indexed WHERE job_id=?1", [&job.id])
        .map_err(error)?;
    insert_job_unchecked(conn, job)?;
    Ok(())
}

pub(super) fn prune_orphans(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "DELETE FROM jobs_fts WHERE job_id NOT IN (SELECT id FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0)",
        [],
    )
    .map_err(error)?;
    conn.execute(
        "DELETE FROM jobs_fts_indexed WHERE job_id NOT IN (SELECT id FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0)",
        [],
    )
    .map_err(error)?;
    Ok(())
}

/// Format a literal phrase expression for SQLite FTS5 `trigram` matching (for >= 3 chars).
pub(super) fn fts_trigram_query(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() < 3 {
        return None;
    }
    let escaped = trimmed.replace('"', "\"\"");
    Some(format!("\"{escaped}\""))
}

/// Format an escaped SQL `LIKE` pattern for 1-2 character queries (below trigram length).
pub(super) fn like_substring_pattern(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len() + 2);
    escaped.push('%');
    for ch in raw.trim().to_lowercase().chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('%');
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fts5_search_finds_chinese_and_english_records_past_1024_rows() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("fts.sqlite")).unwrap();
        let source = Source {
            revision: 0,
            id: "src-fts".into(),
            name: "FTS Source".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let (needle, _) = db
            .ingest(
                source.clone(),
                Incoming {
                    title: "财务对账".into(),
                    text: "请核对本月电子发票 Invoice-9981".into(),
                    ..Default::default()
                },
                "speak".into(),
                Some("needle-0".into()),
                0,
            )
            .await
            .unwrap();
        // Insert 1,100 newer filler rows directly so the needle sits beyond the old 1024-row scan cap.
        db.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let base = now_ms() + 10_000;
            for i in 0..1_100 {
                let id = format!("filler-{i}");
                let ts = base + i as i64;
                let job = Job {
                    replay_of: None,
                    playback_run_id: String::new(),
                    playback_history: Default::default(),
                    content: Default::default(),
                    speech: Default::default(),
                    summary_retry: Default::default(),
                    mail_presentations: Vec::new(),
                    output_language: "zh".into(),
                    summary_event_ids: Vec::new(),
                    summary_mode: None,
                    delivery_mode: None,
                    archived: false,
                    deleted: false,
                    id: id.clone(),
                    source_id: "src-fts".into(),
                    source_name: "FTS Source".into(),
                    kind: "speak".into(),
                    title: format!("常规更新 {i}"),
                    text: format!("日常状态播报 {i}"),
                    original_text: format!("日常状态播报 {i}"),
                    event_ids: Vec::new(),
                    status: "completed".into(),
                    wait_reason: None,
                    error: None,
                    priority: "normal".into(),
                    sensitivity: "normal".into(),
                    created_at: ts,
                    updated_at: ts,
                    ready_at: ts,
                    merge_until: ts,
                    expires_at: None,
                    handled: false,
                };
                write_job(&tx, &job)?;
            }
            tx.commit().map_err(error)
        })
        .await
        .unwrap();

        // 3+ char Chinese substring (trigram FTS5)
        let zh = db
            .messages(queries::MessageQuery {
                search: Some("电子发票".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(zh.items.len(), 1);
        assert_eq!(zh.items[0].id, needle.id);

        // 3+ char case-insensitive English + punctuation (escaped FTS5 phrase)
        let en = db
            .messages(queries::MessageQuery {
                search: Some("invoice-9981".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(en.items.len(), 1);
        assert_eq!(en.items[0].id, needle.id);

        // 2-char Chinese substring (LIKE fallback on FTS content, also past 1024 rows)
        let short = db
            .messages(queries::MessageQuery {
                search: Some("对账".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(short.items.len(), 1);
        assert_eq!(short.items[0].id, needle.id);
    }

    #[tokio::test]
    async fn fts5_indexes_long_mail_tail_past_32k_chars_and_uses_indexed_tracker() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("fts-long.sqlite");
        let needle_id = {
            let db = Database::open(&db_path).unwrap();
            let source = Source {
                revision: 0,
                id: "src-mail-long".into(),
                name: "Long Mail".into(),
                kind: "mail".into(),
                enabled: true,
                sensitivity: "normal".into(),
                summary_enabled: false,
                token_hint: None,
                config: serde_json::json!({}),
                created_at: 1,
            };
            db.save_source(&source, None).await.unwrap();
            let long_body = format!(
                "发件人：billing@example.com\n{}Order confirmation tail code: ORD-TAIL-88421",
                "Filler invoice line item details. ".repeat(1_200)
            );
            assert!(long_body.chars().count() > 36_000);
            let (job, _) = db
                .ingest(
                    source,
                    Incoming {
                        title: "Monthly statement".into(),
                        body: long_body,
                        ..Default::default()
                    },
                    "event".into(),
                    Some("long-mail-1".into()),
                    0,
                )
                .await
                .unwrap();
            job.id
        };

        // Reopen database: indexed tracker avoids full rebuild and tail order ID remains searchable.
        let reopened = Database::open(&db_path).unwrap();
        let found = reopened
            .messages(queries::MessageQuery {
                search: Some("ORD-TAIL-88421".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].id, needle_id);
        let tracked: i64 = reopened
            .call(|conn| {
                conn.query_row("SELECT COUNT(*) FROM jobs_fts_indexed", [], |r| r.get(0))
                    .map_err(error)
            })
            .await
            .unwrap();
        assert_eq!(tracked, 1);
    }

    #[tokio::test]
    async fn next_delivery_wake_ms_reads_reminder_plan_json_next_at_and_audio_cache_evicts_cleanly()
    {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("wake-and-cache.sqlite")).unwrap();
        let source = Source {
            revision: 0,
            id: "local-ui".into(),
            name: "Local".into(),
            kind: "local".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();

        // 1. Insert a recurring reminder plan with next_at in JSON and confirm next_delivery_wake_ms succeeds without SQL error.
        let plan_due = now_ms() + 120_000;
        db.call(move |conn| {
            let plan = serde_json::json!({
                "id": "plan-1",
                "source_id": "local-ui",
                "key": "daily-standup",
                "title": "Standup",
                "text": "Standup",
                "schedule": { "kind": "once", "at": "2099-01-01T09:00:00+08:00" },
                "end": {},
                "emitted": 0,
                "next_at": plan_due,
                "paused": false,
                "cancelled": false,
                "created_at": 1
            })
            .to_string();
            conn.execute(
                "INSERT INTO reminder_plans(id, source_id, data) VALUES('plan-1', 'local-ui', ?1)",
                [plan],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(db.next_delivery_wake_ms().await.unwrap(), Some(plan_due));

        // 2. Exceed speech audio cache budget and verify eviction uses json updated_at without `no such column: j.updated_at`.
        let (old_job, _) = db
            .ingest(
                source.clone(),
                Incoming {
                    text: "Old completed audio".into(),
                    ..Default::default()
                },
                "speak".into(),
                Some("cache-old".into()),
                0,
            )
            .await
            .unwrap();
        let (new_job, _) = db
            .ingest(
                source,
                Incoming {
                    text: "Active audio".into(),
                    ..Default::default()
                },
                "speak".into(),
                Some("cache-new".into()),
                0,
            )
            .await
            .unwrap();
        db.cache_speech_audio_with_budget(&old_job.id, "p1", vec![1u8; 800], 1024)
            .await
            .unwrap();
        db.complete_job(&old_job.id).await.unwrap();

        // Caching 600 bytes exceeds the 1024-byte test budget -> must evict completed old_job cleanly!
        db.cache_speech_audio_with_budget(&new_job.id, "p1", vec![2u8; 600], 1024)
            .await
            .unwrap();
        assert!(db.speech_audio(&old_job.id, "p1").await.unwrap().is_none());
        assert_eq!(
            db.speech_audio(&new_job.id, "p1")
                .await
                .unwrap()
                .unwrap()
                .len(),
            600
        );
    }
}
