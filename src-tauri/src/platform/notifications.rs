// Read macOS notifications and combine the database and visible-banner results.
use plist::Value as Plist;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedNotification {
    pub id: String,
    pub source: String,
    pub title: String,
    pub body: String,
    pub timestamp: i64,
}

// Try known macOS storage locations; the location can change between OS versions.
fn candidates() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME") else {
        return vec![];
    };
    let home = PathBuf::from(home);
    let mut paths = vec![
        home.join("Library/Group Containers/group.com.apple.usernoted/db2/db"),
        home.join("Library/Group Containers/group.com.apple.usernoted/db/db"),
        home.join("Library/Containers/com.apple.notificationcenterui/Data/Library/Application Support/NotificationCenter/db2/db"),
    ];
    #[cfg(target_os = "macos")]
    if let Ok(output) = std::process::Command::new("/usr/bin/getconf")
        .arg("DARWIN_USER_DIR")
        .output()
    {
        if output.status.success() {
            let root = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if root.starts_with("/var/folders/") || root.starts_with("/private/var/folders/") {
                paths.push(PathBuf::from(&root).join("com.apple.notificationcenter/db2/db"));
                paths.push(PathBuf::from(root).join("com.apple.notificationcenter/db/db"));
            }
        }
    }
    paths
}

fn open_readonly(path: &Path) -> Result<Connection, String> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| error.to_string())?;
    connection
        .busy_timeout(Duration::from_millis(350))
        .map_err(|error| error.to_string())?;
    connection
        .execute_batch("PRAGMA query_only = ON;")
        .map_err(|error| error.to_string())?;
    Ok(connection)
}

// Report what this Mac can read, including unsupported or unavailable cases.
pub fn access_status() -> Value {
    cached_access(Duration::from_secs(15))
}
pub fn refresh_access_status() -> Value {
    cached_access(Duration::from_secs(2))
}
fn cached_access(age: Duration) -> Value {
    static CACHE: OnceLock<Mutex<Option<(Instant, Value)>>> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some((at, status)) = &*cache {
        if at.elapsed() < age {
            return status.clone();
        }
    }
    let status = probe_access_status();
    *cache = Some((Instant::now(), status.clone()));
    status
}
fn probe_access_status() -> Value {
    #[cfg(target_os = "windows")]
    {
        return super::windows_notifications::access_status();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let accessibility = crate::platform::native::snapshot()
            .get("accessibility")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        inspect_paths(&candidates(), accessibility)
    }
}

