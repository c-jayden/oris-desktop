//! Full-text search index (SQLite FTS5 trigram) and generated-column indexes for jobs.
use super::*;

const MAX_FTS_ORIGINAL_CHARS: usize = 32_000;
const MAX_FTS_EVENT_CHARS: usize = 16_000;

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
        "CREATE VIRTUAL TABLE IF NOT EXISTS jobs_fts USING fts5(job_id UNINDEXED, content, tokenize='trigram');",
    )
    .map_err(error)?;

    // Backfill any existing non-deleted jobs not yet indexed into FTS5.
    let missing: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT j.data FROM jobs j
                 WHERE COALESCE(json_extract(j.data,'$.deleted'),0)=0
                 AND NOT EXISTS (SELECT 1 FROM jobs_fts f WHERE f.job_id=j.id)",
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
        for ch in original.chars().take(MAX_FTS_ORIGINAL_CHARS) {
            content.push(ch);
        }
    }
    let mut event_chars = 0usize;
    for event_id in &job.event_ids {
        if event_chars >= MAX_FTS_EVENT_CHARS {
            break;
        }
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
                    let remaining = MAX_FTS_EVENT_CHARS.saturating_sub(event_chars);
                    if remaining == 0 {
                        break;
                    }
                    if !content.is_empty() {
                        content.push('\n');
                    }
                    for ch in trimmed.chars().take(remaining) {
                        content.push(ch);
                        event_chars += 1;
                    }
                }
            }
        }
    }
    content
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
    if !job.deleted {
        let content = build_fts_content(conn, job);
        conn.execute(
            "INSERT INTO jobs_fts(job_id, content) VALUES(?1, ?2)",
            params![job.id, content],
        )
        .map_err(error)?;
    }
    Ok(())
}

pub(super) fn prune_orphans(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "DELETE FROM jobs_fts WHERE job_id NOT IN (SELECT id FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0)",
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
}
