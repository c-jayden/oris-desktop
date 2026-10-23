#[test]
fn local_credential_comparison_handles_missing_and_changed_bytes() {
    assert!(super::same_token("owner-fixture", "owner-fixture"));
    assert!(!super::same_token("owner-fixture", "owner-fixturE"));
    assert!(!super::same_token("owner-fixture", ""));
}
