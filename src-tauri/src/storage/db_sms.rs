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
fn update_counts(
    conn: &Connection,
    source: &str,
    update: impl FnOnce(&mut SmsCounts),
) -> Result<(), String> {
    let key = format!("sms-counts:{source}");
    let mut counts: SmsCounts = conn
        .query_row("SELECT value FROM meta WHERE key=?1", [&key], |row| {
            row.get(0)
        })
        .optional()
        .map_err(error)?
        .map(decode)
        .transpose()?
        .unwrap_or_default();
    update(&mut counts);
    conn.execute(
        "INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, encode(&counts)?],
    )
    .map_err(error)?;
    Ok(())
}

fn finish_claim(
    conn: &Connection,
    source: &str,
    key: &str,
    state: &str,
    failure: Option<&str>,
) -> Result<(), String> {
    let changed = conn
        .execute(
            "UPDATE sms_claims SET state=?2 WHERE key=?1 AND state='claimed'",
            params![key, state],
        )
        .map_err(error)?;
    if changed == 0 {
        return Ok(());
    }
    update_counts(conn, source, |counts| match state {
        "code" | "notice" => counts.classified += 1,
        "ignored" => {
            counts.classified += 1;
            counts.skipped += 1;
        }
        "private_or_other" => counts.skipped += 1,
        "excluded" => counts.excluded += 1,
        "classification_failed" => {
            counts.failed += 1;
            counts.last_failure = failure.map(str::to_owned);
        }
        _ => {}
    })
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
        skipped: usize,
        unsupported: usize,
    ) -> Result<(), String> {
        let source = source.to_owned();
        let key = format!("sms-watermark:{source}:{epoch}");
        let value = encode(watermark)?;
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let changed = tx.execute(
                "INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE meta.value!=excluded.value",
                params![key, value],
            ).map_err(error)?;
            if changed != 0 && (skipped != 0 || unsupported != 0) {
                update_counts(&tx, &source, |counts| {
                    counts.skipped += skipped as u64;
                    counts.unsupported += unsupported as u64;
                })?;
            }
            tx.commit().map_err(error)
        }).await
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
                finish_claim(&tx, &source, &key, "notice", None)?;
            }
            tx.commit().map_err(error)?;
            Ok(!accepted)
        })
        .await
    }
    pub async fn sms_finish(
        &self,
        source: &str,
        guid: &str,
        state: &str,
        failure: Option<&str>,
    ) -> Result<(), String> {
        let key = token_hash(guid);
        let (source, state, failure) = (
            source.to_owned(),
            state.to_owned(),
            failure.map(str::to_owned),
        );
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            finish_claim(&tx, &source, &key, &state, failure.as_deref())?;
            tx.commit().map_err(error)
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
            let failure =
                (state == "classification_failed").then_some("classification unavailable");
            db.sms_finish("source", state, state, failure)
                .await
                .unwrap();
            db.sms_finish("source", state, state, failure)
                .await
                .unwrap();
            assert!(!db.sms_claim("source", state).await.unwrap());
        }
        let counts = db.sms_counts("source").await.unwrap();
        assert_eq!(
            (
                counts.classified,
                counts.excluded,
                counts.failed,
                counts.skipped
            ),
            (3, 1, 1, 2)
        );
        assert_eq!(
            counts.last_failure.as_deref(),
            Some("classification unavailable")
        );
        db.close().await.unwrap();
    }
    #[tokio::test]
    async fn claims_survive_restart_without_storing_body_or_code() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("db");
        let db = Database::open(&p).unwrap();
        assert!(db.sms_claim("source", "fixture-guid").await.unwrap());
        db.sms_finish("source", "fixture-guid", "code", None)
            .await
            .unwrap();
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
        other
            .sms_checkpoint("source", "epoch", &w, 2, 3)
            .await
            .unwrap();
        other
            .sms_checkpoint("source", "epoch", &w, 2, 3)
            .await
            .unwrap();
        let counts = db.sms_counts("source").await.unwrap();
        assert_eq!(
            (counts.classified, counts.skipped, counts.unsupported),
            (1, 2, 3)
        );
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
