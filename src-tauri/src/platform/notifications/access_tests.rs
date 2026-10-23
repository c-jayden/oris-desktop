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
