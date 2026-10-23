use super::*;
#[test]
fn old_login_items_require_the_exact_gui_path_and_shape() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().canonicalize().unwrap();
    let directory = home.join("Library/LaunchAgents");
    fs::create_dir_all(&directory).unwrap();
    let target = home.join("ORIS.app");
    let path = directory.join("ORIS.plist");
    let value = plist::Value::Dictionary(
        [
            ("Label".to_owned(), plist::Value::String("ORIS".into())),
            ("RunAtLoad".to_owned(), plist::Value::Boolean(true)),
            (
                "ProgramArguments".to_owned(),
                plist::Value::Array(vec![plist::Value::String(
                    target
                        .join("Contents/MacOS/oris-desktop")
                        .to_string_lossy()
                        .into_owned(),
                )]),
            ),
        ]
        .into_iter()
        .collect(),
    );
    value.to_file_xml(&path).unwrap();
    assert!(legacy_agent(&home, &target).unwrap().is_some());
    assert!(legacy_agent(&home, &home.join("Other.app")).is_err());
    let mut changed = value;
    changed
        .as_dictionary_mut()
        .unwrap()
        .insert("KeepAlive".to_owned(), plist::Value::Boolean(true));
    changed.to_file_xml(&path).unwrap();
    assert!(legacy_agent(&home, &target).is_err());
    assert!(path.exists());
}
#[test]
fn publication_is_exclusive_and_never_replaces_an_unrelated_target() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("target");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(target.join("keep"), b"fixture").unwrap();
    assert!(rename(&source, &target).is_err());
    assert_eq!(fs::read(target.join("keep")).unwrap(), b"fixture");
}
