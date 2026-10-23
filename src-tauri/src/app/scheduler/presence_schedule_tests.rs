use super::*;
#[test]
fn welcome_requires_more_than_one_hour_and_consumes_each_return_once() {
    let mut rt = crate::app::core::Runtime::default();
    for duration in [3_599_999, 3_600_000, 3_600_001] {
        rt.away_since = Some(100);
        rt.returned(100 + duration);
        assert_eq!(rt.welcome_pending.is_some(), duration > 3_600_000);
        assert!(rt.away_since.is_none());
    }
    let session = rt.welcome_pending;
    assert!(session.is_some());
    // A new departure revokes a greeting that has not started playing.
    invalidate(&mut rt, "locked", "Locked");
    assert!(rt.welcome_pending.is_none());
    let mut settings = Settings {
        salutation: "Jayden H".into(),
        ..Settings::default()
    };
    assert_eq!(
        speech_with_welcome(&settings, true, "邮件内容"),
        "欢迎回来，Jayden H。\n邮件内容"
    );
    settings.output_language = "en".into();
    assert_eq!(
        speech_with_welcome(&settings, true, "Message"),
        "Welcome back, Jayden H.\nMessage"
    );
    assert_eq!(speech_with_welcome(&settings, false, "Message"), "Message");
    settings.salutation.clear();
    assert_eq!(
        speech_with_welcome(&settings, true, "Message"),
        "Welcome back.\nMessage"
    );
}
#[test]
fn camera_only_runs_after_idle_and_repeats_at_the_same_interval() {
    let settings = Settings {
        camera_assist_enabled: true,
        ..Settings::default()
    };
    let mut rt = crate::app::core::Runtime::default();
    rt.presence.enrolled = true;
    rt.camera.auto_allowed = true;
    rt.presence.camera_permission = "authorized".into();
    let now = Instant::now();
    rt.presence.idle_seconds = 119.0;
    assert!(!camera_probe_due(&settings, &rt, now));
    rt.presence.idle_seconds = 120.0;
    assert!(camera_probe_due(&settings, &rt, now));
    rt.identity_checked_at = Some(now);
    assert!(!camera_probe_due(
        &settings,
        &rt,
        now + Duration::from_secs(119)
    ));
    assert!(camera_probe_due(
        &settings,
        &rt,
        now + Duration::from_secs(120)
    ));
    rt.presence.locked = true;
    assert!(!camera_probe_due(
        &settings,
        &rt,
        now + Duration::from_secs(121)
    ));
}
