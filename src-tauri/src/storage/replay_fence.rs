//! An external high-water mark prevents an older SQLite snapshot from silently
//! becoming an executor again. It is checkpointed before an acknowledged result.
use super::{db, private_files};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watermark {
    pub schema: u32,
    pub database_id: String,
    pub revision: u64,
}
pub struct Fence {
    directory: PathBuf,
    pub broken: AtomicBool,
    last: AtomicU64,
}
pub fn state(c: &Connection) -> Result<Watermark, String> {
    let id: String = c
        .query_row(
            "SELECT value FROM meta WHERE key='service_database_id'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| "Recovery required: database identity is missing")?;
    uuid::Uuid::parse_str(&id).map_err(|_| "Recovery required: database identity is invalid")?;
    let revision: String = c
        .query_row(
            "SELECT value FROM meta WHERE key='service_durable_revision'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| "Recovery required: database revision is missing")?;
    Ok(Watermark {
        schema: 1,
        database_id: id,
        revision: revision
            .parse()
            .map_err(|_| "Recovery required: database revision is invalid")?,
    })
}
pub fn read(directory: &Path) -> Result<Option<Watermark>, String> {
    private_files::read(&directory.join("control/replay-fence.json"), 4096)?
        .map(|bytes| {
            serde_json::from_slice(&bytes)
                .map_err(|_| "Recovery required: invalid replay fence".into())
        })
        .transpose()
}
pub fn validate(c: &Connection, directory: &Path) -> Result<Watermark, String> {
    let current = state(c)?;
    let fence = read(directory)?.ok_or("Recovery required: replay fence is missing")?;
    if fence.schema != 1
        || fence.database_id != current.database_id
        || fence.revision > current.revision
    {
        return Err(
            "Recovery required: database is older than its acknowledged replay fence".into(),
        );
    }
    Ok(current)
}
impl Fence {
    pub fn new(directory: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            directory,
            broken: AtomicBool::new(false),
            last: AtomicU64::new(u64::MAX),
        })
    }
    pub fn checkpoint(&self, c: &Connection) -> Result<(), String> {
        let result = (|| {
            if self.broken.load(Ordering::SeqCst) {
                return Err("Recovery required: replay checkpoint failed".into());
            }
            let current = state(c)?;
            let last = self.last.load(Ordering::SeqCst);
            if last != u64::MAX && current.revision < last {
                return Err("Recovery required: database revision moved backwards".into());
            }
            if current.revision == last {
                return Ok(());
            }
            if let Some(old) = read(&self.directory)? {
                if old.database_id != current.database_id || old.revision > current.revision {
                    return Err("Recovery required: replay fence cannot move backwards".into());
                }
            }
            private_files::put(
                &self.directory.join("control/replay-fence.json"),
                &serde_json::to_vec(&current).map_err(|_| "Replay checkpoint encoding failed")?,
            )?;
            self.last.store(current.revision, Ordering::SeqCst);
            Ok(())
        })();
        if result.is_err() {
            self.broken.store(true, Ordering::SeqCst);
        }
        result
    }
}
pub fn install(c: &Connection) -> Result<(), String> {
    c.execute(
        "INSERT OR IGNORE INTO meta VALUES('service_database_id',?1)",
        [uuid::Uuid::new_v4().to_string()],
    )
    .map_err(|_| "Cannot initialize database identity")?;
    c.execute(
        "INSERT OR IGNORE INTO meta VALUES('service_durable_revision','0')",
        [],
    )
    .map_err(|_| "Cannot initialize durable revision")?;
    const TABLES: &[&str] = &[
        "jobs",
        "events",
        "sources",
        "receipts",
        "receipt_tombstones",
        "mail_ledger",
        "mail_review_scope_delivery",
        "sms_claims",
        "briefing_members",
        "playback_runs",
        "control_operations",
        "automation_dispatches",
        "automation_runs",
        "configuration_revisions",
        "mail_setup_attempts",
        "mail_owned_credentials",
    ];
    for table in TABLES {
        let exists: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                [table],
                |row| row.get(0),
            )
            .map_err(|_| "Cannot inspect durable tables")?;
        if !exists {
            continue;
        }
        for action in ["INSERT", "UPDATE", "DELETE"] {
            let name = format!("service_fence_{table}_{}", action.to_lowercase());
            c.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS {name} AFTER {action} ON {table} BEGIN UPDATE meta SET value=CAST(value AS INTEGER)+1 WHERE key='service_durable_revision'; END;")).map_err(|_|"Cannot install replay checkpoint trigger")?;
        }
    }
    for (action, prefix) in [("INSERT", "NEW"), ("UPDATE", "NEW"), ("DELETE", "OLD")] {
        c.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS service_fence_meta_{} AFTER {action} ON meta WHEN {prefix}.key GLOB 'mail_cursor:*' OR {prefix}.key GLOB 'sms-watermark:*' OR {prefix}.key='notification_cursor' OR {prefix}.key GLOB 'notification_seen:*' BEGIN UPDATE meta SET value=CAST(value AS INTEGER)+1 WHERE key='service_durable_revision'; END;",action.to_lowercase())).map_err(|_|"Cannot protect cursor checkpoints")?;
    }
    Ok(())
}
impl db::Database {
    pub async fn enable_replay_fence(&self, directory: &Path) -> Result<(), String> {
        let directory = directory.to_owned();
        let config = self.replay.clone();
        self.call(move |c| {
            validate(c, &directory)?;
            install(c)?;
            *config.lock().map_err(|_| "Replay checkpoint unavailable")? =
                Some(Fence::new(directory));
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{Incoming, Source};
    async fn fixture() -> (tempfile::TempDir, db::Database, Source) {
        let root = tempfile::tempdir().unwrap();
        let database = db::Database::open(&root.path().join("oris.sqlite")).unwrap();
        database
            .call(|c| {
                install(c)?;
                Ok(())
            })
            .await
            .unwrap();
        let fence = Fence::new(root.path().to_owned());
        database.call(move |c| fence.checkpoint(c)).await.unwrap();
        database.enable_replay_fence(root.path()).await.unwrap();
        let source = Source {
            revision: 0,
            id: "fixture".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        let source = database.save_source(&source, None).await.unwrap();
        (root, database, source)
    }
    #[tokio::test]
    async fn acknowledgement_advances_the_fence_and_an_older_database_is_rejected() {
        let (root, database, source) = fixture().await;
        let old = root.path().join("older.sqlite");
        let snapshot = old.clone();
        database
            .call(move |c| {
                c.backup(rusqlite::DatabaseName::Main, &snapshot, None)
                    .map_err(|_| "Fixture backup failed".into())
            })
            .await
            .unwrap();
        database
            .ingest(
                source,
                Incoming {
                    text: "Fixture".into(),
                    ..Default::default()
                },
                "speak".into(),
                Some("key".into()),
                0,
            )
            .await
            .unwrap();
        let acknowledged = read(root.path()).unwrap().unwrap();
        assert!(acknowledged.revision > 0);
        let current = database.call(|c| state(c)).await.unwrap();
        assert_eq!(current.revision, acknowledged.revision);
        let old = Connection::open(old).unwrap();
        assert!(validate(&old, root.path()).unwrap_err().contains("older"));
    }
    #[tokio::test]
    async fn a_failed_fence_is_not_acknowledged_and_blocks_further_database_work() {
        let (root, database, source) = fixture().await;
        let path = root.path().join("control/replay-fence.json");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(database
            .ingest(
                source,
                Incoming {
                    text: "Unacknowledged fixture".into(),
                    ..Default::default()
                },
                "speak".into(),
                Some("key".into()),
                0
            )
            .await
            .is_err());
        assert!(database
            .jobs()
            .await
            .unwrap_err()
            .contains("Recovery required"));
    }
}
