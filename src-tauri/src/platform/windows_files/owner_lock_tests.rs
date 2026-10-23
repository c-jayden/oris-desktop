use super::*;
#[test]
#[ignore = "requires real Windows sharing/ACL semantics in an isolated interactive logon"]
fn owner_lock_prevents_a_second_executor_and_directory_or_lock_replacement() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let first = exclusive_lock(&data).unwrap();
    assert!(exclusive_lock(&data).is_err());
    assert!(std::fs::rename(&data, root.path().join("moved")).is_err());
    assert!(std::fs::remove_file(data.join("instance.lock")).is_err());
    drop(first);
    assert!(exclusive_lock(&data).is_ok());
}
