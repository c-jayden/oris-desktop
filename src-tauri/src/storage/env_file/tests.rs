use super::*;
#[test]
fn protected_store_keeps_uncommitted_values_private_and_restores_exact_disk_bytes() {
    let root = tempfile::tempdir().unwrap();
    let store = EnvStore::fixture_protected(root.path());
    store.set("ORIS_TEST", "fixture secret").unwrap();
    let first = std::fs::read(store.data_path()).unwrap();
    assert!(!first.windows(14).any(|value| value == b"fixture secret"));
    assert!(!root.path().join(".env").exists());
    let staged = store
        .stage_change("ORIS_TEST", Some("fixture secret"), Some("uncommitted"))
        .unwrap();
    assert_eq!(store.get("ORIS_TEST").as_deref(), Some("fixture secret"));
    staged.rollback().unwrap();
    assert_eq!(std::fs::read(store.data_path()).unwrap(), first);
    {
        let _staged = store
            .stage_change("ORIS_TEST", Some("fixture secret"), None)
            .unwrap();
    }
    assert_eq!(std::fs::read(store.data_path()).unwrap(), first);
    store
        .stage_change("ORIS_TEST", Some("fixture secret"), None)
        .unwrap()
        .publish();
    assert!(store.get("ORIS_TEST").is_none());
    assert!(!std::fs::read(store.data_path()).unwrap().is_empty());
    std::fs::write(store.data_path(), b"broken ciphertext").unwrap();
    assert!(store.set("ORIS_TEST", "new").is_err());
    assert_eq!(
        std::fs::read(store.data_path()).unwrap(),
        b"broken ciphertext"
    );
}
#[test]
fn staged_values_are_not_visible_until_publish_and_rollback_keeps_the_active_value() {
    let root = tempfile::tempdir().unwrap();
    let store = EnvStore::open(root.path(), BTreeMap::new()).unwrap();
    store.set("ORIS_TEST", "original").unwrap();
    let before = std::fs::read(store.data_path()).unwrap();
    let staged = store
        .stage_change("ORIS_TEST", Some("original"), Some("new $ literal ' key"))
        .unwrap();
    assert_eq!(store.get("ORIS_TEST").as_deref(), Some("original"));
    staged.rollback().unwrap();
    assert_eq!(std::fs::read(store.data_path()).unwrap(), before);
    let staged = store
        .stage_change("ORIS_TEST", Some("original"), Some("new $ literal ' key"))
        .unwrap();
    staged.publish();
    assert_eq!(
        store.get("ORIS_TEST").as_deref(),
        Some("new $ literal ' key")
    );
    assert!(store
        .stage_change("ORIS_TEST", Some("original"), Some("stale"))
        .err()
        .unwrap()
        .starts_with("CONFIGURATION_CONFLICT"));
    EnvStore::fixture_write(root.path(), "ORIS_TEST=external\n");
    assert!(store
        .stage_change("ORIS_TEST", Some("new $ literal ' key"), Some("stale"))
        .err()
        .unwrap()
        .starts_with("CONFIGURATION_FILE_CHANGED"));
    assert_eq!(EnvStore::fixture_text(root.path()), "ORIS_TEST=external\n");
}
#[test]
fn preserves_unrelated_records_and_round_trips_secret_characters() {
    let dir = tempfile::tempdir().unwrap();
    EnvStore::fixture_write(dir.path(), "# keep\nOTHER='two\nlines' # intact\nexport ORIS_TEST=old # managed\nORIS_TEST=duplicate\n");
    let store = EnvStore::open(dir.path(), BTreeMap::new()).unwrap();
    let value = "sp ace ' quote\" \\ $HOME ${OTHER} `literal`\r\nnext\tend";
    store.set("ORIS_TEST", value).unwrap();
    let text = EnvStore::fixture_text(dir.path());
    assert!(text.contains("# keep\nOTHER='two\nlines' # intact\n"));
    assert!(text.contains("# managed"));
    assert_eq!(text.matches("ORIS_TEST=").count(), 1);
    assert_eq!(
        EnvStore::open(dir.path(), BTreeMap::new())
            .unwrap()
            .get("ORIS_TEST")
            .as_deref(),
        Some(value)
    );
}
#[test]
fn process_override_and_existing_file_values_are_never_silently_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let store = EnvStore::open(
        dir.path(),
        BTreeMap::from([("ORIS_KEY".into(), "process".into())]),
    )
    .unwrap();
    assert!(store.set("ORIS_KEY", "file").is_err());
    assert!(!store.data_path().exists());
    store.set("ORIS_LOCAL", "current").unwrap();
    assert!(!store.insert_missing("ORIS_LOCAL", "legacy").unwrap());
    assert_eq!(store.get("ORIS_LOCAL").as_deref(), Some("current"));
    store.set("ORIS_LOCAL", "").unwrap();
    assert!(!store.insert_missing("ORIS_LOCAL", "legacy").unwrap());
}
#[test]
fn malformed_files_fail_without_exposing_or_overwriting_contents() {
    let dir = tempfile::tempdir().unwrap();
    let original = "ORIS_KEY=\"fixture-secret";
    EnvStore::fixture_write(dir.path(), original);
    let err = EnvStore::open(dir.path(), BTreeMap::new()).err().unwrap();
    assert!(!err.contains("fixture-secret"));
    assert_eq!(EnvStore::fixture_text(dir.path()), original);
}
