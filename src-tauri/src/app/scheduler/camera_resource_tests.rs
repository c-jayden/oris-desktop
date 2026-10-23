use super::*;
use crate::app::core::Runtime;
fn available() -> (Settings, Runtime) {
    let s = Settings {
        camera_assist_enabled: true,
        ..Settings::default()
    };
    let mut rt = Runtime::default();
    rt.presence.enrolled = true;
    rt.presence.camera_permission = "authorized".into();
    rt.presence.state = "away".into();
    (s, rt)
}
#[test]
fn foreground_work_idle_truth_table_does_not_fabricate_presence() {
    for focused in [false, true] {
        for pending in [false, true] {
            for idle in [0.0, 120.0] {
                let (settings, mut rt) = available();
                rt.window_focused = focused;
                rt.presence.idle_seconds = idle;
                rt.camera.auto_allowed = camera_context_useful(&settings, &rt, pending);
                let input = rt.input_generation;
                assert_eq!(
                    camera_probe_due(&settings, &rt, Instant::now()),
                    (focused || pending) && idle >= 120.0
                );
                assert_eq!(rt.input_generation, input);
                assert_eq!(rt.presence.state, "away");
            }
        }
    }
}
#[test]
fn automatic_cancellation_is_scoped_and_late_results_cannot_own_a_new_manual_check() {
    let (_, mut rt) = available();
    rt.camera.auto_allowed = true;
    let (epoch, permit) = rt.begin_camera(true).unwrap();
    assert!(rt.owns_camera(epoch, &permit));
    assert!(rt.cancel_automatic_camera());
    assert!(!rt.owns_camera(epoch, &permit));
    assert!(!permit.load(Ordering::SeqCst));
    assert!(!rt.cancel_automatic_camera());
    rt.camera.auto_allowed = false;
    let (manual, manual_permit) = rt.begin_camera(false).unwrap();
    assert!(!rt.cancel_automatic_camera());
    assert!(rt.camera.checking);
    assert!(rt.owns_camera(manual, &manual_permit));
    assert!(!rt.owns_camera(epoch, &permit));
}
#[test]
fn mute_pause_lock_preview_and_permissions_keep_their_existing_constraints() {
    let (mut settings, mut rt) = available();
    rt.presence.idle_seconds = 120.0;
    rt.camera.auto_allowed = true;
    rt.window_focused = false;
    rt.muted = true;
    assert!(!camera_context_useful(&settings, &rt, true));
    rt.window_focused = true;
    assert!(camera_context_useful(&settings, &rt, false));
    rt.presence.locked = true;
    assert!(!camera_probe_due(&settings, &rt, Instant::now()));
    rt.presence.locked = false;
    rt.camera.preview_active = true;
    assert!(!camera_probe_due(&settings, &rt, Instant::now()));
    rt.camera.preview_active = false;
    rt.presence.camera_permission = "not_determined".into();
    assert!(!camera_probe_due(&settings, &rt, Instant::now()));
    settings.camera_assist_enabled = false;
    assert!(!camera_probe_due(&settings, &rt, Instant::now()));
}
#[test]
fn only_actionable_work_keeps_background_camera_eligible() {
    let (settings, mut rt) = available();
    let mut job:Job=serde_json::from_value(json!({"id":"j","source_id":"s","source_name":"s","kind":"event","title":"Synthetic","text":"Summary","original_text":"Source","event_ids":[],"status":"queued","wait_reason":null,"error":null,"priority":"normal","sensitivity":"normal","created_at":1,"updated_at":1,"ready_at":1,"expires_at":null,"handled":false,"output_language":"zh","summary_mode":"ai"})).unwrap();
    assert!(camera_work_eligible(&settings, &rt, &job, 100, true, true));
    job.archived = true;
    assert!(!camera_work_eligible(&settings, &rt, &job, 100, true, true));
    job.archived = false;
    job.handled = true;
    assert!(!camera_work_eligible(&settings, &rt, &job, 100, true, true));
    job.handled = false;
    job.expires_at = Some(99);
    assert!(!camera_work_eligible(&settings, &rt, &job, 100, true, true));
    job.expires_at = None;
    for status in [
        "completed",
        "failed",
        "interrupted",
        "cancelled",
        "skipped",
        "expired",
    ] {
        job.status = status.into();
        assert!(!camera_work_eligible(&settings, &rt, &job, 100, true, true));
    }
    job.status = "pending_summary".into();
    job.error = Some("Stopped".into());
    assert!(!camera_work_eligible(&settings, &rt, &job, 100, true, true));
    job.wait_reason = Some("summary_retry_scheduled".into());
    job.summary_retry.attempts = 2;
    assert!(camera_work_eligible(&settings, &rt, &job, 100, true, true));
    job.summary_retry.attempts = 3;
    assert!(!camera_work_eligible(&settings, &rt, &job, 100, true, true));
    job.summary_retry.attempt_id = Some("active".into());
    assert!(camera_work_eligible(&settings, &rt, &job, 100, true, true));
    assert!(!camera_work_eligible(
        &settings, &rt, &job, 100, false, true
    ));
    job.status = "queued".into();
    job.replay_of = Some("original".into());
    assert!(!camera_work_eligible(&settings, &rt, &job, 100, true, true));
    rt.manual_grant = Some(job.id.clone());
    assert!(camera_work_eligible(&settings, &rt, &job, 100, true, true));
    rt.user_paused = true;
    assert!(!camera_work_eligible(&settings, &rt, &job, 100, true, true));
}
