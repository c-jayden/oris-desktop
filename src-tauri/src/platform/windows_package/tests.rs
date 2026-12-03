use super::*;
fn fixture(development: bool, contract: u32) -> (tempfile::TempDir, std::path::PathBuf, Manifest) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let mut manifest = Manifest {
        schema: 1,
        layout: "windows-user-session-service".into(),
        contract: 1,
        installation_contract: contract,
        identifier: HOST.into(),
        client_identifier: CLIENT.into(),
        version: "0.1.0".into(),
        build_id: "fixture-build".into(),
        development,
        signer_sha256: if development {
            None
        } else {
            Some("a".repeat(64))
        },
        service: "oris-service.exe".into(),
        cli: "oris.exe".into(),
        client: "oris-desktop.exe".into(),
        resources: "resources".into(),
        identity: Identity {
            name: "JaydenH.ORIS".into(),
            publisher: "CN=Fixture only".into(),
            version: "0.1.0.0".into(),
            application_id: "OrisDesktop".into(),
            executable: "oris-service.exe".into(),
        },
        supported_database_schemas: vec![6],
        files: BTreeMap::new(),
    };
    for name in [
        "oris-service.exe",
        "oris.exe",
        "oris-desktop.exe",
        "resources/MODEL_LICENSES.md",
        "resources/models/face_detection_yunet_2023mar.onnx",
        "resources/models/face_recognition_sface_2021dec.onnx",
        "identity/OrisIdentity.msix",
        "opencv_fixture.dll",
    ] {
        put(
            &root,
            &mut manifest,
            name,
            b"synthetic non-runnable fixture",
        );
    }
    for (name, executable, desktop) in [
        ("service", "oris-service.exe", false),
        ("cli", "oris.exe", false),
        ("client", "oris-desktop.exe", true),
    ] {
        let identity = serde_json::json!({"product":"ORIS","role":name,"contract":1,"installation_contract":contract,"standalone":true,"desktop":desktop,"build_id":manifest.build_id,"package_version":manifest.version,"identifier":CLIENT,"frontend_embedded":true});
        let sidecar = Path::new(executable)
            .with_extension("runtime.json")
            .to_string_lossy()
            .to_string();
        let body=serde_json::to_vec(&serde_json::json!({"schema":1,"sha256":manifest.files[executable].sha256,"identity":identity})).unwrap();
        put(&root, &mut manifest, &sidecar, &body);
    }
    save(&root, &manifest);
    if !development {
        fs::write(
            root.join(CATALOG),
            b"not a real signature; injected inventory tests only",
        )
        .unwrap();
    }
    (temp, root, manifest)
}
fn put(root: &Path, manifest: &mut Manifest, name: &str, body: &[u8]) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
    manifest.files.insert(
        name.into(),
        Entry {
            sha256: format!("{:x}", Sha256::digest(body)),
            bytes: body.len() as u64,
        },
    );
}
fn save(root: &Path, manifest: &Manifest) {
    fs::write(root.join(MANIFEST), serde_json::to_vec(manifest).unwrap()).unwrap();
}
// Injection tests inventory/lineage only. It is never used by production
// inspect and is not evidence of Authenticode, certificate or Windows runtime.
fn simulated_trust(_: &Path, _: &Path, _: &File) -> Result<String, String> {
    Ok("a".repeat(64))
}
fn simulated_identity(_: &Path, _: &File, _: &Identity, _: Option<&str>) -> Result<(), String> {
    Ok(())
}
#[test]
fn contract_zero_development_preview_is_never_installable_or_production() {
    let (_temp, root, manifest) = fixture(true, 0);
    manifest.validate(true).unwrap();
    assert!(manifest.validate(false).is_err());
    let value = inspect_with(
        &root,
        true,
        |_, _, _| panic!("Unsigned development should not invoke certificate APIs"),
        simulated_identity,
    )
    .unwrap();
    assert!(!value.release_payload_verified);
    assert!(value.signer_sha256.is_none());
    assert!(inspect(&root, false).is_err());
}
#[test]
fn inventory_and_role_lineage_are_checked_beyond_a_claimed_trust_result() {
    let (_temp, root, mut manifest) = fixture(false, 1);
    let value = inspect_with(&root, false, simulated_trust, simulated_identity).unwrap();
    assert!(value.release_payload_verified);
    assert_eq!(value.manifest.files.len(), 11);
    let sidecar = "oris-service.runtime.json";
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(sidecar)).unwrap()).unwrap();
    value["identity"]["desktop"] = true.into();
    put(
        &root,
        &mut manifest,
        sidecar,
        &serde_json::to_vec(&value).unwrap(),
    );
    save(&root, &manifest);
    assert!(
        inspect_with(&root, false, simulated_trust, simulated_identity)
            .unwrap_err()
            .contains("role/build")
    );
}
#[test]
fn tampered_or_extra_resources_and_a_different_signer_are_rejected() {
    let (_temp, root, _) = fixture(false, 1);
    assert!(inspect_with(
        &root,
        false,
        |_, _, _| Ok("b".repeat(64)),
        simulated_identity
    )
    .is_err());
    let model = root.join("resources/models/face_detection_yunet_2023mar.onnx");
    fs::write(&model, b"tampered").unwrap();
    assert!(inspect_with(&root, false, simulated_trust, simulated_identity).is_err());
    let (_temp, root, _) = fixture(false, 1);
    fs::write(root.join("unexpected.dll"), b"extra").unwrap();
    assert!(
        inspect_with(&root, false, simulated_trust, simulated_identity)
            .unwrap_err()
            .contains("inventory")
    );
}
#[test]
fn windows_path_collisions_escape_and_primary_identity_mismatch_are_rejected() {
    let (_temp, _root, mut manifest) = fixture(true, 0);
    for name in [
        "../escape",
        "C:/absolute",
        "resources/file:stream",
        "resources/CON.txt",
        "resources/COM1.bin",
        "resources/a.",
        "resources/a\\b",
    ] {
        let mut broken = manifest.clone();
        broken.files.insert(
            name.into(),
            Entry {
                sha256: "b".repeat(64),
                bytes: 1,
            },
        );
        assert!(broken.validate(true).is_err(), "{name}");
    }
    manifest.files.insert(
        "Resources/extra.txt".into(),
        Entry {
            sha256: "c".repeat(64),
            bytes: 0,
        },
    );
    assert!(manifest.validate(true).is_err());
    let (_temp, _root, mut manifest) = fixture(true, 0);
    manifest.identity.executable = manifest.client.clone();
    assert!(manifest.validate(true).is_err());
}
#[cfg(unix)]
#[test]
fn symlink_and_hardlink_packages_are_rejected_before_trust() {
    let (temp, root, _) = fixture(false, 1);
    let alias = temp.path().join("alias");
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    assert!(inspect_with(
        &alias,
        false,
        |_, _, _| panic!("Alias reached trust"),
        simulated_identity
    )
    .is_err());
    fs::remove_file(alias).unwrap();
    let model = root.join("resources/models/face_detection_yunet_2023mar.onnx");
    let link = root.join("another-link");
    fs::hard_link(model, link).unwrap();
    assert!(inspect_with(
        &root,
        false,
        |_, _, _| panic!("Hard link reached trust"),
        simulated_identity
    )
    .is_err());
}
#[test]
fn changes_during_inspection_cannot_be_returned_as_a_verified_package() {
    let (_temp, root, _) = fixture(false, 1);
    let calls = std::cell::Cell::new(0);
    let result = inspect_with(
        &root,
        false,
        |_, _, _| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                fs::write(root.join("late-file.dll"), b"appeared").unwrap();
            }
            Ok("a".repeat(64))
        },
        simulated_identity,
    );
    assert!(result.is_err());
}
