// Check when speech is allowed. These tests use fake state, not a camera.
use crate::{
    app::core::{gate, invalidate, Runtime},
    domain::model::*,
};
use std::time::{Duration, Instant};

fn job(private: bool) -> Job {
    Job {
        id: "one".into(),
        source_id: "source".into(),
        source_name: "Test".into(),
        kind: "speak".into(),
        title: "Test".into(),
        text: "Test".into(),
        original_text: "Test".into(),
        event_ids: vec![],
        status: "queued".into(),
        wait_reason: None,
        error: None,
        priority: "normal".into(),
        sensitivity: if private { "private" } else { "normal" }.into(),
        created_at: now_ms(),
        updated_at: now_ms(),
        ready_at: now_ms(),
        merge_until: now_ms(),
        expires_at: None,
        handled: false,
    }
}
fn verified() -> (Settings, Runtime) {
    let mut s = Settings::default();
    s.presence_enabled = true;
    let mut r = Runtime::default();
    r.permissions_ready = true;
    r.presence.state = "present".into();
    r.presence.identity_valid = true;
    r.presence.microphone_status = "available".into();
    r.identity_deadline = Some(Instant::now() + Duration::from_secs(300));
    (s, r)
}

#[test]
fn ordinary_uses_cache_but_private_requires_current_job_verification() {
    let (s, mut r) = verified();
    assert!(gate(&s, &r, &job(false), true).is_none());
    assert!(gate(&s, &r, &job(true), true).is_some());
    r.private_grant = Some(("different-job".into(), Instant::now()));
    assert!(gate(&s, &r, &job(true), true).is_some());
    r.private_grant = Some(("one".into(), Instant::now()));
    assert!(gate(&s, &r, &job(true), true).is_none());
}
#[test]
fn local_manual_grant_is_one_job_and_never_overrides_lock_or_pause() {
    let (s, mut r) = verified();
    invalidate(&mut r, "unknown", "Camera unavailable");
    r.manual_grant = Some("one".into());
    assert!(gate(&s, &r, &job(true), true).is_none());
    let mut other = job(true);
    other.id = "two".into();
    assert!(gate(&s, &r, &other, true).is_some());
    r.user_paused = true;
    assert!(gate(&s, &r, &job(true), true).is_some());
    r.user_paused = false;
    r.presence.locked = true;
    assert!(gate(&s, &r, &job(true), true).is_some());
}
#[test]
fn absence_revokes_both_manual_and_private_grants() {
    let (s, mut r) = verified();
    r.manual_grant = Some("one".into());
    r.private_grant = Some(("one".into(), Instant::now()));
    let generation = r.generation;
    invalidate(&mut r, "away", "No owner");
    assert!(!r.presence.identity_valid);
    assert!(r.manual_grant.is_none());
    assert!(r.private_grant.is_none());
    assert!(r.generation > generation);
    assert!(gate(&s, &r, &job(false), true).is_some());
}
#[test]
fn monotonic_cache_expiry_blocks_automatic_output() {
    let (s, mut r) = verified();
    r.identity_deadline = Some(Instant::now() - Duration::from_millis(1));
    assert!(gate(&s, &r, &job(false), true).is_some());
}

#[test]
fn missing_permissions_block_even_a_manual_grant() {
    let (s, mut r) = verified();
    r.permissions_ready = false;
    r.manual_grant = Some("one".into());
    assert!(gate(&s, &r, &job(false), true).is_some());
}

fn interaction_state() -> (Settings, Runtime) {
    let mut settings = Settings::default();
    settings.presence_enabled = true;
    let mut runtime = Runtime::default();
    runtime.permissions_ready = true;
    runtime.presence.enrolled = true;
    runtime.presence.camera_permission = "authorized".into();
    (settings, runtime)
}
#[test]
fn foreground_interaction_checks_unknown_away_and_expired_identity() {
    let (settings, mut rt) = interaction_state();
    let now = Instant::now();
    // Even a recent automatic failure must not impose the away polling delay.
    rt.identity_checked_at = Some(now);
    for state in ["unknown", "away", "present"] {
        rt.presence.state = state.into();
        rt.identity_deadline = Some(now - Duration::from_secs(1));
        assert!(super::core::interaction_check_due(&settings, &rt, now));
    }
    rt.identity_deadline = Some(now + Duration::from_secs(300));
    assert!(!super::core::interaction_check_due(&settings, &rt, now));
}
#[test]
fn interaction_events_coalesce_and_respect_camera_and_access_gates() {
    let (mut settings, mut rt) = interaction_state();
    let now = Instant::now();
    rt.interaction_checked_at = Some(now);
    assert!(!super::core::interaction_check_due(&settings, &rt, now));
    assert!(super::core::interaction_check_due(
        &settings,
        &rt,
        now + Duration::from_secs(3)
    ));
    rt.interaction_checked_at = None;
    rt.camera_checking = true;
    assert!(!super::core::interaction_check_due(&settings, &rt, now));
    rt.camera_checking = false;
    rt.presence.locked = true;
    assert!(!super::core::interaction_check_due(&settings, &rt, now));
    rt.presence.locked = false;
    rt.presence.identity_storage_error = Some("locked keychain".into());
    assert!(!super::core::interaction_check_due(&settings, &rt, now));
    rt.presence.identity_storage_error = None;
    settings.presence_enabled = false;
    assert!(!super::core::interaction_check_due(&settings, &rt, now));
}
