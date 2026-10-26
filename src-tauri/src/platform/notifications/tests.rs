// Synthetic SQLite rows and archived payloads exercise notification decoding and deduplication.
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
        sender: None,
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

#[test]
fn collection_warning_does_not_discard_captured_banners() {
    let batch = NotificationBatch {
        items: vec![fixture_item("ax-test", 1_000)],
        diagnostics: CollectionDiagnostics {
            database_error: Some("snapshot failed".into()),
            banner_items: 1,
            ..Default::default()
        },
    };
    assert!(batch.warning().unwrap().contains("snapshot failed"));
    assert_eq!(batch.items.len(), 1);
}

#[test]
fn disk_snapshot_reports_decode_failures_without_message_content() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE app(app_id INTEGER, identifier TEXT); CREATE TABLE record(uuid TEXT, app_id INTEGER, delivered_date REAL, data BLOB); INSERT INTO app VALUES(1, 'com.example.chat'); INSERT INTO record VALUES('broken', 1, 800000000.0, X'00');").unwrap();
    connection
        .execute(
            "INSERT INTO record VALUES('valid', 1, 800000001.0, ?1)",
            [fixture_payload()],
        )
        .unwrap();
    let mut diagnostics = CollectionDiagnostics::default();
    let items = read_database(&path, 0, &mut diagnostics).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(diagnostics.records_scanned, 2);
    assert_eq!(diagnostics.invalid_payloads, 1);
    let report = serde_json::to_string(&diagnostics).unwrap();
    assert!(!report.contains("Build finished"));
    assert!(!report.contains("Ready for review"));
}

#[cfg(target_os = "macos")]
#[test]
fn mixed_case_macos_origins_pair_without_changing_receipt_identity() {
    let mut dedupe = NotificationDedupe::default();
    let mut database = fixture_item("db-com.tencent.xinwechat-stable", 1_000);
    database.source = "com.tencent.xinwechat".into();
    let mut banner = fixture_item("ax-new", 1_100);
    banner.source = "com.tencent.xinWeChat".into();
    let now = Instant::now();
    let items = dedupe.collect(vec![database.clone(), banner.clone()], now);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, database.id);
    assert_eq!(items[0].source, "com.tencent.xinwechat");
    assert_eq!(dedupe.collect(vec![banner], now)[0].id, database.id);
}
