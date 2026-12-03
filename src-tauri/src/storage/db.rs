// Own the SQLite worker and assemble storage modules; async callers submit work through Database::call.
#[path = "db_ai_recovery.rs"]
mod ai_recovery;
#[path = "db_jobs.rs"]
mod jobs_store;
#[path = "db_retention.rs"]
mod retention_store;
#[path = "db_sources.rs"]
mod sources_store;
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

#[path = "db_reminders.rs"]
mod reminders;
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
    search::sync_job(conn, j)?;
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
#[path = "db_search.rs"]
pub(crate) mod search;
#[path = "db_settings.rs"]
mod settings_store;
#[path = "db_usage.rs"]
pub(crate) mod usage;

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
                conn.execute_batch("PRAGMA auto_vacuum=INCREMENTAL; PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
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
                reminders::initialize(&conn)?;
                mail_visibility::initialize(&conn)?;
                mail_drafts::initialize(&conn)?;
                search::initialize(&conn)?;
                usage::initialize(&conn)?;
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

#[cfg(test)]
#[path = "db/tests.rs"]
mod tests;

#[path = "db_notification_batches.rs"]
mod notification_batches;
#[path = "db_notification_policy.rs"]
mod notification_policy;

#[path = "db_return_timeline.rs"]
mod return_timeline;
