use super::*;
#[test]
fn visibility_minimize_key_focus_and_application_activation_are_all_required() {
    for visible in [false, true] {
        for minimized in [false, true] {
            for focused in [false, true] {
                for active in [false, true] {
                    assert_eq!(
                        main_window_focused(visible, minimized, focused, active),
                        visible && !minimized && focused && active
                    );
                }
            }
        }
    }
}
#[test]
fn activation_without_input_new_work_and_last_work_completion_recalculate_automatic_ownership() {
    let settings = Settings {
        camera_assist_enabled: true,
        ..Settings::default()
    };
    let mut rt = crate::app::core::Runtime::default();
    rt.presence.enrolled = true;
    rt.presence.camera_permission = "authorized".into();
    rt.presence.idle_seconds = 120.;
    rt.presence.state = "away".into();
    rt.window_focused = false;
    rt.camera.auto_allowed = camera_context_useful(&settings, &rt, false);
    assert!(!camera_probe_due(&settings, &rt, Instant::now()));
    let input = rt.input_generation;
    rt.window_focused = true;
    rt.camera.auto_allowed = camera_context_useful(&settings, &rt, false);
    assert!(camera_probe_due(&settings, &rt, Instant::now()));
    assert_eq!(rt.input_generation, input);
    assert_eq!(rt.presence.state, "away");
    let (old, permit) = rt.begin_camera(true).unwrap();
    rt.window_focused = false;
    rt.camera.auto_allowed = camera_context_useful(&settings, &rt, false);
    assert!(rt.cancel_automatic_camera());
    assert!(!rt.owns_camera(old, &permit));
    rt.camera.auto_allowed = camera_context_useful(&settings, &rt, true);
    let (new, permit) = rt.begin_camera(true).unwrap();
    rt.camera.auto_allowed = camera_context_useful(&settings, &rt, false);
    assert!(rt.cancel_automatic_camera());
    assert!(!rt.owns_camera(new, &permit));
    assert!(rt.begin_camera(false).is_ok());
}
