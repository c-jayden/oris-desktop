// Read-only adapter for an undocumented Messages database. Never creates or repairs it.
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Watermark {
    pub identity: String,
    pub row: i64,
    pub since_ms: i64,
    #[serde(default)]
    pub observed_at: i64,
}
#[derive(Clone)]
pub struct Message {
    pub guid: String,
    pub sender: String,
    pub body: String,
    pub service: String,
    pub received_at: i64,
}
pub struct Batch {
    pub watermark: Watermark,
    pub messages: Vec<Message>,
    pub skipped: usize,
    pub unsupported: usize,
    pub initialized: bool,
}

pub fn database_path() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Messages/chat.db"))
    } else {
        None
    }
}
fn open(path: &Path) -> Result<Connection, String> {
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())?;
    c.busy_timeout(std::time::Duration::from_secs(1))
        .map_err(|e| e.to_string())?;
    c.execute_batch("PRAGMA query_only=ON;")
        .map_err(|e| e.to_string())?;
    for (table, required) in [
        (
            "message",
            vec!["guid", "handle_id", "service", "date", "is_from_me"],
        ),
        ("handle", vec!["id"]),
    ] {
        let mut s = c
            .prepare(&format!("PRAGMA table_info({table})"))
            .map_err(|e| e.to_string())?;
        let columns = s
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .collect::<Result<HashSet<_>, _>>()
            .map_err(|e| e.to_string())?;
        if required.iter().any(|name| !columns.contains(*name))
            || (table == "message"
                && !columns.contains("text")
                && !columns.contains("attributedBody"))
        {
            return Err("unsupported_schema".into());
        }
    }
    Ok(c)
}
fn identity(path: &Path) -> Result<String, String> {
    let metadata = path.metadata().map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}", metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        Ok(path.to_string_lossy().into_owned())
    }
}
fn high_water(c: &Connection) -> Result<i64, String> {
    c.query_row("SELECT COALESCE(MAX(ROWID),0) FROM message", [], |r| {
        r.get(0)
    })
    .map_err(|e| e.to_string())
}
// Foreground checks and the enabled watcher share a short metadata-only cache.
// Final pre-delivery access checks still bypass this cache.
pub fn cached_access_status() -> Value {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(std::time::Instant, Value)>>> =
        std::sync::OnceLock::new();
    let mut cache = CACHE
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some((at, value)) = &*cache {
        if at.elapsed() < std::time::Duration::from_secs(2) {
            return value.clone();
        }
    }
    let value = access_status();
    *cache = Some((std::time::Instant::now(), value.clone()));
    value
}
pub fn access_status() -> Value {
    database_path().map(|p|inspect(&p)).unwrap_or_else(||json!({"available":false,"status":"unsupported_platform","message":"短信来源目前仅支持 macOS。"}))
}
pub fn inspect(path: &Path) -> Value {
    match open(path) {
        Ok(_) => {
            json!({"available":true,"status":"readable","message":"本地信息存储可只读访问；尚不代表短信转发或接收已验证。","services":["SMS","RCS"],"format":"plain_text_and_known_typedstream"})
        }
        Err(error) => {
            let status = if error == "unsupported_schema" {
                "unsupported_schema"
            } else if !path.exists() {
                "not_found"
            } else if error.to_lowercase().contains("authoriz")
                || error.to_lowercase().contains("permission")
                || error.contains("unable to open")
            {
                "permission_required"
            } else {
                "read_error"
            };
            let message=match status {"unsupported_schema"=>"当前信息数据库格式不兼容，未读取短信正文。","not_found"=>"未找到信息存储，请先在 Mac 信息 App 中配置短信同步。","permission_required"=>"系统拒绝读取。请在完全磁盘访问中允许 ORIS。若系统提示需要重新打开，请退出并重新打开 ORIS。",_=>"信息存储暂不可读或损坏，未接入；请重试或检查系统兼容性。"};
            json!({"available":false,"status":status,"message":message})
        }
    }
}
// Modern Messages dates are nanoseconds since 2001. Older seconds remain supported.
pub fn timestamp(value: i64) -> Option<i64> {
    if value <= 0 {
        return None;
    }
    let ms = if value > 10_000_000_000 {
        value.checked_div(1_000_000)?
    } else {
        value.checked_mul(1000)?
    };
    ms.checked_add(978_307_200_000)
}
pub fn read_batch(path: &Path, prior: Option<Watermark>, now: i64) -> Result<Batch, String> {
    let c = open(path)?;
    let id = identity(path)?;
    let high = high_water(&c)?;
    let prior = prior.filter(|p| p.identity == id && p.row <= high);
    let Some(mut watermark) = prior else {
        return Ok(Batch {
            watermark: Watermark {
                identity: id,
                row: high,
                since_ms: now,
                observed_at: now,
            },
            messages: vec![],
            skipped: 0,
            unsupported: 0,
            initialized: true,
        });
    };
    // Page metadata first: never fetch historical/iMessage/outgoing bodies.
    let mut s=c.prepare("SELECT ROWID,guid,service,date,is_from_me FROM message WHERE ROWID>?1 ORDER BY ROWID LIMIT 100").map_err(|e|e.to_string())?;
    let rows = s
        .query_map([watermark.row], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<i64>>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let columns = c
        .prepare("PRAGMA table_info(message)")
        .map_err(|e| e.to_string())?
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .collect::<Result<HashSet<_>, _>>()
        .map_err(|e| e.to_string())?;
    let text = if columns.contains("text") {
        "m.text"
    } else {
        "NULL"
    };
    let rich = if columns.contains("attributedBody") {
        "m.attributedBody"
    } else {
        "NULL"
    };
    let content_query=format!("SELECT {text},h.id,{rich} FROM message m LEFT JOIN handle h ON h.ROWID=m.handle_id WHERE m.ROWID=?1");
    let mut batch = Batch {
        watermark: watermark.clone(),
        messages: vec![],
        skipped: 0,
        unsupported: 0,
        initialized: false,
    };
    for (row, guid, service, date, outgoing) in rows {
        watermark.row = row;
        let Some(at) = date.and_then(timestamp) else {
            batch.skipped += 1;
            continue;
        };
        let service = service.unwrap_or_default();
        if outgoing != Some(0)
            || !matches!(service.as_str(), "SMS" | "RCS")
            || at < watermark.since_ms
            || at < watermark.observed_at.saturating_sub(600_000)
            || at > now + 60_000
        {
            batch.skipped += 1;
            continue;
        }
        let Some(guid) = guid.filter(|g| !g.is_empty()) else {
            batch.unsupported += 1;
            continue;
        };
        type StoredMessage = (Option<String>, Option<String>, Option<Vec<u8>>);
        let content: Option<StoredMessage> = c
            .query_row(&content_query, [row], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()
            .map_err(|e| e.to_string())?;
        let content = content.and_then(|(text, sender, rich)| {
            let body = text
                .filter(|t| !t.trim().is_empty())
                .or_else(|| rich.as_deref().and_then(super::sms_body::decode));
            Some((body?, sender?))
        });
        match content {
            Some((body, sender))
                if !body.trim().is_empty()
                    && body.chars().count() <= 10_000
                    && !sender.is_empty() =>
            {
                batch.messages.push(Message {
                    guid,
                    sender,
                    body,
                    service,
                    received_at: at,
                })
            }
            _ => batch.unsupported += 1,
        }
    }
    // Record the last fully drained observation, with ten minutes of forwarding
    // latency tolerance. Unlike OTP expiry, this is not an age limit relative to
    // now: messages received during sleep remain eligible.
    if watermark.row >= high {
        watermark.observed_at = now;
    }
    batch.watermark = watermark;
    Ok(batch)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, PathBuf, Connection) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("chat.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch("CREATE TABLE message(guid TEXT,text TEXT,handle_id INTEGER,service TEXT,date INTEGER,is_from_me INTEGER);CREATE TABLE handle(id TEXT);INSERT INTO handle VALUES('10690000');").unwrap();
        (d, p, c)
    }
    fn insert(c: &Connection, id: &str, service: &str, at: i64, outgoing: i64, body: Option<&str>) {
        c.execute(
            "INSERT INTO message VALUES(?1,?2,1,?3,?4,?5)",
            rusqlite::params![
                id,
                body,
                service,
                (at - 978_307_200_000) * 1_000_000,
                outgoing
            ],
        )
        .unwrap();
    }
    #[test]
    fn only_new_incoming_supported_messages_are_read() {
        let (_d, p, c) = fixture();
        let now = 1_800_000_000_000;
        insert(&c, "history", "SMS", now, 0, Some("old"));
        let initial = read_batch(&p, None, now).unwrap();
        assert!(initial.initialized && initial.messages.is_empty());
        for (id, service, date, own, body) in [
            (
                "new",
                "SMS",
                now + 1000,
                0,
                Some("【合成服务】验证码 482916"),
            ),
            ("rcs", "RCS", now + 1000, 0, Some("service")),
            ("personal", "iMessage", now + 1000, 0, Some("private")),
            ("sent", "SMS", now + 1000, 1, Some("outgoing")),
            ("backfill", "SMS", now - 1000, 0, Some("old sync")),
            ("rich", "SMS", now + 1000, 0, None),
            ("future", "SMS", now + 90_000, 0, Some("future")),
            ("unknown", "MMS", now + 1000, 0, Some("unknown service")),
        ] {
            insert(&c, id, service, date, own, body);
        }
        let batch = read_batch(&p, Some(initial.watermark), now + 2000).unwrap();
        assert_eq!(batch.messages.len(), 2);
        assert_eq!(batch.messages[0].guid, "new");
        assert_eq!(batch.unsupported, 1);
        assert_eq!(batch.skipped, 5);
        assert!(read_batch(&p, Some(batch.watermark), now + 2000)
            .unwrap()
            .messages
            .is_empty());
        assert_eq!(
            c.query_row("SELECT text FROM message WHERE guid='personal'", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
            "private"
        );
        assert!(open(&p)
            .unwrap()
            .execute("DELETE FROM message", [])
            .is_err());
    }
    #[test]
    fn restarts_page_without_replaying_and_reset_never_replays() {
        let (_d, p, c) = fixture();
        let now = 1_800_000_000_000;
        let initial = read_batch(&p, None, now).unwrap();
        for n in 0..205 {
            insert(&c, &format!("id-{n}"), "SMS", now + 1, 0, Some("service"));
        }
        let a = read_batch(&p, Some(initial.watermark), now + 2).unwrap();
        assert_eq!(a.messages.len(), 100);
        let b = read_batch(&p, Some(a.watermark), now + 2).unwrap();
        assert_eq!(b.messages.len(), 100);
        let z = read_batch(&p, Some(b.watermark), now + 2).unwrap();
        assert_eq!(z.messages.len(), 5);
        c.execute("DELETE FROM message", []).unwrap();
        let reset = read_batch(&p, Some(z.watermark), now + 3).unwrap();
        assert!(reset.initialized && reset.messages.is_empty());
    }
    #[test]
    fn delayed_service_notices_and_attributed_bodies_remain_readable() {
        let (_d, p, c) = fixture();
        let now = 1_800_000_000_000;
        let baseline = read_batch(&p, None, now).unwrap();
        c.execute("ALTER TABLE message ADD COLUMN attributedBody BLOB", [])
            .unwrap();
        c.execute("INSERT INTO message(guid,handle_id,service,date,is_from_me,attributedBody) VALUES('rich',1,'SMS',?1,0,?2)",rusqlite::params![(now+1000-978_307_200_000)*1_000_000,include_bytes!("../../tests/fixtures/sms/attributed-code.bin").as_slice()]).unwrap();
        let batch = read_batch(&p, Some(baseline.watermark), now + 3_600_000).unwrap();
        assert_eq!(batch.messages.len(), 1);
        assert!(batch.messages[0].body.contains("482916"));
    }
    #[test]
    fn completed_poll_rejects_old_sync_but_preserves_sleep_backlog_and_forwarding_latency() {
        let (_d, p, c) = fixture();
        let now = 1_800_000_000_000;
        let first = read_batch(&p, None, now).unwrap();
        let observed = read_batch(&p, Some(first.watermark), now + 3_600_000).unwrap();
        insert(&c, "late-sync", "SMS", now + 1000, 0, Some("old sync"));
        insert(
            &c,
            "during-sleep",
            "SMS",
            now + 3_620_000,
            0,
            Some("account notice"),
        );
        insert(
            &c,
            "forwarding-delay",
            "SMS",
            now + 3_570_000,
            0,
            Some("forwarded service notice"),
        );
        let resumed = read_batch(&p, Some(observed.watermark), now + 7_200_000).unwrap();
        assert_eq!(resumed.messages.len(), 2);
        assert_eq!(resumed.messages[0].guid, "during-sleep");
        assert_eq!(resumed.messages[1].guid, "forwarding-delay");
        assert_eq!(resumed.skipped, 1);
    }
    #[test]
    fn diagnostics_are_metadata_only_and_fail_closed() {
        let (d, p, c) = fixture();
        assert_eq!(inspect(&p)["status"], "readable");
        c.execute("DROP TABLE handle", []).unwrap();
        assert_eq!(inspect(&p)["status"], "unsupported_schema");
        assert_eq!(inspect(&d.path().join("missing"))["status"], "not_found");
        assert!(!d.path().join("missing").exists());
        assert_eq!(timestamp(800_000_000), timestamp(800_000_000_000_000_000));
    }
}

// A capability probe must not replace collection state or retain stale permission.
pub fn merge_probe_status(previous: &Value, mut next: Value) -> Value {
    if next["available"] == true
        && matches!(previous["status"].as_str(), Some("watching" | "needs_ai"))
    {
        next["status"] = previous["status"].clone();
    }
    if let Some(counts) = previous.get("counts") {
        next["counts"] = counts.clone();
    }
    next
}
#[cfg(test)]
mod probe_tests {
    use super::*;
    #[test]
    fn probe_preserves_running_state_and_counts_but_permission_loss_wins() {
        let previous = json!({"available":true,"status":"watching","counts":{"classified":3}});
        let ready = merge_probe_status(&previous, json!({"available":true,"status":"readable"}));
        assert_eq!(ready["status"], "watching");
        assert_eq!(ready["counts"]["classified"], 3);
        let denied = merge_probe_status(
            &previous,
            json!({"available":false,"status":"permission_required"}),
        );
        assert_eq!(denied["status"], "permission_required");
        assert_eq!(denied["available"], false);
        assert_eq!(denied["counts"]["classified"], 3);
    }
}
