use super::*;
#[test]
fn only_normalized_local_drive_paths_are_accepted() {
    for valid in [r"C:\fixture\file", r"\\?\C:\fixture\file"] {
        assert!(validate(Path::new(valid)).is_ok());
    }
    for invalid in [
        r"\\server\share\file",
        r"C:\fixture\..\file",
        r"C:\fixture\file:stream",
        r"C:\fixture\NUL",
        r"C:\fixture\COM1.txt",
        r"C:\fixture\file.",
        r"C:relative",
    ] {
        assert!(validate(Path::new(invalid)).is_err(), "{invalid}");
    }
}
#[test]
#[ignore = "requires real interactive Windows NTFS ACL/rename execution"]
fn private_files_reject_stale_replacement_and_reparse_points() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("private");
    directory(&dir).unwrap();
    let path = dir.join("value");
    write(&path, b"first", None).unwrap();
    assert!(write(&path, b"second", None).is_err());
    assert!(write(&path, b"second", Some(b"stale")).is_err());
    assert_eq!(read(&path, 10).unwrap().unwrap(), b"first");
    write(&path, b"second", Some(b"first")).unwrap();
    assert_eq!(read(&path, 10).unwrap().unwrap(), b"second");
    assert!(remove(&path, b"first").is_err());
    remove(&path, b"second").unwrap();
    assert!(read(&path, 10).unwrap().is_none());
    let target = dir.join("target");
    write(&target, b"keep", None).unwrap();
    let link = dir.join("link");
    if std::os::windows::fs::symlink_file(&target, &link).is_ok() {
        assert!(read(&link, 10).is_err());
        assert!(write(&link, b"bad", Some(b"keep")).is_err());
        assert_eq!(read(&target, 10).unwrap().unwrap(), b"keep");
    }
}