fn inspect_paths(paths: &[PathBuf], accessibility: bool) -> Value {
    let mut denied = false;
    let mut readable = false;
    let mut unsupported = false;
    let mut failed = false;
    for path in paths {
        // Probe file access, then schema metadata only; do not query notification bodies.
        match std::fs::File::open(path) {
            Ok(_) => {
                readable = true;
                match open_readonly(path).and_then(|connection| {
                    let fields = columns(&connection, "record")?;
                    Ok(fields.contains("data")
                        && ["delivered_date", "presented_date", "date"]
                            .iter()
                            .any(|key| fields.contains(*key)))
                }) {
                    Ok(true) => return diagnostic("readable", accessibility, true),
                    Ok(false) => unsupported = true,
                    Err(_) => failed = true,
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => denied = true,
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => failed = true,
            _ => {}
        }
    }
    let reason = if unsupported {
        "unsupported_schema"
    } else if failed || readable {
        "read_error"
    } else if denied {
        "permission_required"
    } else {
        "not_found"
    };
    diagnostic(reason, accessibility, readable)
}

fn diagnostic(reason: &str, accessibility: bool, readable: bool) -> Value {
    let database = reason == "readable";
    let message = match reason {
        "readable" => "通知存储可读取；只有开启采集后才接收所选应用的通知，不保证覆盖所有通知。",
        "permission_required" => "系统拒绝访问通知历史文件。请检查 ORIS 的完全磁盘访问授权并重新检测；这不是发送通知权限。若系统提示需要退出，请自行退出并重新打开。",
        "unsupported_schema" => "通知文件可访问，但系统存储格式尚不受支持；这不是权限拒绝。",
        "read_error" => "通知存储检查失败，可能是文件占用或读取异常，请稍后重新检测；目前无法判断权限状态。",
        _ => "未找到受支持位置的通知数据库，可能与系统版本或尚未生成通知历史有关；不能据此判断缺少权限。",
    };
    json!({"available":database || accessibility,"status":if database {"available"} else if accessibility {"banner_only"} else {reason},"database_status":reason,
        "database":database,"accessibility":accessibility,"full_disk_access":readable,"apps":[],"message":message,"detail":message})
}

pub fn collect_since(timestamp_ms: i64) -> Result<Vec<CapturedNotification>, String> {
    #[cfg(target_os = "windows")]
    {
        return super::windows_notifications::collect_since(timestamp_ms);
    }
    #[cfg(not(target_os = "windows"))]
    {
        crate::platform::native::set_notifications_enabled(true);
        let mut output = Vec::new();
        let mut database_errors = Vec::new();
        let mut database_read = false;
        for path in candidates() {
            if !path.exists() {
                continue;
            }
            match read_database(&path, timestamp_ms) {
                Ok(items) => {
                    output.extend(items);
                    database_read = true;
                    break;
                }
                Err(error) => database_errors.push(error),
            }
        }
        #[cfg(target_os = "macos")]
        unsafe {
            if let Ok(value) = crate::platform::native::ffi::take_json(
                crate::platform::native::ffi::oris_notifications_drain(),
            ) {
                if let Ok(items) = serde_json::from_value::<Vec<CapturedNotification>>(value) {
                    output.extend(
                        items
                            .into_iter()
                            .filter(|item| item.timestamp > timestamp_ms),
                    );
                }
            }
        }
        let accessibility = crate::platform::native::snapshot()
            .get("accessibility")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !database_read && !accessibility && output.is_empty() {
            return Err(database_errors.first().cloned().unwrap_or_else(|| {
                "通知历史暂不可读取，请重新检测。系统权限、存储路径和格式都可能影响读取。".into()
            }));
        }
        output.sort_by_key(|item| item.timestamp);
        Ok(deduplicate(output))
    }
}

fn columns(connection: &Connection, table: &str) -> Result<HashSet<String>, String> {
    // Table names are hard-coded by this module, never notification content.
    let mut statement = connection
        .prepare(&format!("PRAGMA table_info(\"{table}\")"))
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<HashSet<_>, _>>()
        .map_err(|e| e.to_string())
}

// Use a consistent snapshot so a live system write does not mix old and new data.
fn read_database(path: &Path, since: i64) -> Result<Vec<CapturedNotification>, String> {
    let external = open_readonly(path)?;
    let page_size: i64 = external
        .query_row("PRAGMA page_size", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    let mut snapshot = Connection::open_in_memory().map_err(|e| e.to_string())?;
    {
        // SQLite's backup API provides a consistent view including committed WAL
        // records. The external database is never copied or opened for writing.
        let backup =
            rusqlite::backup::Backup::new(&external, &mut snapshot).map_err(|e| e.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let step = backup.step(256).map_err(|e| e.to_string())?;
            if i64::from(backup.progress().pagecount).saturating_mul(page_size) > 256 * 1024 * 1024
            {
                return Err("Notification database exceeds the bounded in-memory snapshot size; visible banners remain available".into());
            }
            if matches!(step, rusqlite::backup::StepResult::Done) {
                break;
            }
            if Instant::now() >= deadline {
                return Err(
                    "Notification database snapshot timed out; it will be retried on the next poll"
                        .into(),
                );
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    snapshot
        .execute_batch("PRAGMA temp_store = MEMORY; PRAGMA query_only = ON;")
        .map_err(|e| e.to_string())?;
    read_snapshot(&snapshot, since)
}

// Check the available columns before reading a supported notification layout.
fn read_snapshot(connection: &Connection, since: i64) -> Result<Vec<CapturedNotification>, String> {
    let record = columns(connection, "record")?;
    if !record.contains("data") {
        return Err(
            "Unsupported macOS notification database schema (record.data is missing)".into(),
        );
    }
    let timestamp_column = ["delivered_date", "presented_date", "date"]
        .into_iter()
        .find(|field| record.contains(*field))
        .ok_or("Unsupported notification database: no delivery timestamp")?;
    let identifier = if record.contains("uuid") {
        "CASE WHEN uuid IS NULL OR length(uuid) = 0 THEN rowid ELSE uuid END"
    } else {
        "rowid"
    };
    let app_id = if record.contains("app_id") {
        "app_id"
    } else {
        "NULL"
    };
    let mut applications = HashMap::new();
    let app = columns(connection, "app")?;
    if app.contains("app_id") && app.contains("identifier") {
        let mut statement = connection
            .prepare("SELECT app_id, identifier FROM app")
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (id, bundle) = row.map_err(|e| e.to_string())?;
            applications.insert(id, bundle);
        }
    }
    // Normalize the supported timestamp encodings before filtering and ordering.
    // Keyset pagination starts with the earliest eligible delivery, so a large
    // backlog or more than one page in the same millisecond cannot be skipped.
    let normalized_timestamp = format!("CASE
        WHEN typeof({timestamp_column}) NOT IN ('integer', 'real') OR {timestamp_column} <= 0 THEN 0
        WHEN {timestamp_column} > 100000000000 THEN CAST({timestamp_column} AS INTEGER)
        WHEN {timestamp_column} < 1400000000 THEN CAST(({timestamp_column} + 978307200.0) * 1000.0 AS INTEGER)
        ELSE CAST({timestamp_column} * 1000.0 AS INTEGER) END");
    let sql = format!("WITH deliveries AS (
        SELECT rowid AS cursor_rowid, {identifier} AS notification_id, {app_id} AS source_app_id,
            {timestamp_column} AS raw_timestamp, {normalized_timestamp} AS timestamp_ms, data
        FROM record WHERE data IS NOT NULL
    )
    SELECT notification_id, source_app_id, raw_timestamp, data, cursor_rowid, timestamp_ms
    FROM deliveries
    WHERE timestamp_ms > ?1 AND (?2 IS NULL OR timestamp_ms > ?2 OR (timestamp_ms = ?2 AND cursor_rowid > ?3))
    ORDER BY timestamp_ms ASC, cursor_rowid ASC LIMIT ?4");
    let mut statement = connection.prepare(&sql).map_err(|e| e.to_string())?;
    let mut output = Vec::new();
    let mut cursor_timestamp: Option<i64> = None;
    let mut cursor_rowid = 0_i64;
    const PAGE_SIZE: i64 = 500;
    loop {
        let mut page_count = 0;
        let mut rows = statement
            .query(rusqlite::params![
                since,
                cursor_timestamp,
                cursor_rowid,
                PAGE_SIZE
            ])
            .map_err(|e| e.to_string())?;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            page_count += 1;
            // Advance past malformed/empty payloads too; they must not stall paging.
            cursor_rowid = row.get(4).map_err(|e| e.to_string())?;
            cursor_timestamp = Some(row.get(5).map_err(|e| e.to_string())?);
            let raw_time = row.get::<_, f64>(2).unwrap_or(0.0);
            let timestamp = notification_timestamp(raw_time);
            if timestamp <= since || timestamp <= 0 {
                continue;
            }
            let Ok(bytes) = row.get::<_, Vec<u8>>(3) else {
                continue;
            };
            if bytes.len() > 2 * 1024 * 1024 {
                continue;
            }
            let Ok(plist) = Plist::from_reader(Cursor::new(&bytes)) else {
                continue;
            };
            let expanded = expand_archive(&plist);
            let title = find_text(&expanded, &["titl", "title"], 0).unwrap_or_default();
            let subtitle = find_text(&expanded, &["subt", "subtitle"], 0).unwrap_or_default();
            let body = find_text(&expanded, &["body", "message"], 0).unwrap_or_default();
            let body = [subtitle, body]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            if title.is_empty() && body.is_empty() {
                continue;
            }
            let source = row
                .get::<_, i64>(1)
                .ok()
                .and_then(|id| applications.get(&id).cloned())
                .or_else(|| {
                    find_text(
                        &expanded,
                        &["app", "bundleIdentifier", "bundleID", "sectionID"],
                        0,
                    )
                })
                .unwrap_or_else(|| "unknown".into());
            let id = match row.get_ref(0).map_err(|e| e.to_string())? {
                rusqlite::types::ValueRef::Blob(bytes) => {
                    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
                }
                rusqlite::types::ValueRef::Text(bytes) => {
                    String::from_utf8_lossy(bytes).into_owned()
                }
                rusqlite::types::ValueRef::Integer(number) => number.to_string(),
                _ => cursor_rowid.to_string(),
            };
            output.push(CapturedNotification {
                id: format!("db-{source}-{id}"),
                source,
                title: title.chars().take(2048).collect(),
                body: body.chars().take(16384).collect(),
                timestamp,
            });
        }
        if page_count < PAGE_SIZE {
            break;
        }
    }
    Ok(output)
}

fn notification_timestamp(value: f64) -> i64 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    if value > 100_000_000_000.0 {
        return value as i64;
    }
    // Notification Center historically uses NSDate's 2001 epoch; newer schemas
    // may store Unix seconds. Current Unix seconds are unambiguously larger.
    ((if value < 1_400_000_000.0 {
        value + 978_307_200.0
    } else {
        value
    }) * 1000.0) as i64
}

// Follow references inside Apple archived data to find the actual notification values.
fn expand_archive(value: &Plist) -> Plist {
    let Some(dict) = value.as_dictionary() else {
        return value.clone();
    };
    let Some(objects) = dict.get("$objects").and_then(Plist::as_array) else {
        return value.clone();
    };
    let root = dict
        .get("$top")
        .and_then(Plist::as_dictionary)
        .and_then(|top| top.get("root").or_else(|| top.values().next()));
    fn resolve(value: &Plist, objects: &[Plist], depth: usize) -> Plist {
        if depth > 24 {
            return Plist::String(String::new());
        }
        match value {
            Plist::Uid(uid) => objects
                .get(uid.get() as usize)
                .map(|v| resolve(v, objects, depth + 1))
                .unwrap_or_else(|| Plist::String(String::new())),
            Plist::Array(values) => Plist::Array(
                values
                    .iter()
                    .take(256)
                    .map(|v| resolve(v, objects, depth + 1))
                    .collect(),
            ),
            Plist::Dictionary(dict) => {
                if let (Some(keys), Some(values)) = (
                    dict.get("NS.keys").and_then(Plist::as_array),
                    dict.get("NS.objects").and_then(Plist::as_array),
                ) {
                    let mut mapped = plist::Dictionary::new();
                    for (key, value) in keys.iter().zip(values).take(256) {
                        if let Plist::String(key) = resolve(key, objects, depth + 1) {
                            mapped.insert(key, resolve(value, objects, depth + 1));
                        }
                    }
                    return Plist::Dictionary(mapped);
                }
                let mapped = dict
                    .iter()
                    .filter(|(k, _)| *k != "$class")
                    .take(256)
                    .map(|(k, v)| (k.clone(), resolve(v, objects, depth + 1)))
                    .collect();
                Plist::Dictionary(mapped)
            }
            _ => value.clone(),
        }
    }
    root.map(|root| resolve(root, objects, 0))
        .unwrap_or_else(|| value.clone())
}

fn find_text(value: &Plist, keys: &[&str], depth: usize) -> Option<String> {
    if depth > 12 {
        return None;
    }
    match value {
        Plist::Dictionary(dict) => {
            for key in keys {
                if let Some(text) = dict.get(key).and_then(Plist::as_string) {
                    return Some(text.to_owned());
                }
            }
            dict.values()
                .find_map(|child| find_text(child, keys, depth + 1))
        }
        Plist::Array(items) => items
            .iter()
            .find_map(|child| find_text(child, keys, depth + 1)),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureChannel {
    Database,
    Accessibility,
    Other,
}

fn channel(id: &str) -> CaptureChannel {
    if id.starts_with("db-") {
        CaptureChannel::Database
    } else if id.starts_with("ax-") {
        CaptureChannel::Accessibility
    } else {
        CaptureChannel::Other
    }
}

#[derive(PartialEq, Eq)]
struct NotificationContent {
    source: String,
    title: String,
    body: String,
}

struct RecentDelivery {
    original_id: String,
    canonical_id: String,
    channel: CaptureChannel,
    content: NotificationContent,
    timestamp: i64,
    observed: Instant,
    paired: bool,
}

#[derive(Default)]
struct NotificationDedupe {
    recent: VecDeque<RecentDelivery>,
}

impl NotificationDedupe {
    fn collect(
        &mut self,
        mut items: Vec<CapturedNotification>,
        now: Instant,
    ) -> Vec<CapturedNotification> {
        const PAIR_WINDOW_MS: u64 = 3_000;
        const RECENT_LIMIT: usize = 2_048;
        const RECENT_TTL: Duration = Duration::from_secs(120);
        self.recent
            .retain(|entry| now.saturating_duration_since(entry.observed) <= RECENT_TTL);
        // Prefer the stable database identifier when both channels are in this
        // batch, regardless of which channel reported the earlier wall-clock time.
        items.sort_by_key(|item| {
            (
                match channel(&item.id) {
                    CaptureChannel::Database => 0,
                    CaptureChannel::Accessibility => 1,
                    CaptureChannel::Other => 2,
                },
                item.timestamp,
            )
        });
        let mut input_ids = HashSet::new();
        let mut output_ids = HashSet::new();
        let mut output = Vec::new();
        for mut item in items {
            let original_id = item.id.clone();
            if !input_ids.insert(original_id.clone()) {
                continue;
            }
            let capture_channel = channel(&original_id);
            if capture_channel == CaptureChannel::Accessibility
                && (item.source.is_empty()
                    || item.source == "unknown"
                    || item.source == "com.apple.notificationcenterui")
            {
                // The AX bridge uses Notification Center as its observer target,
                // which is not evidence of the banner's originating bundle ID.
                item.source = "unknown:accessibility".into();
            }
            if let Some(existing) = self
                .recent
                .iter()
                .find(|entry| entry.original_id == original_id)
            {
                item.id = existing.canonical_id.clone();
            } else {
                let content = NotificationContent {
                    source: item.source.clone(),
                    title: item.title.clone(),
                    body: item.body.clone(),
                };
                let known_source = !item.source.starts_with("unknown") && item.source.contains('.');
                let opposite = match capture_channel {
                    CaptureChannel::Database => Some(CaptureChannel::Accessibility),
                    CaptureChannel::Accessibility => Some(CaptureChannel::Database),
                    CaptureChannel::Other => None,
                };
                let counterpart = if known_source {
                    self.recent
                        .iter()
                        .enumerate()
                        .filter(|(_, entry)| {
                            !entry.paired
                                && Some(entry.channel) == opposite
                                && entry.content == content
                                && entry.timestamp.abs_diff(item.timestamp) <= PAIR_WINDOW_MS
                        })
                        .min_by_key(|(_, entry)| entry.timestamp.abs_diff(item.timestamp))
                        .map(|(index, _)| index)
                } else {
                    None
                };
                if let Some(index) = counterpart {
                    let entry = &mut self.recent[index];
                    entry.paired = true;
                    item.id = entry.canonical_id.clone();
                }
                if self.recent.len() == RECENT_LIMIT {
                    self.recent.pop_front();
                }
                self.recent.push_back(RecentDelivery {
                    original_id,
                    canonical_id: item.id.clone(),
                    channel: capture_channel,
                    content,
                    timestamp: item.timestamp,
                    observed: now,
                    paired: counterpart.is_some(),
                });
            }
            // Across polls return the canonical ID again so the caller's durable
            // receipt can retry a failed ingestion. The volatile cache never
            // suppresses a distinct DB ID because its text resembles another DB.
            if output_ids.insert(item.id.clone()) {
                output.push(item);
            }
        }
        output.sort_by_key(|item| item.timestamp);
        output
    }
}

// Combine repeated observations from the database and visible notifications.
fn deduplicate(items: Vec<CapturedNotification>) -> Vec<CapturedNotification> {
    static DEDUPE: OnceLock<Mutex<NotificationDedupe>> = OnceLock::new();
    DEDUPE
        .get_or_init(|| Mutex::new(NotificationDedupe::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .collect(items, Instant::now())
}

#[cfg(test)]
mod access_tests {
    use super::*;
    #[test]
    fn access_probe_distinguishes_missing_invalid_and_supported_storage() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("db");
        assert_eq!(
            inspect_paths(std::slice::from_ref(&path), false)["database_status"],
            "not_found"
        );
        std::fs::write(&path, b"not sqlite").unwrap();
        assert_eq!(
            inspect_paths(std::slice::from_ref(&path), false)["database_status"],
            "read_error"
        );
        std::fs::remove_file(&path).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE other (value TEXT);")
            .unwrap();
        assert_eq!(
            inspect_paths(std::slice::from_ref(&path), false)["database_status"],
            "unsupported_schema"
        );
        db.execute_batch("CREATE TABLE record (data BLOB, delivered_date REAL);")
            .unwrap();
        assert_eq!(inspect_paths(&[path], false)["database_status"], "readable");
        let denied = diagnostic("permission_required", true, false);
        assert_eq!(denied["status"], "banner_only");
        assert_eq!(denied["database_status"], "permission_required");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_connection() -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection.execute_batch("CREATE TABLE app(app_id INTEGER, identifier TEXT); CREATE TABLE record(uuid TEXT, app_id INTEGER, delivered_date REAL, data BLOB); INSERT INTO app VALUES(1, 'com.example.chat');").unwrap();
        connection
    }

    fn fixture_payload() -> Vec<u8> {
        let mut req = plist::Dictionary::new();
        req.insert("titl".into(), Plist::String("Build finished".into()));
        req.insert("body".into(), Plist::String("Ready for review".into()));
        let mut root = plist::Dictionary::new();
        root.insert("req".into(), Plist::Dictionary(req));
        let mut data = Vec::new();
        Plist::Dictionary(root).to_writer_binary(&mut data).unwrap();
        data
    }

    fn fixture_item(id: &str, timestamp: i64) -> CapturedNotification {
        CapturedNotification {
            id: id.into(),
            source: "com.example.chat".into(),
            title: "Hello".into(),
            body: "World".into(),
            timestamp,
        }
    }

    #[test]
    fn apple_and_unix_timestamps_agree() {
        assert_eq!(notification_timestamp(800_000_000.0), 1_778_307_200_000);
        assert_eq!(notification_timestamp(1_778_307_200.0), 1_778_307_200_000);
        assert_eq!(notification_timestamp(f64::NAN), 0);
    }
    #[test]
    fn reads_binary_plist_from_fixture_only() {
        let connection = fixture_connection();
        connection
            .execute(
                "INSERT INTO record VALUES(?1, 1, 800000000.0, ?2)",
                rusqlite::params!["fixture", fixture_payload()],
            )
            .unwrap();
        let items = read_snapshot(&connection, 0).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source, "com.example.chat");
        assert_eq!(items[0].title, "Build finished");
        assert!(read_snapshot(&connection, i64::MAX).unwrap().is_empty());
    }
    #[test]
    fn drains_backlog_across_pages_including_same_millisecond_deliveries() {
        let connection = fixture_connection();
        let payload = fixture_payload();
        connection
            .execute(
                "INSERT INTO record VALUES('old', 1, 799999999.0, ?1)",
                rusqlite::params![&payload],
            )
            .unwrap();
        for index in 0..1_205 {
            connection
                .execute(
                    "INSERT INTO record VALUES(?1, 1, 800000000.0, ?2)",
                    rusqlite::params![format!("delivery-{index}"), &payload],
                )
                .unwrap();
        }
        connection
            .execute(
                "INSERT INTO record VALUES('newest', 1, 1778307201.0, ?1)",
                rusqlite::params![&payload],
            )
            .unwrap();
        let baseline = notification_timestamp(800_000_000.0);
        let items = read_snapshot(&connection, baseline - 1).unwrap();
        assert_eq!(items.len(), 1_206);
        assert!(items[0].id.ends_with("delivery-0"));
        assert!(items[1_204].id.ends_with("delivery-1204"));
        assert!(items[1_205].id.ends_with("newest"));
        assert!(items
            .windows(2)
            .all(|pair| pair[0].timestamp <= pair[1].timestamp));
        assert_eq!(read_snapshot(&connection, baseline).unwrap().len(), 1);
    }

    #[test]
    fn orders_mixed_timestamp_encodings_before_paging() {
        let connection = fixture_connection();
        let payload = fixture_payload();
        for (id, time) in [
            ("latest-ms", 1_778_307_202_000.0),
            ("earliest-apple", 800_000_000.0),
            ("middle-unix", 1_778_307_201.0),
        ] {
            connection
                .execute(
                    "INSERT INTO record VALUES(?1, 1, ?2, ?3)",
                    rusqlite::params![id, time, &payload],
                )
                .unwrap();
        }
        let items = read_snapshot(&connection, 1_778_307_199_999).unwrap();
        assert_eq!(
            items.iter().map(|item| item.timestamp).collect::<Vec<_>>(),
            vec![1_778_307_200_000, 1_778_307_201_000, 1_778_307_202_000]
        );
    }

    #[test]
    fn malformed_pages_do_not_hide_later_valid_records() {
        let connection = fixture_connection();
        for index in 0..501 {
            connection
                .execute(
                    "INSERT INTO record VALUES(?1, 1, 800000000.0, X'00')",
                    [format!("invalid-{index}")],
                )
                .unwrap();
        }
        connection
            .execute(
                "INSERT INTO record VALUES('valid', 1, 800000001.0, ?1)",
                rusqlite::params![fixture_payload()],
            )
            .unwrap();
        let items = read_snapshot(&connection, 0).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].id.ends_with("valid"));
    }

    #[test]
    fn missing_uuids_use_distinct_stable_row_ids() {
        let connection = fixture_connection();
        for _ in 0..2 {
            connection
                .execute(
                    "INSERT INTO record VALUES(NULL, 1, 800000000.0, ?1)",
                    rusqlite::params![fixture_payload()],
                )
                .unwrap();
        }
        let items = read_snapshot(&connection, 0).unwrap();
        assert_eq!(items.len(), 2);
        assert_ne!(items[0].id, items[1].id);
    }

    #[test]
    fn retains_real_repeated_database_messages_with_identical_content() {
        let mut dedupe = NotificationDedupe::default();
        let items = dedupe.collect(
            vec![
                fixture_item("db-first", 1_000),
                fixture_item("db-second", 1_000),
            ],
            Instant::now(),
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "db-first");
        assert_eq!(items[1].id, "db-second");
    }

    #[test]
    fn one_banner_pairs_with_only_one_database_delivery() {
        let mut dedupe = NotificationDedupe::default();
        let items = dedupe.collect(
            vec![
                fixture_item("ax-visible", 2_000),
                fixture_item("db-first", 1_000),
                fixture_item("db-second", 2_000),
            ],
            Instant::now(),
        );
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|item| item.id == "db-first"));
        assert!(items.iter().any(|item| item.id == "db-second"));
    }

    #[test]
    fn cross_poll_pairing_reuses_receipt_id_without_suppressing_distinct_database_ids() {
        let mut dedupe = NotificationDedupe::default();
        let now = Instant::now();
        let first = dedupe.collect(vec![fixture_item("ax-first", 1_000)], now);
        let next = dedupe.collect(
            vec![
                fixture_item("db-first", 1_000),
                fixture_item("db-second", 1_000),
            ],
            now + Duration::from_secs(1),
        );
        assert_eq!(first[0].id, "ax-first");
        assert_eq!(next.len(), 2);
        assert!(next.iter().any(|item| item.id == "ax-first"));
        assert!(next.iter().any(|item| item.id == "db-second"));
        let retry = dedupe.collect(
            vec![fixture_item("db-first", 1_000)],
            now + Duration::from_secs(2),
        );
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0].id, "ax-first");
    }

    #[test]
    fn unknown_banner_source_is_explicit_and_never_used_for_pairing() {
        let mut dedupe = NotificationDedupe::default();
        let mut banner = fixture_item("ax-unknown", 1_000);
        banner.source = "com.apple.notificationcenterui".into();
        let items = dedupe.collect(
            vec![banner, fixture_item("db-known", 1_000)],
            Instant::now(),
        );
        assert_eq!(items.len(), 2);
        assert_eq!(
            items
                .iter()
                .find(|item| item.id == "ax-unknown")
                .unwrap()
                .source,
            "unknown:accessibility"
        );
    }

    #[test]
    fn duplicate_ids_collapse_but_same_channel_banners_remain_distinct() {
        let mut dedupe = NotificationDedupe::default();
        let items = dedupe.collect(
            vec![
                fixture_item("ax-first", 1_000),
                fixture_item("ax-first", 1_000),
                fixture_item("ax-second", 1_000),
            ],
            Instant::now(),
        );
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn old_pairing_hints_expire() {
        let mut dedupe = NotificationDedupe::default();
        let now = Instant::now();
        dedupe.collect(vec![fixture_item("ax-old", 1_000)], now);
        let items = dedupe.collect(
            vec![fixture_item("db-late", 1_000)],
            now + Duration::from_secs(121),
        );
        assert_eq!(items[0].id, "db-late");
    }
}
