// Save messages and jobs in SQLite. One worker thread owns the database connection.
use crate::domain::model::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::mpsc};
use tokio::sync::oneshot;

#[path = "db_briefings.rs"]
mod briefings;
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
#[path = "db_config.rs"]
mod configuration;
#[path = "db_content.rs"]
mod content;
#[path = "db_migrations.rs"]
mod migrations;
#[path = "db_playback.rs"]
mod playback;
#[path = "db_reading.rs"]
mod reading;
#[path = "db_summary.rs"]
mod summary;

#[path = "db_sms.rs"]
mod sms;

type MessageCountsCache =
    std::sync::Arc<std::sync::Mutex<Option<((u64, i64), queries::MessageCounts)>>>;
type Work = Box<dyn FnOnce(&mut Connection) + Send>;
#[derive(Default)]
struct WorkerExit {
    closed: std::sync::Mutex<bool>,
    changed: std::sync::Condvar,
}
struct WorkerExitGuard(std::sync::Arc<WorkerExit>);
impl Drop for WorkerExitGuard {
    fn drop(&mut self) {
        if let Ok(mut closed) = self.0.closed.lock() {
            *closed = true;
            self.0.changed.notify_all();
        }
    }
}
#[derive(Clone)]
pub struct Database {
    sender: mpsc::Sender<Work>,
    worker: std::sync::Arc<WorkerExit>,
    message_counts_cache: MessageCountsCache,
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    pub(crate) files: Option<std::sync::Arc<super::config_file::ConfigFiles>>,
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    pub(crate) replay:
        std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<super::replay_fence::Fence>>>>,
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
fn link_mail_receipt(conn: &Connection, identity: &str, job: &Job) -> Result<(), String> {
    if job.status == "skipped" {
        return Ok(());
    }
    let mut receipt = job.clone();
    receipt.text.clear();
    receipt.original_text.clear();
    receipt.source_name.clear();
    receipt.created_at = 0;
    receipt.updated_at = 0;
    receipt.ready_at = 0;
    receipt.merge_until = 0;
    receipt.expires_at = None;
    receipt.error = None;
    receipt.wait_reason = None;
    receipt.event_ids.clear();
    receipt.title = "已接收邮件".into();
    receipt.status = "completed".into();
    receipt.handled = true;
    conn.execute("UPDATE mail_ledger SET notification_job=?2,notification_snapshot=?3 WHERE key=?1 AND notification_job IS NULL",params![identity,job.id,encode(&receipt)?]).map_err(error)?;
    Ok(())
}
fn write_job(conn: &Connection, j: &Job) -> Result<(), String> {
    conn.execute("INSERT INTO jobs(id,source_id,status,created_at,ready_at,data) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET status=excluded.status,ready_at=excluded.ready_at,data=excluded.data",params![j.id,j.source_id,j.status,j.created_at,j.ready_at,encode(j)?]).map_err(error)?;
    if j.status == "completed" {
        conn.execute("UPDATE mail_ledger SET reminded_at=COALESCE(reminded_at,?2) WHERE notification_job=?1 OR notification_job IN (SELECT original_job_id FROM briefing_members WHERE briefing_job_id=?1)",params![j.id,now_ms()]).map_err(error)?;
    }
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

#[path = "db_automation.rs"]
pub(crate) mod automation;
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
#[path = "db_credentials.rs"]
pub(crate) mod credentials;
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
#[path = "db_mail_credentials.rs"]
pub(crate) mod mail_credentials;
#[path = "db_mail_drafts.rs"]
pub(crate) mod mail_drafts;
#[path = "db_notifications.rs"]
mod notification_sources;
#[path = "db_operations.rs"]
pub(crate) mod operations;
#[path = "db_queries.rs"]
pub(crate) mod queries;
#[path = "db_receipts.rs"]
mod receipts;
#[path = "db_revisions.rs"]
pub(crate) mod revisions;
#[path = "db_settings.rs"]
mod settings_store;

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
        let worker = std::sync::Arc::new(WorkerExit::default());
        let exit = worker.clone();
        std::thread::Builder::new().name("oris-database".into()).spawn(move||{
            let _exit=WorkerExitGuard(exit);
            let opened=Connection::open(&path).map_err(error).and_then(|mut conn|{
                conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(error)?;
                conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
                CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS sources(id TEXT PRIMARY KEY,token_hash TEXT UNIQUE,data TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS events(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,created_at INTEGER NOT NULL,data TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,status TEXT NOT NULL,created_at INTEGER NOT NULL,ready_at INTEGER NOT NULL,data TEXT NOT NULL);
                CREATE INDEX IF NOT EXISTS jobs_status_ready ON jobs(status,ready_at);
                CREATE INDEX IF NOT EXISTS jobs_created_id ON jobs(created_at DESC,id DESC);
                CREATE TABLE IF NOT EXISTS receipts(source_id TEXT NOT NULL,key TEXT NOT NULL,fingerprint TEXT NOT NULL,job_id TEXT NOT NULL,created_at INTEGER NOT NULL,PRIMARY KEY(source_id,key));
                CREATE TABLE IF NOT EXISTS automations(id TEXT PRIMARY KEY,data TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS automation_runs(id TEXT PRIMARY KEY,created_at INTEGER NOT NULL,data TEXT NOT NULL);
                INSERT OR IGNORE INTO meta(key,value) VALUES('schema_version','1');").map_err(error)?;
                migrations::migrate(&mut conn, &path, existing)?;
                mail_review::initialize(&conn)?;
                summary::initialize(&conn)?;
                content::initialize(&conn)?;
                playback::initialize(&conn)?;
                reading::initialize(&conn)?;
                operations::initialize(&conn)?;
                revisions::initialize(&conn)?;
                automation::initialize(&conn)?;
                review_delivery::initialize(&conn)?;
                playback::link_legacy_reviews(&conn)?;
                external_batches::initialize(&conn)?;
                receipts::initialize(&conn)?;
                receipts::retire_missing(&conn)?;
                live_mail::initialize(&conn)?;
                sms::initialize(&conn)?;
                mail_visibility::initialize(&conn)?;
                mail_drafts::initialize(&conn)?;
                Ok(conn)
            });
            match opened {Ok(mut conn)=>{let _=ready_tx.send(Ok(()));while let Ok(work)=receiver.recv(){work(&mut conn);}},Err(e)=>{let _=ready_tx.send(Err(e));}}
        }).map_err(error)?;
        ready_rx.recv().map_err(error)??;
        Ok(Self {
            sender,
            worker,
            message_counts_cache: Default::default(),
            #[cfg(all(
                any(target_os = "macos", target_os = "windows"),
                feature = "isolated-release"
            ))]
            files: None,
            #[cfg(all(
                any(target_os = "macos", target_os = "windows"),
                feature = "isolated-release"
            ))]
            replay: Default::default(),
        })
    }
    /// Offline tools must close SQLite/WAL handles before publishing a moved
    /// dataset. Other live owners deliberately prevent that publication.
    pub async fn close(self) -> Result<(), String> {
        let worker = self.worker.clone();
        drop(self);
        tokio::task::spawn_blocking(move || {
            let closed = worker
                .closed
                .lock()
                .map_err(|_| "Database shutdown state unavailable")?;
            let (closed, _) = worker
                .changed
                .wait_timeout_while(closed, std::time::Duration::from_secs(5), |closed| !*closed)
                .map_err(|_| "Database shutdown state unavailable")?;
            if !*closed {
                return Err("Database still has an owner; keep execution stopped".into());
            }
            Ok(())
        })
        .await
        .map_err(|_| "Cannot confirm database shutdown")?
    }
    // Send database work to its thread and wait for the reply without blocking this async task.
    pub async fn call<T, F>(&self, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let files = self.files.clone();
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let replay = self.replay.clone();
        self.sender
            .send(Box::new(move |c| {
                #[cfg(all(
                    any(target_os = "macos", target_os = "windows"),
                    feature = "isolated-release"
                ))]
                if files.as_ref().is_some_and(|f| !f.healthy()) {
                    let _ = tx.send(Err(
                        "配置与运行索引不一致，已停止使用旧索引；请重启后检查".into()
                    ));
                    return;
                }
                #[cfg(all(
                    any(target_os = "macos", target_os = "windows"),
                    feature = "isolated-release"
                ))]
                match replay.lock() {
                    Ok(value) => {
                        if value.as_ref().is_some_and(|fence| {
                            fence.broken.load(std::sync::atomic::Ordering::SeqCst)
                        }) {
                            let _ = tx.send(Err(
                                "Recovery required: replay checkpoint unavailable".into(),
                            ));
                            return;
                        }
                    }
                    Err(_) => {
                        let _ = tx.send(Err(
                            "Recovery required: replay checkpoint state unavailable".into(),
                        ));
                        return;
                    }
                }
                let result = f(c);
                #[cfg(all(
                    any(target_os = "macos", target_os = "windows"),
                    feature = "isolated-release"
                ))]
                match replay.lock() {
                    Ok(value) => {
                        if let Some(fence) = value.as_ref() {
                            if let Err(error) = fence.checkpoint(c) {
                                let _ = tx.send(Err(error));
                                return;
                            }
                        }
                    }
                    Err(_) => {
                        let _ = tx.send(Err(
                            "Recovery required: replay checkpoint state unavailable".into(),
                        ));
                        return;
                    }
                }
                let _ = tx.send(result);
            }))
            .map_err(|_| "数据库已停止".to_string())?;
        rx.await.map_err(error)?
    }
    pub async fn meta(&self, key: &str) -> Result<Option<String>, String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if key == "history_password_hash" {
            if let Some(files) = self.files.clone() {
                return self.call(move |_| files.history_hash()).await;
            }
        }
        let key = key.to_string();
        self.call(move |c| {
            c.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
                .optional()
                .map_err(error)
        })
        .await
    }
    pub async fn set_meta(&self, key: &str, value: &str) -> Result<(), String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if key == "history_password_hash" {
            if let Some(files) = self.files.clone() {
                let value = value.to_owned();
                return self.call(move |_| files.save_history_hash(&value)).await;
            }
        }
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
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if let Some(files) = self.files.clone() {
            return self.call(move |_| files.settings()).await;
        }
        match self.meta("settings").await? {
            Some(v) => decode(v),
            None => Ok(Settings::default()),
        }
    }
    #[cfg(test)]
    pub async fn save_settings(&self, v: &Settings) -> Result<(), String> {
        self.save_settings_checked(v, None).await.map(|_| ())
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
    pub async fn save_source(&self, s: &Source, token: Option<&str>) -> Result<Source, String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if self.files.is_some() {
            return self.save_file_source(s, token).await;
        }
        let mut s = s.clone();
        // Keep the legacy wire field readable, without retaining a second playback policy.
        s.sensitivity = "normal".into();
        let hash = token.map(token_hash);
        let expected = crate::app::context::expected_configuration("source", &s.id);
        let operation = crate::app::context::operation_id();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            revisions::source(&tx,&mut s,hash.as_deref(),expected)?;
            tx.execute("INSERT INTO sources(id,token_hash,data) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET token_hash=COALESCE(excluded.token_hash,sources.token_hash),data=excluded.data",params![s.id,hash,encode(&s)?]).map_err(error)?;
            if !s.enabled { briefings::invalidate_source(&tx, &s.id)?;automation::cancel_pending(&tx,None,Some(&s.id))?; }
            operations::link(&tx,operation.as_deref(),"source",&s.id,"result")?;
            tx.commit().map_err(error)?;Ok(s)
        }).await
    }
    pub async fn authenticate(&self, token: &str) -> Result<Option<Source>, String> {
        if token.trim().is_empty() {
            return Ok(None);
        }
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
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if self.files.is_some() {
            return self.delete_file_source(id).await;
        }
        let expected = crate::app::context::expected_configuration("source", id);
        let id = id.to_string();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            revisions::deleted(&tx,"source",&id,expected)?;mail_drafts::remove_draft(&tx,&id)?;
            automation::cancel_pending(&tx,None,Some(&id))?;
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
            let jobs:Vec<Job>=list_json(c,"SELECT data FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0 AND json_extract(data,'$.replay_of') IS NULL AND NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at DESC")?;
            let mut visible=Vec::new();for mut job in jobs {if let Some(projected)=mail_visibility::project(c,job.clone())?{job=projected;job.playback_history=playback::history(c,&job.id)?;visible.push(job);}}Ok(visible)
        })
        .await
    }
    // Count speech still needing attention, even when the main window is closed.
    pub async fn unspoken_count(&self) -> Result<u64, String> {
        self.message_counts()
            .await
            .map(|counts| counts.tray_unspoken)
    }
    pub async fn job(&self, id: &str) -> Result<Job, String> {
        let id = id.to_string();
        self.call(move |c| {
            let job = job_from(c, &id).or_else(|_| external_batches::receipt(c, &id))?;
            let mut job = mail_visibility::project(c, job)?
                .ok_or("此记录已按邮件类型隐藏，原始邮件仍保留")?;
            if job.replay_of.is_none() {
                job.playback_history = playback::history(c, &job.id)?;
            }
            Ok(job)
        })
        .await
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
                "SELECT data FROM events WHERE EXISTS(SELECT 1 FROM jobs j, json_each(j.data,'$.event_ids') ids WHERE ids.value=events.id AND COALESCE(json_extract(j.data,'$.deleted'),0)=0) ORDER BY created_at DESC",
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
                    let mut event: EventRecord = decode(v)?;
                    if event.source_kind.is_empty() {
                        event.source_kind = c
                            .query_row(
                                "SELECT json_extract(data,'$.kind') FROM sources WHERE id=?1",
                                [&event.source_id],
                                |r| r.get(0),
                            )
                            .optional()
                            .map_err(error)?
                            .unwrap_or_default();
                    }
                    if mail_visibility::keep_event(c, &event)? {
                        if mail_visibility::mixed_unknown(c, &event)? {
                            event.title = "需要核对的历史邮件".into();
                            event.body =
                                "部分原始成员已按邮件类型隐藏，请查看原文核对其余事项。".into();
                        }
                        out.push(event);
                    }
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
                j.status = "interrupted".into();
                j.wait_reason = Some("已处理，停止自动播报；音频未完整播放".into());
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
    // Visibility changes never erase the idempotency ledger or original evidence.
    pub async fn set_history_visibility(&self, id: &str, action: &str) -> Result<(), String> {
        let id = id.to_owned();
        let action = action.to_owned();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let mut job = job_from(&tx, &id)?;
            if !job.terminal()
                && !job.handled
                && !matches!(job.status.as_str(), "failed" | "interrupted")
            {
                return Err("请先停止播报，再归档或删除记录".into());
            }
            if job.deleted {
                return Err("记录已删除".into());
            }
            match action.as_str() {
                "archive" => job.archived = true,
                "restore" => job.archived = false,
                "delete" => {
                    job.deleted = true;
                    job.handled = true;
                }
                _ => return Err("未知记录操作".into()),
            }
            job.updated_at = now_ms();
            write_job(&tx, &job)?;
            if job.deleted {
                playback::cancel_for_deleted(&tx, &id)?;
            }
            tx.commit().map_err(error)
        })
        .await
    }
    // Read the work queue separately from the limited history shown in the UI.
    pub async fn pending_jobs(&self) -> Result<Vec<Job>, String> {
        self.call(|c| {let jobs:Vec<Job>=list_json(c, "SELECT data FROM jobs WHERE status IN ('pending_summary','queued') AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at")?;let mut visible=Vec::new();for job in jobs{if let Some(job)=mail_visibility::project(c,job)?{visible.push(job);}}Ok(visible)}).await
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
        let operation = crate::app::context::operation_id();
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
            if source.kind=="mail" {
                if let Some(identity)=&input.mail_identity {
                    let previous:Option<(String,String)>=tx.query_row("SELECT notification_job,notification_snapshot FROM mail_ledger WHERE key=?1 AND notification_job IS NOT NULL",[identity],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(error)?;
                    if let Some((id,snapshot))=previous {return Ok((job_from(&tx,&id).or_else(|_|decode(snapshot))?,false));}
                }
            }
            // Compare request content when the same source sends the same request key again.
            let mut fingerprint_input=input.clone();fingerprint_input.mail_identity=None;
            let fingerprint = token_hash(&format!("{kind}:{}", encode(&fingerprint_input)?));
            let key = key.or_else(|| input.event_id.clone());
            if let Some(k) = &key {
                let existing: Option<(String,String)> = tx.query_row(
                    "SELECT fingerprint,job_id FROM receipts WHERE source_id=?1 AND key=?2",
                    params![source.id,k], |r| Ok((r.get(0)?,r.get(1)?)),
                ).optional().map_err(error)?;
                if let Some((fp,id)) = existing {
                    if fp != fingerprint { return Err("IDEMPOTENCY_CONFLICT: 相同幂等键对应不同内容".into()); }
                    let previous=job_from(&tx,&id).or_else(|_|external_batches::receipt(&tx,&id)).or_else(|_|receipts::acknowledgement(&tx,&id))?;
                    if source.kind=="mail" {if let Some(identity)=&input.mail_identity {link_mail_receipt(&tx,identity,&previous)?;}}
                    operations::link(&tx,operation.as_deref(),"job",&previous.id,"target")?;
                    tx.commit().map_err(error)?;
                    return Ok((previous,false));
                }
            }
            let now = now_ms();
            let body = if kind == "speak" { input.text.clone() }
                else if !input.body.trim().is_empty() { input.body.clone() }
                else if !input.text.trim().is_empty() { input.text.clone() }
                else { input.title.clone() };
            if body.trim().is_empty() || (if source.kind=="mail" {body.len()>2*1024*1024+128*1024}else{body.chars().count()>10000}) { return Err("VALIDATION: 文本须为 1 至 10000 字符".into()); }
            let sensitivity = "normal".to_string();
            let mut priority = if input.priority == "urgent" { "urgent" } else { "normal" }.to_string();
            let title: String = if input.title.trim().is_empty() { body.chars().take(44).collect() } else if source.kind=="mail" {input.title.clone()} else { input.title.chars().take(300).collect() };
            let haystack = format!("{title} {body}").to_lowercase();
            let keywords = |field: &str| -> Vec<String> { source.config.get(field).and_then(serde_json::Value::as_array).map(|values| values.iter().filter_map(serde_json::Value::as_str).filter(|v| !v.trim().is_empty()).map(str::to_lowercase).collect()).unwrap_or_default() };
            if keywords("urgent_keywords").iter().any(|v| haystack.contains(v)) { priority="urgent".into(); }
            let includes = keywords("include_keywords");
            let filtered = kind == "event" && source.kind != "sms" && (keywords("exclude_keywords").iter().any(|v| haystack.contains(v)) || (!includes.is_empty() && !includes.iter().any(|v| haystack.contains(v))));
            let ev = EventRecord { mail_date:input.mail_date.clone(), mail_identity:input.mail_identity.clone(), source_kind:source.kind.clone(), id:uuid::Uuid::new_v4().to_string(), source_id:source.id.clone(), source:source.name.clone(), title:title.clone(), body:body.clone(), conversation_id:input.conversation_id.clone(), priority:priority.clone(), sensitivity:sensitivity.clone(), created_at:now, handled:false };
            if kind=="event" && source.kind=="webhook" && source.config.get("debounce_enabled").and_then(serde_json::Value::as_bool)==Some(true){
                let expires=input.ttl_seconds.map(|s|now+(s.min(604800)*1000) as i64);
                let job=external_batches::stage(&tx,&source,ev,key,fingerprint,expires,filtered,now)?;
                operations::link(&tx,operation.as_deref(),"job",&job.id,"created")?;
                tx.commit().map_err(error)?;return Ok((job,true));
            }
            // Only ordinary events from the same source and conversation may share a short batch.
            let mut merged = None;
            if input.mail_notice.is_none() && !filtered && kind == "event" && priority == "normal" && !input.conversation_id.is_empty() && merge_seconds > 0 {
                let mut st = tx.prepare("SELECT data FROM jobs WHERE source_id=?1 AND status IN ('pending_summary','queued') AND ready_at>?2 AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at DESC LIMIT 20").map_err(error)?;
                let rows = st.query_map(params![source.id,now],|r| r.get::<_,String>(0)).map_err(error)?;
                for row in rows {
                    let j: Job = decode(row.map_err(error)?)?;
                    if j.summary_retry.attempts > 0 || j.summary_retry.mail_reload_id.is_some() || tx.query_row("SELECT EXISTS(SELECT 1 FROM mail_summary_inputs WHERE job_id=?1)",[&j.id],|r|r.get::<_,bool>(0)).map_err(error)? || j.kind != "event" || j.priority != "normal" || j.merge_until <= now || j.handled || j.event_ids.len() >= 20 || j.original_text.chars().count() + body.chars().count() + 2 > 10000 { continue; }
                    if let Some(first) = j.event_ids.first() {
                        let raw: Option<String> = tx.query_row("SELECT data FROM events WHERE id=?1",[first],|r| r.get(0)).optional().map_err(error)?;
                        if let Some(raw) = raw { let other: EventRecord = decode(raw)?; if other.conversation_id == input.conversation_id { merged = Some(j); break; } }
                    }
                }
            }
            // A new batch gets a fixed deadline. New messages must not keep delaying it forever.
            let ready = now + if !filtered && kind == "event" && priority == "normal" { (merge_seconds*1000) as i64 } else { 0 };
            let creates_job=merged.is_none();
            let mut j = merged.unwrap_or_else(|| Job { replay_of:None,playback_run_id:String::new(),playback_history:Default::default(), content:Default::default(), speech:Default::default(), summary_retry: Default::default(), mail_presentations: Vec::new(), output_language: input.notice_language.clone(),
                summary_event_ids: Vec::new(), summary_mode: None, archived: false, deleted: false,
                id:uuid::Uuid::new_v4().to_string(), source_id:source.id.clone(), source_name:source.name.clone(), kind:if input.mail_notice.is_some(){"mail_notice".into()}else{kind.clone()}, title:title.clone(), text:String::new(), original_text:String::new(), event_ids:vec![], status:"queued".into(), wait_reason:None, error:None, priority:priority.clone(), sensitivity:sensitivity.clone(), created_at:now, updated_at:now, ready_at:ready, merge_until:ready, expires_at:input.ttl_seconds.map(|s| now+(s.min(604800)*1000) as i64), handled:false,
            });
            if !j.original_text.is_empty() { j.original_text.push_str("\n\n"); }
            j.original_text.push_str(&body);
            if filtered { j.status="skipped".into(); j.text=j.original_text.clone(); j.wait_reason=Some("已按来源关键词规则过滤，原文保留".into()); }
            else if let Some(notice)=&input.mail_notice {j.output_language=input.notice_language.clone();j.status="queued".into();j.text=notice.clone();j.summary_mode=Some("notice".into());}
            else if kind == "event" { j.summary_mode=None; j.status="pending_summary".into(); j.text.clear(); if !source.summary_enabled { j.wait_reason=Some("未启用 AI 整理；消息已保留，不自动播报原文".into()); } }
            else { j.status="queued".into(); j.text=j.original_text.clone(); j.summary_mode=None; }
            j.event_ids.push(ev.id.clone()); j.updated_at=now;
            tx.execute("INSERT INTO events(id,source_id,created_at,data) VALUES(?1,?2,?3,?4)",params![ev.id,source.id,now,encode(&ev)?]).map_err(error)?;
            write_job(&tx,&j)?;
            operations::link(&tx,operation.as_deref(),"job",&j.id,if creates_job{"created"}else{"target"})?;
            operations::link(&tx,operation.as_deref(),"event",&ev.id,"created")?;
            if let Some(k)=key { tx.execute("INSERT INTO receipts(source_id,key,fingerprint,job_id,created_at) VALUES(?1,?2,?3,?4,?5)",params![source.id,k,fingerprint,j.id,now]).map_err(error)?; }
            if source.kind=="mail" {if let Some(identity)=&input.mail_identity {
                link_mail_receipt(&tx,identity,&j)?;
            }}
            if !matches!(j.status.as_str(),"skipped"|"buffered") {
                automation::publish(&tx,&format!("message.received:{}",ev.id),"message.received",Some(&j.source_id),serde_json::json!({"job_id":j.id,"title":j.title,"text":j.original_text}))?;
            }
            // Publish the event, job, receipt and execution intents together.
            tx.commit().map_err(error)?;
            Ok((j,true))
        }).await
    }
    // After a restart, mark unfinished audio as interrupted instead of replaying it.
    pub async fn recover(&self) -> Result<(), String> {
        self.call(|c| {
            Self::recover_summary_jobs(c)?;
            let reading:Vec<Job>=list_json(c,"SELECT data FROM jobs WHERE json_extract(data,'$.content.reading.state')='pending'")?;
            for mut job in reading{job.content.reading.state="failed".into();job.content.reading.token=None;job.content.reading.error=Some("上次要点整理已中断，成功步骤已保留，可重试要点".into());write_job(c,&job)?;}

            let jobs: Vec<Job> = list_json(
                c,
                "SELECT data FROM jobs WHERE status IN ('playing','paused','synthesizing')",
            )?;
            for mut j in jobs {
                j.status = "interrupted".into();
                j.error = Some(if j.speech.parts.is_empty(){"应用上次退出时任务尚未完成，请手动重播"}else{"上次语音片段已中断，已完成片段保留；请继续未完成片段"}.into());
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
    pub async fn save_automation(&self, r: &AutomationRule) -> Result<AutomationRule, String> {
        let mut r = r.clone();
        let expected = crate::app::context::expected_configuration("automation_rule", &r.id);
        let operation = crate::app::context::operation_id();
        self.call(move|c|{let tx=c.transaction().map_err(error)?;
            if revisions::rule(&tx,&mut r,expected)?{automation::cancel_pending(&tx,Some(&r.id),None)?;}
            tx.execute("INSERT INTO automations(id,data) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",params![r.id,encode(&r)?]).map_err(error)?;
            operations::link(&tx,operation.as_deref(),"automation_rule",&r.id,"result")?;tx.commit().map_err(error)?;Ok(r)
        }).await
    }
    pub async fn delete_automation(&self, id: &str) -> Result<(), String> {
        let expected = crate::app::context::expected_configuration("automation_rule", id);
        let id = id.to_owned();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            revisions::deleted(&tx, "automation_rule", &id, expected)?;
            automation::cancel_pending(&tx, Some(&id), None)?;
            tx.execute("DELETE FROM automations WHERE id=?1", [id])
                .map_err(error)?;
            tx.commit().map_err(error)
        })
        .await
    }
    #[cfg(test)]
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
    pub async fn run_rows(&self) -> Result<Vec<AutomationRun>, String> {
        self.call(|conn|{let mut runs:Vec<AutomationRun>=list_json(conn,"SELECT json_set(data,'$.output','') FROM automation_runs ORDER BY created_at DESC,id DESC LIMIT 1")?;for run in &mut runs{run.output.clear();}Ok(runs)}).await
    }
    pub async fn run_detail(&self, id: &str) -> Result<AutomationRun, String> {
        let id = id.to_owned();
        self.call(move |conn| {
            let raw = conn
                .query_row(
                    "SELECT data FROM automation_runs WHERE id=?1",
                    [id],
                    |row| row.get(0),
                )
                .map_err(error)?;
            decode(raw)
        })
        .await
    }
    pub async fn runs(&self) -> Result<Vec<AutomationRun>, String> {
        self.call(|c| {
            list_json(
                c,
                "SELECT data FROM automation_runs ORDER BY created_at DESC, id DESC LIMIT 100",
            )
        })
        .await
    }
    pub async fn runs_page(
        &self,
        cursor: Option<(i64, String)>,
    ) -> Result<Vec<AutomationRun>, String> {
        self.call(move |c| {
            let (time,id) = cursor.map(|(time,id)| (Some(time),id)).unwrap_or((None,String::new()));
            let mut query = c.prepare("SELECT data FROM automation_runs WHERE (?1 IS NULL OR created_at < ?1 OR (created_at = ?1 AND id < ?2)) ORDER BY created_at DESC, id DESC LIMIT 51").map_err(error)?;
            let rows = query.query_map(params![time,id], |row| row.get::<_,String>(0)).map_err(error)?;
            rows.map(|row| decode(row.map_err(error)?)).collect()
        }).await
    }
    pub async fn clear_history(&self) -> Result<(), String> {
        self.call(|c| {
            let tx = c.transaction().map_err(error)?;
            receipts::retire_all(&tx)?;
            tx.execute_batch("DELETE FROM mail_language_cache;DELETE FROM external_batches;DELETE FROM mail_visibility;DELETE FROM mail_review_scope_delivery;DELETE FROM mail_review_members;DELETE FROM mail_reviews;UPDATE mail_ledger SET message_json=NULL,header_json=NULL,body_state='expired',body_error=NULL,analysis_json=NULL,error=NULL,claimed_run=NULL,reminded_at=NULL,analysis_state=CASE WHEN analysis_state='done' THEN 'expired' ELSE 'pending' END;DELETE FROM briefing_members;DELETE FROM events;DELETE FROM jobs;UPDATE control_operations SET state='cancelled' WHERE principal='automation' AND state='accepted';UPDATE automation_dispatches SET rule_json=NULL,payload_json=NULL;DELETE FROM automation_runs;DELETE FROM meta WHERE key IN ('backlog_pending','backlog_episode');").map_err(error)?;
            tx.commit().map_err(error)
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
                "DELETE FROM jobs WHERE created_at<?1 AND COALESCE(json_extract(data,'$.archived'),0)=0 AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND status IN ('completed','cancelled','skipped','expired') AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id OR bm.briefing_job_id=jobs.id)",
                [cutoff],
            )
            .map_err(error)?;
            tx.execute("DELETE FROM events WHERE created_at<?1 AND NOT EXISTS (SELECT 1 FROM external_batch_members m JOIN external_batches b ON b.id=m.batch_id WHERE m.event_id=events.id AND b.state IN ('collecting','ready','recovering','processing')) AND NOT EXISTS (SELECT 1 FROM jobs j, json_each(j.data,'$.event_ids') ids WHERE ids.value=events.id)", [cutoff]).map_err(error)?;
            tx.execute("DELETE FROM external_batches WHERE first_at<?1 AND state IN ('done','cancelled','filtered','expired') AND NOT EXISTS(SELECT 1 FROM jobs WHERE jobs.id=external_batches.id)",[cutoff]).map_err(error)?;
            tx.execute("UPDATE mail_review_scope_delivery SET summary_text=NULL,detail_text=NULL WHERE NOT EXISTS(SELECT 1 FROM jobs WHERE jobs.id=mail_review_scope_delivery.job_id OR jobs.id=mail_review_scope_delivery.last_replay_job)",[]).map_err(error)?;
            receipts::retire_missing(&tx)?;
            tx.commit().map_err(error)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn unlimited_retention_preserves_old_records_but_finite_retention_expires_them() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("retention")).unwrap();
        db.save_source(&src(), None).await.unwrap();
        let (job, _) = db
            .ingest(
                src(),
                Incoming {
                    text: "retention fixture".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap();
        let id = job.id.clone();
        db.edit_job(&id, |j| {
            j.status = "completed".into();
            j.created_at = 1;
            Ok(())
        })
        .await
        .unwrap();
        db.call(move |c| {
            c.execute("UPDATE jobs SET created_at=1 WHERE id=?1", [id])
                .map(|_| ())
                .map_err(error)
        })
        .await
        .unwrap();
        db.prune(0).await.unwrap();
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        db.prune(1).await.unwrap();
        assert!(db.jobs().await.unwrap().is_empty());
    }
    fn src() -> Source {
        Source {
            revision: 0,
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
    async fn legacy_event_kind_is_resolved_from_source_without_rewriting_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let source = src();
        db.save_source(&source, None).await.unwrap();
        let (job, _) = db
            .ingest(
                source,
                Incoming {
                    body: "发件人：not actually mail".into(),
                    ..Default::default()
                },
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap();
        db.call(|c| {
            c.execute(
                "UPDATE events SET data=json_remove(data,'$.source_kind')",
                [],
            )
            .map(|_| ())
            .map_err(error)
        })
        .await
        .unwrap();
        let events = db.job_events(&job).await.unwrap();
        assert_eq!(events[0].source_kind, "webhook");
        assert_eq!(events[0].body, "发件人：not actually mail");
        let stored: Option<String> = db
            .call(|c| {
                c.query_row(
                    "SELECT json_extract(data,'$.source_kind') FROM events LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .map_err(error)
            })
            .await
            .unwrap();
        assert!(stored.is_none());
    }
    #[tokio::test]
    async fn automation_history_pages_all_records_with_stable_ties() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
        for index in 0..123 {
            db.record_run(AutomationRun {
                id: format!("run-{index:03}"),
                rule_id: "rule".into(),
                rule_name: "Fixture".into(),
                event: "speech.completed".into(),
                started_at: 100 + index / 3,
                finished_at: None,
                success: false,
                output: String::new(),
                error: None,
                operation_id: None,
                state: String::new(),
                event_id: None,
                rule_version: None,
            })
            .await
            .unwrap();
        }
        let mut cursor = None;
        let mut ids = std::collections::HashSet::new();
        let mut previous = None;
        loop {
            let mut page = db.runs_page(cursor).await.unwrap();
            let more = page.len() > 50;
            page.truncate(50);
            for run in &page {
                let key = (run.started_at, run.id.clone());
                if let Some(old) = &previous {
                    assert!(&key < old);
                }
                previous = Some(key);
                assert!(ids.insert(run.id.clone()));
            }
            if !more {
                break;
            }
            cursor = page.last().map(|run| (run.started_at, run.id.clone()));
        }
        assert_eq!(ids.len(), 123);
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

#[path = "db_mail_setup.rs"]
mod mail_setup;

#[path = "db_mail_review.rs"]
mod mail_review;

#[path = "db_review_delivery.rs"]
mod review_delivery;

#[path = "db_review_reuse.rs"]
mod review_reuse;

#[path = "db_external_batches.rs"]
mod external_batches;

#[path = "db_review_history.rs"]
mod review_history;

#[path = "db_mail_visibility.rs"]
mod mail_visibility;

#[path = "db_live_mail.rs"]
mod live_mail;

#[cfg(test)]
#[path = "db_mail_acceptance_tests.rs"]
mod mail_acceptance_tests;
