// Persist SMS watermarks, processing claims and counts without duplicating collected messages.
use super::*;
use crate::platform::sms::Watermark;
use serde::{Deserialize, Serialize};
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct SmsCounts {
    pub excluded: u64,
    pub classified: u64,
    pub unsupported: u64,
    pub failed: u64,
    #[serde(default)]
    pub last_failure: Option<String>,
    pub skipped: u64,
}
pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS sms_claims(key TEXT PRIMARY KEY,state TEXT NOT NULL,created_at INTEGER NOT NULL);").map_err(error)
}
impl Database {
    pub async fn sms_watermark(
        &self,
        source: &str,
        epoch: &str,
    ) -> Result<Option<Watermark>, String> {
        self.meta(&format!("sms-watermark:{source}:{epoch}"))
            .await?
            .map(decode)
            .transpose()
    }
    pub async fn sms_checkpoint(
        &self,
        source: &str,
        epoch: &str,
        watermark: &Watermark,
    ) -> Result<(), String> {
        self.set_meta(
            &format!("sms-watermark:{source}:{epoch}"),
            &encode(watermark)?,
        )
        .await
    }
    pub async fn sms_claim(&self, source: &str, guid: &str) -> Result<bool, String> {
        let source = source.to_owned();
        let key = token_hash(guid);
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            tx.execute(
                "INSERT OR IGNORE INTO sms_claims VALUES(?1,'claimed',?2)",
                params![key, now_ms()],
            )
            .map_err(error)?;
            let state: String = tx
                .query_row("SELECT state FROM sms_claims WHERE key=?1", [&key], |r| {
                    r.get(0)
                })
                .map_err(error)?;
            if state != "claimed" {
                return Ok(false);
            }
            // The single SMS watcher may resume unfinished work after a failed
            // ingest or restart. A committed stable event receipt wins even if
            // finish/checkpoint was interrupted; never classify or enqueue it again.
            let accepted: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM receipts WHERE source_id=?1 AND key=?2)",
                    params![source, format!("sms:{key}")],
                    |r| r.get(0),
                )
                .map_err(error)?;
            if accepted {
                tx.execute("UPDATE sms_claims SET state='notice' WHERE key=?1", [&key])
                    .map_err(error)?;
            }
            tx.commit().map_err(error)?;
            Ok(!accepted)
        })
        .await
    }
    pub async fn sms_finish(&self, guid: &str, state: &str) -> Result<(), String> {
        let key = token_hash(guid);
        let state = state.to_owned();
        self.call(move |c| {
            c.execute(
                "UPDATE sms_claims SET state=?2 WHERE key=?1",
                params![key, state],
            )
            .map(|_| ())
            .map_err(error)
        })
        .await
    }
    pub async fn sms_counts(&self, source: &str) -> Result<SmsCounts, String> {
        self.meta(&format!("sms-counts:{source}"))
            .await?
            .map(decode)
            .transpose()
            .map(|v| v.unwrap_or_default())
    }
    pub async fn save_sms_counts(&self, source: &str, counts: &SmsCounts) -> Result<(), String> {
        self.set_meta(&format!("sms-counts:{source}"), &encode(counts)?)
            .await
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn only_unfinished_claims_can_resume() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("db")).unwrap();
        assert!(db.sms_claim("source", "unfinished").await.unwrap());
        assert!(db.sms_claim("source", "unfinished").await.unwrap());
        for state in [
            "code",
            "notice",
            "excluded",
            "private_or_other",
            "classification_failed",
            "permission_changed",
            "policy_changed",
            "ignored",
        ] {
            assert!(db.sms_claim("source", state).await.unwrap());
            db.sms_finish(state, state).await.unwrap();
            assert!(!db.sms_claim("source", state).await.unwrap());
        }
        db.close().await.unwrap();
    }
    #[tokio::test]
    async fn claims_survive_restart_without_storing_body_or_code() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("db");
        let db = Database::open(&p).unwrap();
        assert!(db.sms_claim("source", "fixture-guid").await.unwrap());
        db.sms_finish("fixture-guid", "code").await.unwrap();
        let other = Database::open(&p).unwrap();
        assert!(!other.sms_claim("source", "fixture-guid").await.unwrap());
        let count = other
            .call(|c| {
                c.query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, u64>(0))
                    .map_err(error)
            })
            .await
            .unwrap();
        assert_eq!(count, 0);
        let w = Watermark {
            identity: "fixture".into(),
            row: 4,
            since_ms: 1,
            observed_at: 1,
        };
        other.sms_checkpoint("source", "epoch", &w).await.unwrap();
        assert_eq!(
            db.sms_watermark("source", "epoch")
                .await
                .unwrap()
                .unwrap()
                .row,
            4
        );
        assert!(db
            .sms_watermark("source", "new-epoch")
            .await
            .unwrap()
            .is_none());
    }
}
