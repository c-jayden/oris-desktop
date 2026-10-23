use super::*;
use crate::integrations::services::SummaryResult;

const MAX_REQUESTS: i64 = 100;
const MAX_MEMBERS: i64 = 20;
const MAX_TEXT: i64 = 7000;

#[derive(Clone)]
pub struct ExternalBatch {
    pub id: String,
    pub claim: String,
    pub source: Source,
    #[cfg(test)]
    pub events: Vec<EventRecord>,
    pub use_ai: bool,
    pub interrupted: bool,
}
pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS external_batches(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,state TEXT NOT NULL,first_at INTEGER NOT NULL,last_at INTEGER NOT NULL,due_at INTEGER NOT NULL,claim TEXT,source_json TEXT NOT NULL,priority TEXT NOT NULL,request_count INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS external_batch_pending ON external_batches(state,due_at);
    CREATE TABLE IF NOT EXISTS external_batch_members(batch_id TEXT NOT NULL,event_id TEXT NOT NULL,content_hash TEXT NOT NULL,repetitions INTEGER NOT NULL,expires_at INTEGER,PRIMARY KEY(batch_id,content_hash),FOREIGN KEY(batch_id) REFERENCES external_batches(id) ON DELETE CASCADE);").map_err(error)
}
fn policy(source: &Source) -> String {
    encode(&(
        source.enabled,
        source.summary_enabled,
        source.config.get("debounce_enabled"),
        source.config.get("debounce_seconds"),
    ))
    .unwrap_or_default()
}
fn virtual_job(c: &Connection, id: &str) -> Result<Job, String> {
    let (source, first, due, state): (String, i64, i64, String) = c
        .query_row(
            "SELECT source_json,first_at,due_at,state FROM external_batches WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(error)?;
    let source: Source = decode(source)?;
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
        archived: false,
        deleted: false,
        id: id.into(),
        source_id: source.id,
        source_name: source.name,
        kind: "webhook_batch".into(),
        title: "消息暂存中".into(),
        text: String::new(),
        original_text: String::new(),
        event_ids: Vec::new(),
        status: match state.as_str() {
            "filtered" => "skipped",
            "cancelled" => "cancelled",
            "expired" => "expired",
            "done" => "completed",
            _ => "buffered",
        }
        .into(),
        wait_reason: Some("等待同来源后续消息".into()),
        error: None,
        priority: "normal".into(),
        sensitivity: "normal".into(),
        created_at: first,
        updated_at: first,
        ready_at: due,
        merge_until: due,
        expires_at: None,
        handled: false,
    })
}
pub(super) fn receipt(c: &Connection, id: &str) -> Result<Job, String> {
    virtual_job(c, id)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep event, receipt, expiry and clock inputs explicit inside this transaction."
)]
pub(super) fn stage(
    c: &Connection,
    source: &Source,
    event: EventRecord,
    key: Option<String>,
    fingerprint: String,
    expires: Option<i64>,
    filtered: bool,
    now: i64,
) -> Result<Job, String> {
    let wait = source
        .config
        .get("debounce_seconds")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(5)
        .clamp(1, 60) as i64
        * 1000;
    let max_wait = (wait * 6).min(120_000);
    let content = token_hash(&encode(&(
        &event.title,
        &event.body,
        &event.conversation_id,
    ))?);
    let mut chosen: Option<(String, i64)> = None;
    if !filtered {
        let candidate:Option<(String,i64,String,i64,i64)>=c.query_row("SELECT id,first_at,source_json,request_count,due_at FROM external_batches WHERE source_id=?1 AND state='collecting' ORDER BY first_at LIMIT 1",[&source.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(error)?;
        if let Some((id, first, old, count, due)) = candidate {
            let (members,chars):(i64,i64)=c.query_row("SELECT COUNT(*),COALESCE(SUM(length(json_extract(e.data,'$.body'))+length(json_extract(e.data,'$.title'))),0) FROM external_batch_members m JOIN events e ON e.id=m.event_id WHERE m.batch_id=?1",[&id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(error)?;
            let duplicate:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM external_batch_members WHERE batch_id=?1 AND content_hash=?2)",params![id,content],|r|r.get(0)).map_err(error)?;
            let full = count >= MAX_REQUESTS
                || due <= now
                || first + max_wait <= now
                || policy(&decode::<Source>(old)?) != policy(source)
                || (!duplicate
                    && (members >= MAX_MEMBERS
                        || chars
                            + (event.body.chars().count() + event.title.chars().count()) as i64
                            > MAX_TEXT));
            if full {
                c.execute(
                    "UPDATE external_batches SET state='ready',due_at=?2 WHERE id=?1",
                    params![id, now],
                )
                .map_err(error)?;
            } else {
                chosen = Some((id, first));
            }
        }
    }
    let (id, first) = chosen.unwrap_or_else(|| (uuid::Uuid::new_v4().to_string(), now));
    let due = (now + wait).min(first + max_wait);
    c.execute("INSERT INTO external_batches(id,source_id,state,first_at,last_at,due_at,source_json,priority,request_count) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,1) ON CONFLICT(id) DO UPDATE SET last_at=excluded.last_at,due_at=excluded.due_at,request_count=request_count+1,priority=CASE WHEN excluded.priority='urgent' THEN 'urgent' ELSE priority END",params![id,source.id,if filtered{"filtered"}else{"collecting"},first,now,due,encode(source)?,event.priority]).map_err(error)?;
    let duplicate:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM external_batch_members WHERE batch_id=?1 AND content_hash=?2)",params![id,content],|r|r.get(0)).map_err(error)?;
    if duplicate {
        c.execute("UPDATE external_batch_members SET repetitions=repetitions+1,expires_at=CASE WHEN expires_at IS NULL OR ?3 IS NULL THEN NULL ELSE MAX(expires_at,?3) END WHERE batch_id=?1 AND content_hash=?2",params![id,content,expires]).map_err(error)?;
    } else {
        c.execute(
            "INSERT INTO events(id,source_id,created_at,data) VALUES(?1,?2,?3,?4)",
            params![event.id, event.source_id, event.created_at, encode(&event)?],
        )
        .map_err(error)?;
        c.execute("INSERT INTO external_batch_members(batch_id,event_id,content_hash,repetitions,expires_at) VALUES(?1,?2,?3,1,?4)",params![id,event.id,content,expires]).map_err(error)?;
    }
    if let Some(key) = key {
        c.execute("INSERT INTO receipts(source_id,key,fingerprint,job_id,created_at) VALUES(?1,?2,?3,?4,?5)",params![source.id,key,fingerprint,id,now]).map_err(error)?;
    }
    virtual_job(c, &id)
}
fn contents(c: &Connection, id: &str, now: i64) -> Result<(Vec<EventRecord>, String), String> {
    let mut q=c.prepare("SELECT e.data,m.repetitions FROM external_batch_members m JOIN events e ON e.id=m.event_id WHERE m.batch_id=?1 AND (m.expires_at IS NULL OR m.expires_at>?2) ORDER BY e.created_at,e.id").map_err(error)?;
    let rows = q
        .query_map(params![id, now], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, usize>(1)?))
        })
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    let mut events = Vec::new();
    let mut lines = Vec::new();
    for (raw, count) in rows {
        let mut event: EventRecord = decode(raw)?;
        if event.source_kind.is_empty() {
            event.source_kind = c
                .query_row(
                    "SELECT json_extract(source_json,'$.kind') FROM external_batches WHERE id=?1",
                    [id],
                    |r| r.get(0),
                )
                .map_err(error)?;
        }
        let suffix = if count > 1 {
            format!("\n（相同消息共收到{count}次）")
        } else {
            String::new()
        };
        lines.push(format!("{}\n{}{suffix}", event.title, event.body));
        event.body.push_str(&suffix);
        events.push(event);
    }
    let original = lines.join("\n\n");
    Ok((events, original))
}
impl Database {
    pub async fn recover_external_batches(&self) -> Result<(), String> {
        self.call(|c|c.execute("UPDATE external_batches SET state='recovering',claim=NULL,due_at=?1 WHERE state='processing'",[now_ms()]).map(|_|()).map_err(error)).await
    }
    pub async fn claim_external_batch(&self, now: i64) -> Result<Option<ExternalBatch>, String> {
        self.call(move|c|{
        let tx=c.transaction().map_err(error)?;
        let mut q=tx.prepare("SELECT id,source_id,state,due_at,source_json FROM external_batches WHERE state IN ('collecting','ready','recovering') ORDER BY due_at,first_at LIMIT 200").map_err(error)?;
        let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,String>(4)?))).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;drop(q);
        for (id,source_id,state,due,old) in rows{
            let raw:Option<String>=tx.query_row("SELECT data FROM sources WHERE id=?1",[source_id],|r|r.get(0)).optional().map_err(error)?;
            let Some(raw)=raw else{tx.execute("UPDATE external_batches SET state='cancelled' WHERE id=?1",[id]).map_err(error)?;continue};
            let source:Source=decode(raw)?;
            if state=="collecting"&&due>now&&policy(&source)==policy(&decode::<Source>(old)?){continue;}
            let (events,_)=contents(&tx,&id,now)?;
            if events.is_empty(){tx.execute("UPDATE external_batches SET state='expired' WHERE id=?1",[id]).map_err(error)?;continue;}
            let claim=uuid::Uuid::new_v4().to_string();tx.execute("UPDATE external_batches SET state='processing',claim=?2 WHERE id=?1",params![id,claim]).map_err(error)?;
            let batch=ExternalBatch{id,claim,#[cfg(test)] events,use_ai:state!="recovering"&&source.enabled&&source.summary_enabled,interrupted:state=="recovering",source};tx.commit().map_err(error)?;return Ok(Some(batch));
        }
        tx.commit().map_err(error)?;Ok(None)
    }).await
    }
    pub async fn finish_external_batch(
        &self,
        batch: ExternalBatch,
        result: Option<Result<SummaryResult, String>>,
    ) -> Result<Option<Job>, String> {
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let held: Option<(String, Option<String>, i64, String)> = tx
                .query_row(
                    "SELECT state,claim,first_at,priority FROM external_batches WHERE id=?1",
                    [&batch.id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(error)?;
            let Some((state, claim, first, priority)) = held else {
                return Ok(None);
            };
            if state != "processing" || claim.as_deref() != Some(&batch.claim) {
                return Ok(None);
            }
            let raw: Option<String> = tx
                .query_row(
                    "SELECT data FROM sources WHERE id=?1",
                    [&batch.source.id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(error)?;
            let Some(raw) = raw else {
                tx.execute(
                    "UPDATE external_batches SET state='cancelled',claim=NULL WHERE id=?1",
                    [batch.id],
                )
                .map_err(error)?;
                tx.commit().map_err(error)?;
                return Ok(None);
            };
            let source: Source = decode(raw)?;
            let now = now_ms();
            let (events, original) = contents(&tx, &batch.id, now)?;
            if events.is_empty() {
                tx.execute(
                    "UPDATE external_batches SET state='expired',claim=NULL WHERE id=?1",
                    [batch.id],
                )
                .map_err(error)?;
                tx.commit().map_err(error)?;
                return Ok(None);
            }
            let ids: Vec<String> = events.iter().map(|e| e.id.clone()).collect();
            let mut output_language = String::new();
            let mut ai_used = false;
            let mut text = String::new();
            let mut failure = if batch.interrupted {
                Some("上次合并处理中断，消息已保留，等待重新整理".into())
            } else {
                None
            };
            if batch.use_ai && source.summary_enabled && source.enabled {
                match result {
                    Some(Ok(value))
                        if !value.text.trim().is_empty()
                            && value.text.chars().count() <= 1200
                            && value.covered_event_ids.len() == ids.len()
                            && ids.iter().all(|id| value.covered_event_ids.contains(id)) =>
                    {
                        output_language = value.output_language;
                        text = value.text;
                        ai_used = true;
                    }
                    Some(Err(error)) => {
                        failure = Some(format!("AI整理失败，未播报原文，等待重新整理：{error}"))
                    }
                    None if !batch.interrupted => {}
                    _ => {
                        failure = Some("AI整理未覆盖全部有效消息，未播报原文，等待重新整理".into())
                    }
                }
            }
            if batch.use_ai && (!source.summary_enabled || !source.enabled) {
                failure = Some("来源设置已更改，未采用 AI 结果，未播报原文，等待重新整理".into());
            }
            let mode = if ai_used { "ai" } else { "pending" };
            if !ai_used {
                text.clear();
            }
            let job = Job {
                replay_of: None,
                playback_run_id: String::new(),
                playback_history: Default::default(),
                content: Default::default(),
                speech: Default::default(),
                summary_retry: Default::default(),
                mail_presentations: Vec::new(),
                output_language,
                summary_event_ids: Vec::new(),
                summary_mode: Some(mode.into()),
                archived: false,
                deleted: false,
                id: batch.id.clone(),
                source_id: source.id,
                source_name: source.name.clone(),
                kind: "webhook_batch".into(),
                title: format!(
                    "{} · {}",
                    source.name,
                    if ai_used {
                        "合并摘要"
                    } else {
                        "等待整理"
                    }
                ),
                text,
                original_text: failure
                    .as_ref()
                    .map(|reason| format!("{reason}\n\n{original}"))
                    .unwrap_or(original),
                event_ids: ids,
                status: if ai_used { "queued" } else { "pending_summary" }.into(),
                wait_reason: if source.enabled {
                    None
                } else {
                    Some("来源已停用，消息已保留".into())
                },
                error: failure,
                priority,
                sensitivity: "normal".into(),
                created_at: first,
                updated_at: now,
                ready_at: now,
                merge_until: now,
                expires_at: None,
                handled: false,
            };
            write_job(&tx, &job)?;
            automation::publish(
                &tx,
                &format!("message.received:batch:{}", job.id),
                "message.received",
                Some(&job.source_id),
                serde_json::json!({"job_id":job.id,"title":job.title,"text":job.original_text}),
            )?;
            tx.execute(
                "UPDATE external_batches SET state='done',claim=NULL WHERE id=?1",
                [&batch.id],
            )
            .map_err(error)?;
            tx.commit().map_err(error)?;
            Ok(Some(job))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(id: &str, enabled: bool, ai: bool) -> Source {
        Source {
            revision: 0,
            id: id.into(),
            name: id.into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: ai,
            token_hint: None,
            created_at: 1,
            config: serde_json::json!({"debounce_enabled":enabled,"debounce_seconds":5}),
        }
    }
    async fn add(db: &Database, s: &Source, key: &str, body: &str) -> (Job, bool) {
        db.ingest(
            s.clone(),
            Incoming {
                title: "Fixture".into(),
                body: body.into(),
                ..Default::default()
            },
            "event".into(),
            Some(key.into()),
            0,
        )
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn exact_speech_bypasses_event_batching_even_when_source_uses_ai() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let s = source("exact", true, true);
        db.save_source(&s, None).await.unwrap();
        let text = "Exact speech stays unchanged. 相同消息共收到2次。";
        let (job, _) = db
            .ingest(
                s,
                Incoming {
                    text: text.into(),
                    ..Default::default()
                },
                "speak".into(),
                Some("exact".into()),
                5,
            )
            .await
            .unwrap();
        assert_eq!(job.kind, "speak");
        assert_eq!(job.text, text);
        assert_eq!(job.status, "queued");
        assert!(db
            .claim_external_batch(now_ms() + 60_000)
            .await
            .unwrap()
            .is_none());
        db.begin_backlog().await.unwrap();
        assert!(db.prepare_briefings().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn ai_batch_uses_one_summary_and_is_never_reclaimed_as_a_return_briefing() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let s = source("batch-ai", true, true);
        db.save_source(&s, None).await.unwrap();
        add(&db, &s, "one", "Codex 本轮处理已结束").await;
        add(&db, &s, "two", "另一个会话收到完成提醒").await;
        let batch = db
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .unwrap();
        assert!(batch.use_ai);
        assert_eq!(batch.events.len(), 2);
        let result = SummaryResult {
            content: None,
            mail_presentations: Vec::new(),
            output_language: "zh".into(),
            text: "收到 Codex 会话的处理结束提醒，请查看结果。".into(),
            covered_event_ids: batch.events.iter().map(|e| e.id.clone()).collect(),
        };
        let job = db
            .finish_external_batch(batch, Some(Ok(result)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.summary_mode.as_deref(), Some("ai"));
        assert_eq!(job.text, "收到 Codex 会话的处理结束提醒，请查看结果。");
        assert_ne!(job.text, job.original_text);
        db.begin_backlog().await.unwrap();
        assert!(db.prepare_briefings().await.unwrap().is_empty());
        assert_eq!(db.pending_jobs().await.unwrap().len(), 1);
    }
    #[tokio::test]
    async fn opt_in_stages_before_queue_and_deduplicates_content_without_losing_distinct_messages()
    {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let s = source("batch", true, false);
        db.save_source(&s, None).await.unwrap();
        let (first, _) = add(&db, &s, "a", "one").await;
        let (duplicate, fresh) = add(&db, &s, "a", "one").await;
        assert_eq!(first.id, duplicate.id);
        assert!(!fresh);
        let (repeat, _) = add(&db, &s, "b", "one").await;
        assert_eq!(repeat.id, first.id);
        let (different, _) = add(&db, &s, "c", "two").await;
        assert_eq!(different.id, first.id);
        assert_eq!(first.status, "buffered");
        assert!(db.jobs().await.unwrap().is_empty());
        assert_eq!(db.unspoken_count().await.unwrap(), 0);
        assert!(db.claim_external_batch(now_ms()).await.unwrap().is_none());
        let batch = db
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(batch.events.len(), 2);
        assert!(batch.events.iter().any(|e| e.body.contains("共收到2次")));
        let job = db
            .finish_external_batch(batch.clone(), None)
            .await
            .unwrap()
            .unwrap();
        assert!(job.text.is_empty());
        assert!(job.original_text.contains("one"));
        assert!(job.original_text.contains("two"));
        assert!(!job.text.contains("共收到2次"));
        assert!(job.original_text.contains("共收到2次"));
        assert_eq!(job.status, "pending_summary");
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        assert_eq!(job.event_ids.len(), 2);
        assert_eq!(job.summary_mode.as_deref(), Some("pending"));
        assert!(db
            .finish_external_batch(batch, None)
            .await
            .unwrap()
            .is_none());
        let (retried, new) = add(&db, &s, "a", "one").await;
        assert!(!new);
        assert_eq!(retried.id, job.id);
        assert!(db
            .ingest(
                s,
                Incoming {
                    title: "Fixture".into(),
                    body: "different".into(),
                    ..Default::default()
                },
                "event".into(),
                Some("a".into()),
                0
            )
            .await
            .unwrap_err()
            .contains("IDEMPOTENCY_CONFLICT"));
    }
    #[tokio::test]
    async fn frozen_claims_isolate_sources_and_new_arrivals_and_restart_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = Database::open(&path).unwrap();
        let a = source("a", true, true);
        let b = source("b", true, false);
        db.save_source(&a, None).await.unwrap();
        db.save_source(&b, None).await.unwrap();
        let (first, _) = add(&db, &a, "a1", "A").await;
        let (second, _) = add(&db, &b, "b1", "B").await;
        assert_ne!(first.id, second.id);
        let claimed = db
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .unwrap();
        let (new, _) = add(&db, &claimed.source, "new", "next").await;
        assert_ne!(new.id, claimed.id);
        let restarted = Database::open(&path).unwrap();
        restarted.recover_external_batches().await.unwrap();
        assert!(db
            .finish_external_batch(claimed.clone(), None)
            .await
            .unwrap()
            .is_none());
        let resumed = restarted
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(resumed.claim, claimed.claim);
        assert!(!resumed.use_ai);
        let job = restarted
            .finish_external_batch(resumed, Some(Err("fixture service unavailable".into())))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.status, "pending_summary");
        if job.source_id == "a" {
            assert!(job.error.as_deref().unwrap().contains("等待重新整理"));
            assert!(job.original_text.contains("上次合并处理中断"));
        }
        assert_eq!(restarted.jobs().await.unwrap().len(), 1);
    }
    #[tokio::test]
    async fn policy_changes_flush_and_default_off_keeps_existing_behavior() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let mut s = source("toggle", false, false);
        db.save_source(&s, None).await.unwrap();
        add(&db, &s, "plain1", "one").await;
        add(&db, &s, "plain2", "two").await;
        assert_eq!(db.jobs().await.unwrap().len(), 2);
        s.config["debounce_enabled"] = serde_json::json!(true);
        db.save_source(&s, None).await.unwrap();
        let (held, _) = add(&db, &s, "held", "held body").await;
        assert_eq!(db.jobs().await.unwrap().len(), 2);
        s.config["debounce_enabled"] = serde_json::json!(false);
        db.save_source(&s, None).await.unwrap();
        let batch = db.claim_external_batch(now_ms()).await.unwrap().unwrap();
        assert_eq!(batch.id, held.id);
        db.finish_external_batch(batch, None).await.unwrap();
        assert_eq!(db.jobs().await.unwrap().len(), 3);
        s.config["debounce_enabled"] = serde_json::json!(true);
        db.save_source(&s, None).await.unwrap();
        add(&db, &s, "disabled", "retained").await;
        s.enabled = false;
        db.save_source(&s, None).await.unwrap();
        let batch = db.claim_external_batch(now_ms()).await.unwrap().unwrap();
        let job = db
            .finish_external_batch(batch, None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.status, "pending_summary");
        assert!(job.wait_reason.unwrap().contains("已停用"));
    }
    #[tokio::test]
    async fn maximum_wait_and_capacity_seal_batches_without_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let s = source("bounded", true, false);
        db.save_source(&s, None).await.unwrap();
        let (first, _) = add(&db, &s, "first", "first").await;
        let id = first.id.clone();
        db.call(move |c| {
            c.execute(
                "UPDATE external_batches SET first_at=?2 WHERE id=?1",
                params![id, now_ms() - 31_000],
            )
            .map(|_| ())
            .map_err(error)
        })
        .await
        .unwrap();
        let (next, _) = add(&db, &s, "second", "second").await;
        assert_ne!(first.id, next.id);
        for index in 0..25 {
            add(
                &db,
                &s,
                &format!("item-{index}"),
                &format!("distinct-{index}"),
            )
            .await;
        }
        let mut combined = String::new();
        while let Some(batch) = db.claim_external_batch(now_ms() + 120_000).await.unwrap() {
            let job = db
                .finish_external_batch(batch, None)
                .await
                .unwrap()
                .unwrap();
            combined.push_str(&job.original_text);
        }
        for index in 0..25 {
            assert!(combined.contains(&format!("distinct-{index}")));
        }
        assert!(combined.contains("first"));
        assert!(combined.contains("second"));
        assert!(db.jobs().await.unwrap().len() >= 3);
    }
    #[tokio::test]
    async fn incomplete_ai_coverage_falls_back_and_cleared_or_expired_batches_never_reappear() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let s = source("ai", true, true);
        db.save_source(&s, None).await.unwrap();
        add(&db, &s, "one", "first original").await;
        add(&db, &s, "two", "second original").await;
        let batch = db
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .unwrap();
        let result = SummaryResult {
            content: None,
            mail_presentations: Vec::new(),
            output_language: "zh".into(),
            text: "incomplete".into(),
            covered_event_ids: vec![batch.events[0].id.clone()],
        };
        let job = db
            .finish_external_batch(batch, Some(Ok(result)))
            .await
            .unwrap()
            .unwrap();
        assert!(job.text.is_empty());
        assert!(job.original_text.contains("first original"));
        assert!(job.original_text.contains("second original"));
        assert!(job.error.unwrap().contains("未覆盖全部"));
        add(&db, &s, "clear", "clear me").await;
        let batch = db
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .unwrap();
        db.clear_history().await.unwrap();
        assert!(db
            .finish_external_batch(batch, None)
            .await
            .unwrap()
            .is_none());
        assert!(db.jobs().await.unwrap().is_empty());
        db.ingest(
            s,
            Incoming {
                body: "expired".into(),
                ttl_seconds: Some(0),
                ..Default::default()
            },
            "event".into(),
            Some("ttl".into()),
            0,
        )
        .await
        .unwrap();
        assert!(db
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .is_none());
        assert!(db.jobs().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn successful_ai_batch_produces_one_summary_and_retains_all_originals() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let s = source("success", true, true);
        db.save_source(&s, None).await.unwrap();
        add(&db, &s, "one", "first body").await;
        add(&db, &s, "two", "second body").await;
        let batch = db
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .unwrap();
        assert!(batch.use_ai);
        let result = SummaryResult {
            content: None,
            mail_presentations: Vec::new(),
            output_language: "zh".into(),
            text: "合成批次摘要".into(),
            covered_event_ids: batch.events.iter().map(|e| e.id.clone()).collect(),
        };
        let job = db
            .finish_external_batch(batch, Some(Ok(result)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.text, "合成批次摘要");
        assert!(job.error.is_none());
        assert!(job.original_text.contains("first body"));
        assert!(job.original_text.contains("second body"));
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        assert_eq!(job.event_ids.len(), 2);
        add(&db, &s, "error", "preserved on service error").await;
        let failed = db
            .claim_external_batch(now_ms() + 6000)
            .await
            .unwrap()
            .unwrap();
        assert!(failed.use_ai);
        let fallback = db
            .finish_external_batch(failed, Some(Err("fixture service unavailable".into())))
            .await
            .unwrap()
            .unwrap();
        assert!(fallback.text.is_empty());
        assert!(fallback
            .original_text
            .contains("preserved on service error"));
        assert!(fallback
            .original_text
            .contains("fixture service unavailable"));
        assert_eq!(fallback.summary_mode.as_deref(), Some("pending"));
        assert!(fallback.error.unwrap().contains("等待重新整理"));
    }
}
