// Save messages and jobs in SQLite. One worker thread owns the database connection.
use crate::domain::model::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::mpsc};
use tokio::sync::oneshot;

#[path = "db_briefings.rs"]
mod briefings;
#[path = "db_migrations.rs"]
mod migrations;

type Work = Box<dyn FnOnce(&mut Connection) + Send>;
#[derive(Clone)]
pub struct Database {
    sender: mpsc::Sender<Work>,
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn encode<T: Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string(v).map_err(error)
}
fn decode<T: DeserializeOwned>(v: String) -> Result<T, String> {
    serde_json::from_str(&v).map_err(error)
}
// Store a hash instead of the original API token.
pub fn token_hash(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}
pub fn new_token() -> String {
    format!(
        "oris_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}
fn job_from(conn: &Connection, id: &str) -> Result<Job, String> {
    let raw: Option<String> = conn
        .query_row("SELECT data FROM jobs WHERE id=?1", [id], |r| r.get(0))
        .optional()
        .map_err(error)?;
    decode(raw.ok_or("任务不存在")?)
}
fn write_job(conn: &Connection, j: &Job) -> Result<(), String> {
    conn.execute("INSERT INTO jobs(id,source_id,status,created_at,ready_at,data) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET status=excluded.status,ready_at=excluded.ready_at,data=excluded.data",params![j.id,j.source_id,j.status,j.created_at,j.ready_at,encode(j)?]).map_err(error)?;
    // Persist the setup milestone independently of history retention.
    if j.status == "completed" {
        conn.execute("INSERT INTO meta(key,value) SELECT 'sample_completed','true' WHERE EXISTS(SELECT 1 FROM meta WHERE key='sample_job_id' AND value=?1) ON CONFLICT(key) DO UPDATE SET value='true'", [&j.id]).map_err(error)?;
    }
    Ok(())
}
fn list_json<T: DeserializeOwned>(conn: &Connection, sql: &str) -> Result<Vec<T>, String> {
    let mut st = conn.prepare(sql).map_err(error)?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(error)?;
    rows.map(|r| decode(r.map_err(error)?)).collect()
}

impl Database {
    // Create tables if needed and start the single database worker.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(error)?;
        }
        let existing = path.metadata().is_ok_and(|metadata| metadata.len() > 0);
        let path = path.to_path_buf();
        let (sender, receiver) = mpsc::channel::<Work>();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("oris-database".into()).spawn(move||{
            let opened=Connection::open(&path).map_err(error).and_then(|mut conn|{
                conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(error)?;
                conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
                CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS sources(id TEXT PRIMARY KEY,token_hash TEXT UNIQUE,data TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS events(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,created_at INTEGER NOT NULL,data TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,status TEXT NOT NULL,created_at INTEGER NOT NULL,ready_at INTEGER NOT NULL,data TEXT NOT NULL);
                CREATE INDEX IF NOT EXISTS jobs_status_ready ON jobs(status,ready_at);
                CREATE TABLE IF NOT EXISTS receipts(source_id TEXT NOT NULL,key TEXT NOT NULL,fingerprint TEXT NOT NULL,job_id TEXT NOT NULL,created_at INTEGER NOT NULL,PRIMARY KEY(source_id,key));
                CREATE TABLE IF NOT EXISTS automations(id TEXT PRIMARY KEY,data TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS automation_runs(id TEXT PRIMARY KEY,created_at INTEGER NOT NULL,data TEXT NOT NULL);
                INSERT OR IGNORE INTO meta(key,value) VALUES('schema_version','1');").map_err(error)?;
                migrations::migrate(&mut conn, &path, existing)?;
                Ok(conn)
            });
            match opened {Ok(mut conn)=>{let _=ready_tx.send(Ok(()));while let Ok(work)=receiver.recv(){work(&mut conn);}},Err(e)=>{let _=ready_tx.send(Err(e));}}
        }).map_err(error)?;
        ready_rx.recv().map_err(error)??;
        Ok(Self { sender })
    }
    // Send database work to its thread and wait for the reply without blocking this async task.
    pub async fn call<T, F>(&self, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(Box::new(move |c| {
                let _ = tx.send(f(c));
            }))
            .map_err(|_| "数据库已停止".to_string())?;
        rx.await.map_err(error)?
    }
    pub async fn meta(&self, key: &str) -> Result<Option<String>, String> {
        let key = key.to_string();
        self.call(move |c| {
            c.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
                .optional()
                .map_err(error)
        })
        .await
    }
    pub async fn set_meta(&self, key: &str, value: &str) -> Result<(), String> {
        let (key, value) = (key.to_string(), value.to_string());
        self.call(move|c|{c.execute("INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,value]).map_err(error)?;Ok(())}).await
    }
    pub async fn register_sample(&self, id: &str) -> Result<(), String> {
        let id = id.to_string();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let job = job_from(&tx, &id)?;
            tx.execute("INSERT INTO meta(key,value) VALUES('sample_job_id',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [&id]).map_err(error)?;
            // Audio may have finished before this registration reached the database.
            if job.status == "completed" {
                tx.execute("INSERT INTO meta(key,value) VALUES('sample_completed','true') ON CONFLICT(key) DO UPDATE SET value='true'", []).map_err(error)?;
            }
            tx.commit().map_err(error)
        }).await
    }
    pub async fn settings(&self) -> Result<Settings, String> {
        match self.meta("settings").await? {
            Some(v) => decode(v),
            None => Ok(Settings::default()),
        }
    }
    pub async fn save_settings(&self, v: &Settings) -> Result<(), String> {
        self.set_meta("settings", &encode(&v.api_value())?).await
    }
    pub async fn sources(&self) -> Result<Vec<Source>, String> {
        self.call(|c| list_json(c, "SELECT data FROM sources ORDER BY id"))
            .await
    }
    pub async fn source(&self, id: &str) -> Result<Source, String> {
        let id = id.to_string();
        self.call(move |c| {
            let v: Option<String> = c
                .query_row("SELECT data FROM sources WHERE id=?1", [id], |r| r.get(0))
                .optional()
                .map_err(error)?;
            decode(v.ok_or("来源不存在")?)
        })
        .await
    }
    pub async fn save_source(&self, s: &Source, token: Option<&str>) -> Result<(), String> {
        let mut s = s.clone();
        // Keep the legacy wire field readable, without retaining a second playback policy.
        s.sensitivity = "normal".into();
        let hash = token.map(token_hash);
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            tx.execute("INSERT INTO sources(id,token_hash,data) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET token_hash=COALESCE(excluded.token_hash,sources.token_hash),data=excluded.data",params![s.id,hash,encode(&s)?]).map_err(error)?;
            if !s.enabled { briefings::invalidate_source(&tx, &s.id)?; }
            tx.commit().map_err(error)
        }).await
    }
    pub async fn authenticate(&self, token: &str) -> Result<Option<Source>, String> {
        let hash = token_hash(token);
        self.call(move |c| {
            let raw: Option<String> = c
                .query_row(
                    "SELECT data FROM sources WHERE token_hash=?1",
                    [hash],
                    |r| r.get(0),
                )
                .optional()
                .map_err(error)?;
            raw.map(decode).transpose()
        })
        .await
    }
    pub async fn delete_source(&self, id: &str) -> Result<(), String> {
        let id = id.to_string();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            tx.execute("DELETE FROM sources WHERE id=?1",[&id]).map_err(error)?;
            let mut st=tx.prepare("SELECT data FROM jobs WHERE source_id=?1 AND status NOT IN ('completed','cancelled','skipped','expired')").map_err(error)?;
            let rows=st.query_map([&id],|r|r.get::<_,String>(0)).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;drop(st);
            for raw in rows {let mut j:Job=decode(raw)?;j.status="cancelled".into();j.wait_reason=Some("来源已删除".into());j.updated_at=now_ms();write_job(&tx,&j)?;}
            briefings::invalidate_source(&tx, &id)?;
            tx.commit().map_err(error)
        }).await
    }
    pub async fn jobs(&self) -> Result<Vec<Job>, String> {
        self.call(|c| {
            list_json(
                c,
                "SELECT data FROM jobs WHERE status NOT IN ('completed','cancelled','skipped','expired') OR (status='completed' AND json_extract(data,'$.handled')=0) OR id IN (SELECT id FROM jobs ORDER BY created_at DESC LIMIT 1000) ORDER BY created_at DESC",
            )
        })
        .await
    }
    // Count speech still needing attention, even when the main window is closed.
    pub async fn unspoken_count(&self) -> Result<u64, String> {
        self.call(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM jobs
                 WHERE status NOT IN ('completed','cancelled','skipped','expired')
                 AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id)
                 AND COALESCE(json_extract(data,'$.handled'),0)=0
                 AND (json_extract(data,'$.expires_at') IS NULL
                      OR json_extract(data,'$.expires_at')>?1)",
                [now_ms()],
                |row| row.get(0),
            )
            .map_err(error)
        })
        .await
    }
    pub async fn job(&self, id: &str) -> Result<Job, String> {
        let id = id.to_string();
        self.call(move |c| job_from(c, &id)).await
    }
    // Read, change, and save one job on the database worker.
    pub async fn edit_job<T, F>(&self, id: &str, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Job) -> Result<T, String> + Send + 'static,
    {
        let id = id.to_string();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let mut j = job_from(&tx, &id)?;
            let result = f(&mut j)?;
            j.updated_at = now_ms();
            write_job(&tx, &j)?;
            briefings::after_job_edit(&tx, &j)?;
            tx.commit().map_err(error)?;
            Ok(result)
        })
        .await
    }
    pub async fn events(&self) -> Result<Vec<EventRecord>, String> {
        self.call(|c| {
            list_json(
                c,
                "SELECT data FROM events ORDER BY created_at DESC LIMIT 2000",
            )
        })
        .await
    }
    pub async fn job_events(&self, j: &Job) -> Result<Vec<EventRecord>, String> {
        let ids = j.event_ids.clone();
        self.call(move |c| {
            let mut out = Vec::new();
            for id in ids {
                let raw: Option<String> = c
                    .query_row("SELECT data FROM events WHERE id=?1", [id], |r| r.get(0))
                    .optional()
                    .map_err(error)?;
                if let Some(v) = raw {
                    out.push(decode(v)?);
                }
            }
            Ok(out)
        })
        .await
    }
    // Track user handling separately from whether the audio has finished.
    pub async fn mark_handled(&self, id: &str, handled: bool) -> Result<(), String> {
        let id = id.to_string();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let mut j = job_from(&tx, &id)?;
            j.handled = handled;
            j.updated_at = now_ms();
            if handled && !j.terminal() {
                j.status = "cancelled".into();
                j.wait_reason = None;
            }
            for event_id in &j.event_ids {
                let raw: Option<String> = tx
                    .query_row("SELECT data FROM events WHERE id=?1", [event_id], |r| {
                        r.get(0)
                    })
                    .optional()
                    .map_err(error)?;
                if let Some(raw) = raw {
                    let mut ev: EventRecord = decode(raw)?;
                    ev.handled = handled;
                    tx.execute(
                        "UPDATE events SET data=?1 WHERE id=?2",
                        params![encode(&ev)?, event_id],
                    )
                    .map_err(error)?;
                }
            }
            write_job(&tx, &j)?;
            briefings::after_job_edit(&tx, &j)?;
            tx.commit().map_err(error)
        })
        .await
    }
    // Read the work queue separately from the limited history shown in the UI.
    pub async fn pending_jobs(&self) -> Result<Vec<Job>, String> {
        self.call(|c| list_json(c, "SELECT data FROM jobs WHERE status IN ('pending_summary','queued') AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at")).await
    }
    // Save the original event and its job together. Repeated requests must not create extra jobs.
    pub async fn ingest(
        &self,
        requested_source: Source,
        input: Incoming,
        kind: String,
        key: Option<String>,
        merge_seconds: u64,
    ) -> Result<(Job, bool), String> {
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let raw: Option<String> = tx.query_row("SELECT data FROM sources WHERE id=?1", [&requested_source.id], |r| r.get(0)).optional().map_err(error)?;
            let source: Source = decode(raw.ok_or("来源已删除")?)?;
            if !source.enabled { return Err("来源已停用".into()); }
            if source.kind == "mail" {
                let current: MailConfig = serde_json::from_value(source.config.clone()).map_err(error)?;
                let previous: MailConfig = serde_json::from_value(requested_source.config.clone()).map_err(error)?;
                if crate::storage::config::mail_fingerprint(&current) != crate::storage::config::mail_fingerprint(&previous) {
                    return Err("邮箱配置已改变，忽略旧连接结果".into());
                }
            }
            // Compare request content when the same source sends the same request key again.
            let fingerprint = token_hash(&format!("{kind}:{}", encode(&input)?));
            let key = key.or_else(|| input.event_id.clone());
            if let Some(k) = &key {
                let existing: Option<(String,String)> = tx.query_row(
                    "SELECT fingerprint,job_id FROM receipts WHERE source_id=?1 AND key=?2",
                    params![source.id,k], |r| Ok((r.get(0)?,r.get(1)?)),
                ).optional().map_err(error)?;
                if let Some((fp,id)) = existing {
                    if fp != fingerprint { return Err("IDEMPOTENCY_CONFLICT: 相同幂等键对应不同内容".into()); }
                    return Ok((job_from(&tx,&id)?,false));
                }
            }
            let now = now_ms();
            let body = if kind == "speak" { input.text.clone() }
                else if !input.body.trim().is_empty() { input.body.clone() }
                else if !input.text.trim().is_empty() { input.text.clone() }
                else { input.title.clone() };
            if body.trim().is_empty() || body.chars().count() > 10000 { return Err("VALIDATION: 文本须为 1 至 10000 字符".into()); }
            let sensitivity = "normal".to_string();
            let mut priority = if input.priority == "urgent" { "urgent" } else { "normal" }.to_string();
            let title: String = if input.title.trim().is_empty() { body.chars().take(44).collect() } else { input.title.chars().take(300).collect() };
            let haystack = format!("{title} {body}").to_lowercase();
            let keywords = |field: &str| -> Vec<String> { source.config.get(field).and_then(serde_json::Value::as_array).map(|values| values.iter().filter_map(serde_json::Value::as_str).filter(|v| !v.trim().is_empty()).map(str::to_lowercase).collect()).unwrap_or_default() };
            if keywords("urgent_keywords").iter().any(|v| haystack.contains(v)) { priority="urgent".into(); }
            let includes = keywords("include_keywords");
            let filtered = kind == "event" && (keywords("exclude_keywords").iter().any(|v| haystack.contains(v)) || (!includes.is_empty() && !includes.iter().any(|v| haystack.contains(v))));
            let ev = EventRecord { id:uuid::Uuid::new_v4().to_string(), source_id:source.id.clone(), source:source.name.clone(), title:title.clone(), body:body.clone(), conversation_id:input.conversation_id.clone(), priority:priority.clone(), sensitivity:sensitivity.clone(), created_at:now, handled:false };
            // Only ordinary events from the same source and conversation may share a short batch.
            let mut merged = None;
            if !filtered && kind == "event" && priority == "normal" && !input.conversation_id.is_empty() && merge_seconds > 0 {
                let mut st = tx.prepare("SELECT data FROM jobs WHERE source_id=?1 AND status IN ('pending_summary','queued') AND ready_at>?2 AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at DESC LIMIT 20").map_err(error)?;
                let rows = st.query_map(params![source.id,now],|r| r.get::<_,String>(0)).map_err(error)?;
                for row in rows {
                    let j: Job = decode(row.map_err(error)?)?;
                    if j.kind != "event" || j.priority != "normal" || j.merge_until <= now || j.handled || j.event_ids.len() >= 20 || j.original_text.chars().count() + body.chars().count() + 2 > 10000 { continue; }
                    if let Some(first) = j.event_ids.first() {
                        let raw: Option<String> = tx.query_row("SELECT data FROM events WHERE id=?1",[first],|r| r.get(0)).optional().map_err(error)?;
                        if let Some(raw) = raw { let other: EventRecord = decode(raw)?; if other.conversation_id == input.conversation_id { merged = Some(j); break; } }
                    }
                }
            }
            // A new batch gets a fixed deadline. New messages must not keep delaying it forever.
            let ready = now + if !filtered && kind == "event" && priority == "normal" { (merge_seconds*1000) as i64 } else { 0 };
            let mut j = merged.unwrap_or_else(|| Job {
                id:uuid::Uuid::new_v4().to_string(), source_id:source.id.clone(), source_name:source.name.clone(), kind:kind.clone(), title:title.clone(), text:String::new(), original_text:String::new(), event_ids:vec![], status:"queued".into(), wait_reason:None, error:None, priority:priority.clone(), sensitivity:sensitivity.clone(), created_at:now, updated_at:now, ready_at:ready, merge_until:ready, expires_at:input.ttl_seconds.map(|s| now+(s.min(604800)*1000) as i64), handled:false,
            });
            if !j.original_text.is_empty() { j.original_text.push_str("\n\n"); }
            j.original_text.push_str(&body);
            if filtered { j.status="skipped".into(); j.text=j.original_text.clone(); j.wait_reason=Some("已按来源关键词规则过滤，原文保留".into()); }
            else if source.summary_enabled && kind == "event" { j.status="pending_summary".into(); j.text.clear(); }
            else { j.status="queued".into(); j.text=j.original_text.clone(); }
            j.event_ids.push(ev.id.clone()); j.updated_at=now;
            tx.execute("INSERT INTO events(id,source_id,created_at,data) VALUES(?1,?2,?3,?4)",params![ev.id,source.id,now,encode(&ev)?]).map_err(error)?;
            write_job(&tx,&j)?;
            if let Some(k)=key { tx.execute("INSERT INTO receipts(source_id,key,fingerprint,job_id,created_at) VALUES(?1,?2,?3,?4,?5)",params![source.id,k,fingerprint,j.id,now]).map_err(error)?; }
            // Publish the event, job, and request receipt together, or keep none of this change.
            tx.commit().map_err(error)?;
            Ok((j,true))
        }).await
    }
    // After a restart, mark unfinished audio as interrupted instead of replaying it.
    pub async fn recover(&self) -> Result<(), String> {
        self.call(|c| {
            let jobs: Vec<Job> = list_json(
                c,
                "SELECT data FROM jobs WHERE status IN ('playing','paused','synthesizing')",
            )?;
            for mut j in jobs {
                j.status = "interrupted".into();
                j.error = Some("应用上次退出时任务尚未完成，请手动重播".into());
                j.wait_reason = None;
                j.updated_at = now_ms();
                write_job(c, &j)?;
            }
            Ok(())
        })
        .await
    }
    pub async fn automations(&self) -> Result<Vec<AutomationRule>, String> {
        self.call(|c| list_json(c, "SELECT data FROM automations ORDER BY id"))
            .await
    }
    pub async fn save_automation(&self, r: &AutomationRule) -> Result<(), String> {
        let r = r.clone();
        self.call(move|c|{c.execute("INSERT INTO automations(id,data) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",params![r.id,encode(&r)?]).map_err(error)?;Ok(())}).await
    }
    pub async fn delete_automation(&self, id: &str) -> Result<(), String> {
        let id = id.to_string();
        self.call(move |c| {
            c.execute("DELETE FROM automations WHERE id=?1", [id])
                .map_err(error)?;
            Ok(())
        })
        .await
    }
    pub async fn record_run(&self, r: AutomationRun) -> Result<(), String> {
        self.call(move |c| {
            c.execute(
                "INSERT OR REPLACE INTO automation_runs(id,created_at,data) VALUES(?1,?2,?3)",
                params![r.id, r.started_at, encode(&r)?],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
    }
    pub async fn runs(&self) -> Result<Vec<AutomationRun>, String> {
        self.call(|c| {
            list_json(
                c,
                "SELECT data FROM automation_runs ORDER BY created_at DESC LIMIT 100",
            )
        })
        .await
    }
    pub async fn clear_history(&self) -> Result<(), String> {
        self.call(|c| {
            let tx = c.transaction().map_err(error)?;
            tx.execute_batch("DELETE FROM briefing_members;DELETE FROM events;DELETE FROM jobs;DELETE FROM receipts;DELETE FROM automation_runs;DELETE FROM meta WHERE key IN ('backlog_pending','backlog_episode');").map_err(error)?;
            tx.commit().map_err(error)
        }).await
    }
    // Remove old records, but leave jobs that are currently playing or preparing audio.
    pub async fn prune(&self, days: u32) -> Result<(), String> {
        let cutoff = now_ms() - (days as i64) * 86400000;
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            tx.execute("DELETE FROM automation_runs WHERE created_at<?1", [cutoff])
                .map_err(error)?;
            tx.execute("DELETE FROM briefing_members WHERE briefing_job_id IN (SELECT id FROM jobs WHERE created_at<?1 AND status IN ('completed','cancelled','skipped','expired'))", [cutoff]).map_err(error)?;
            tx.execute(
                "DELETE FROM jobs WHERE created_at<?1 AND status IN ('completed','cancelled','skipped','expired') AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id OR bm.briefing_job_id=jobs.id)",
                [cutoff],
            )
            .map_err(error)?;
            tx.execute("DELETE FROM events WHERE created_at<?1 AND NOT EXISTS (SELECT 1 FROM jobs j, json_each(j.data,'$.event_ids') ids WHERE ids.value=events.id)", [cutoff]).map_err(error)?;
            tx.execute("DELETE FROM receipts WHERE created_at<?1 AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.id=receipts.job_id)", [cutoff]).map_err(error)?;
            tx.commit().map_err(error)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn src() -> Source {
        Source {
            id: "a".into(),
            name: "测试".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "private".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: now_ms(),
        }
    }
    #[tokio::test]
    async fn sample_milestone_requires_the_registered_job_and_survives_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        db.save_source(&src(), None).await.unwrap();
        let (unrelated, _) = db
            .ingest(
                src(),
                Incoming {
                    text: "other".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                5,
            )
            .await
            .unwrap();
        db.edit_job(&unrelated.id, |job| {
            job.status = "completed".into();
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(db.meta("sample_completed").await.unwrap(), None);
        let (sample, _) = db
            .ingest(
                src(),
                Incoming {
                    text: "sample".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                5,
            )
            .await
            .unwrap();
        db.register_sample(&sample.id).await.unwrap();
        assert_eq!(db.meta("sample_completed").await.unwrap(), None);
        db.edit_job(&sample.id, |job| {
            job.status = "completed".into();
            Ok(())
        })
        .await
        .unwrap();
        db.clear_history().await.unwrap();
        assert_eq!(
            db.meta("sample_completed").await.unwrap().as_deref(),
            Some("true")
        );
    }
    #[tokio::test]
    async fn receipt_is_durable_and_source_scoped() {
        let d = tempfile::tempdir().unwrap();
        let db = Database::open(&d.path().join("db.sqlite")).unwrap();
        db.save_source(&src(), None).await.unwrap();
        let v = Incoming {
            text: "hello".into(),
            ..Default::default()
        };
        let (a, new) = db
            .ingest(src(), v.clone(), "speak".into(), Some("key".into()), 5)
            .await
            .unwrap();
        assert!(new);
        let (b, new) = db
            .ingest(src(), v, "speak".into(), Some("key".into()), 5)
            .await
            .unwrap();
        assert!(!new);
        assert_eq!(a.id, b.id);
        assert!(db
            .ingest(
                src(),
                Incoming {
                    text: "changed".into(),
                    ..Default::default()
                },
                "speak".into(),
                Some("key".into()),
                5
            )
            .await
            .is_err());
    }
    #[tokio::test]
    async fn tray_counts_only_unspoken_unhandled_unexpired_jobs() {
        let d = tempfile::tempdir().unwrap();
        let db = Database::open(&d.path().join("db.sqlite")).unwrap();
        db.save_source(&src(), None).await.unwrap();
        assert_eq!(db.unspoken_count().await.unwrap(), 0);
        let (job, _) = db
            .ingest(
                src(),
                Incoming {
                    text: "hello".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                5,
            )
            .await
            .unwrap();
        for status in [
            "pending_summary",
            "queued",
            "synthesizing",
            "playing",
            "paused",
            "failed",
            "interrupted",
        ] {
            db.edit_job(&job.id, move |job| {
                job.status = status.into();
                Ok(())
            })
            .await
            .unwrap();
            assert_eq!(db.unspoken_count().await.unwrap(), 1, "{status}");
        }
        for status in ["completed", "cancelled", "skipped", "expired"] {
            db.edit_job(&job.id, move |job| {
                job.status = status.into();
                Ok(())
            })
            .await
            .unwrap();
            assert_eq!(db.unspoken_count().await.unwrap(), 0, "{status}");
        }
        db.edit_job(&job.id, |job| {
            job.status = "queued".into();
            job.handled = true;
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(db.unspoken_count().await.unwrap(), 0);
        db.edit_job(&job.id, |job| {
            job.handled = false;
            job.expires_at = Some(now_ms() - 1);
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(db.unspoken_count().await.unwrap(), 0);
        db.edit_job(&job.id, |job| {
            job.expires_at = None;
            Ok(())
        })
        .await
        .unwrap();
        db.recover().await.unwrap();
        assert_eq!(db.unspoken_count().await.unwrap(), 1);
    }
    #[tokio::test]
    async fn unfinished_audio_is_not_replayed_after_restart() {
        let d = tempfile::tempdir().unwrap();
        let db = Database::open(&d.path().join("db.sqlite")).unwrap();
        db.save_source(&src(), None).await.unwrap();
        let (j, _) = db
            .ingest(
                src(),
                Incoming {
                    text: "hello".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                5,
            )
            .await
            .unwrap();
        db.edit_job(&j.id, |j| {
            j.status = "playing".into();
            Ok(())
        })
        .await
        .unwrap();
        db.recover().await.unwrap();
        assert_eq!(db.job(&j.id).await.unwrap().status, "interrupted");
    }
}
