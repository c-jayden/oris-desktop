#[cfg(target_os = "macos")]
#[test]
fn a_cached_keychain_error_is_not_an_empty_profile() {
    let _guard = super::IDENTITY_OPERATION.lock().unwrap();
    let old = super::OWNER_CACHE
        .lock()
        .unwrap()
        .replace(Err("access denied".into()));
    for _ in 0..3 {
        assert_eq!(
            super::identity_profile_status(),
            Err("access denied".into())
        );
    }
    *super::OWNER_CACHE.lock().unwrap() = old;
}

use super::*;
#[test]
fn profile_versions_are_compatible_and_bounded() {
    let mut value = [0.0; EMBEDDING_DIM];
    value[0] = 2.0;
    let decoded = decode_profile(&encode_profile(&[value]).unwrap()).unwrap();
    assert_eq!(decoded[0][0], 1.0);
    let mut legacy = b"ORISFACE\x01".to_vec();
    for v in value {
        legacy.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(decode_profile(&legacy).unwrap().len(), 1);
    assert!(encode_profile(&vec![value; 6]).is_err());
    assert!(decode_profile(&[0; 128]).is_err());
    let mut corrupt = encode_profile(&[value]).unwrap();
    corrupt[9..13].copy_from_slice(&99_u32.to_le_bytes());
    assert!(decode_profile(&corrupt).is_err());
}
#[test]
fn all_usable_samples_must_match_and_a_recent_sample_is_required() {
    let mut owner = [0.0; EMBEDDING_DIM];
    owner[0] = 1.0;
    let mut stranger = [0.0; EMBEDDING_DIM];
    stranger[1] = 1.0;
    assert!(matches_owner(&[owner; 3], &[owner]));
    assert!(!matches_owner(&[owner; 2], &[owner]));
    assert!(!matches_owner(&[owner, owner, owner, stranger], &[owner]));
    assert!(!recent_sample(Some(4), 8));
    assert!(recent_sample(Some(6), 8));
    assert!(!recent_sample(None, 8));
}
#[test]
fn corrupt_embeddings_fail_closed() {
    assert!(normalized_mean(&[[0.0; EMBEDDING_DIM]]).is_err());
    assert!(normalized_mean(&[[f32::NAN; EMBEDDING_DIM]]).is_err());
}
#[test]
fn orthogonal_faces_do_not_match() {
    let mut a = [0.0; EMBEDDING_DIM];
    a[0] = 1.0;
    let mut b = [0.0; EMBEDDING_DIM];
    b[1] = 1.0;
    assert!(similarity(&a, &b) < OWNER_THRESHOLD);
    assert!(similarity(&a, &a) >= OWNER_THRESHOLD);
}
