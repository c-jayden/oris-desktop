use super::*;
pub(super) fn fixture() -> Binding {
    Binding {
        schema: 1,
        installation_id: uuid::Uuid::new_v4().to_string(),
        phase: "changing".into(),
        user_sid: "S-1-5-21-123".into(),
        data_dir: PathBuf::from(if cfg!(windows) {
            r"C:\fixture\data"
        } else {
            "/fixture/data"
        }),
        package: PathBuf::from(if cfg!(windows) {
            r"C:\fixture\package"
        } else {
            "/fixture/package"
        }),
        database_id: uuid::Uuid::new_v4().to_string(),
        build_id: "fixture".into(),
        version: "0.1.0".into(),
        manifest_sha256: "a".repeat(64),
        catalog_sha256: String::new(),
        signer_sha256: None,
        development: true,
        supervised: true,
        workers: false,
    }
}
#[test]
fn binding_scope_and_production_policy_cannot_be_claimed_by_flags() {
    let mut binding = fixture();
    binding.metadata().unwrap();
    let name = binding.task_name();
    binding.installation_id = uuid::Uuid::new_v4().to_string();
    assert_ne!(name, binding.task_name());
    binding.development = false;
    assert!(binding.metadata().is_err());
    binding.signer_sha256 = Some("b".repeat(64));
    binding.catalog_sha256 = "c".repeat(64);
    binding.workers = true;
    binding.metadata().unwrap();
    binding.phase = "copied".into();
    assert!(binding.metadata().is_err());
}
#[test]
fn overlapping_data_and_package_or_invalid_sids_are_rejected() {
    let mut binding = fixture();
    binding.package = binding.data_dir.join("package");
    assert!(binding.metadata().is_err());
    let mut binding = fixture();
    binding.user_sid = "S-1-5;other".into();
    assert!(binding.metadata().is_err());
}
#[test]
fn journal_recovers_only_the_exact_previous_owner_before_binding_publication() {
    let mut previous = fixture();
    previous.phase = "ready".into();
    let next = fixture();
    let mut journal = Journal {
        schema: 1,
        phase: "staged".into(),
        previous: Some(previous.clone()),
        next: next.clone(),
        backup: previous.data_dir.join("backups/fixture"),
        legacy_startup: None,
        identity: None,
        default_entry: None,
        shortcuts: None,
        programs: None,
        legacy_helper: None,
    };
    assert_eq!(
        journal.resume(Some(&previous)).unwrap(),
        (next.clone(), true)
    );
    let mut unrelated = previous.clone();
    unrelated.manifest_sha256 = "d".repeat(64);
    assert!(journal.resume(Some(&unrelated)).is_err());
    assert!(journal.resume(None).is_err());
    journal.phase = "tasks-prepared".into();
    assert!(journal.resume(Some(&previous)).is_err());
    let mut ready = next.clone();
    ready.phase = "ready".into();
    assert_eq!(journal.resume(Some(&ready)).unwrap(), (ready, false));
    journal.phase = "staged".into();
    journal.previous = None;
    assert_eq!(journal.resume(None).unwrap(), (next, true));
}
#[test]
fn identity_deployment_is_not_reissued_after_unknown_or_confirmed_success() {
    let mut journal = Journal {
        schema: 1,
        phase: "staged".into(),
        previous: None,
        next: fixture(),
        backup: PathBuf::from("unused"),
        legacy_startup: None,
        identity: None,
        default_entry: None,
        shortcuts: None,
        programs: None,
        legacy_helper: None,
    };
    assert!(journal.may_request_identity(false));
    for phase in [
        "identity-registering",
        "identity-ready",
        "tasks-prepared",
        "ready",
    ] {
        journal.phase = phase.into();
        assert!(!journal.may_request_identity(false), "{phase}");
        assert!(journal.may_request_identity(true));
    }
    journal.phase = "identity-failed".into();
    assert!(journal.may_request_identity(false));
}
