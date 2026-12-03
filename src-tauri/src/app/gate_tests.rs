// Check when speech is allowed. These tests use fake state, not a camera.
use crate::{
    app::core::{gate, invalidate, Runtime},
    domain::model::*,
};

fn job(private: bool) -> Job {
    Job {
        replay_of: None,
        playback_run_id: String::new(),
        playback_history: Default::default(),
        content: Default::default(),
        speech: Default::default(),
        summary_retry: Default::default(),
        mail_presentations: Vec::new(),
        output_language: String::new(),
        summary_event_ids: Vec::new(),
        summary_mode: None,
        delivery_mode: None,
        archived: false,
        deleted: false,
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
fn present() -> (Settings, Runtime) {
    let mut runtime = Runtime::default();
    runtime.presence.state = "present".into();
    runtime.presence.microphone_status = "unsupported".into();
    (Settings::default(), runtime)
}

#[test]
fn input_presence_does_not_require_camera_or_message_classification() {
    let (settings, runtime) = present();
    assert!(!runtime.presence.identity_valid);
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
    assert!(gate(&settings, &runtime, &job(true), true).is_none());
}

#[test]
fn history_lock_does_not_block_speech() {
    let (settings, mut runtime) = present();
    runtime.history = super::history::HistoryLock::new(Some("encoded-password".into()));
    assert!(runtime.history.locked);
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
}

#[test]
fn manual_grants_are_scoped_and_never_override_mute_lock_or_pause() {
    let (mut settings, mut runtime) = present();
    settings.presence_enabled = false;
    runtime.manual_grant = Some("one".into());
    let mut other = job(false);
    other.id = "two".into();
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
    assert!(gate(&settings, &runtime, &other, false).is_some());
    runtime.manual_batch_jobs.insert(other.id.clone());
    assert!(gate(&settings, &runtime, &other, false).is_none());
    runtime.muted = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    assert!(gate(&settings, &runtime, &other, false).is_some());
    runtime.muted = false;
    runtime.presence.locked = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    runtime.presence.locked = false;
    runtime.user_paused = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
}

#[test]
fn unsupported_meeting_detection_does_not_block_but_active_microphone_does() {
    let (mut settings, mut runtime) = present();
    settings.pause_during_meetings = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
    runtime.presence.microphone_busy = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
}

#[test]
fn camera_meeting_focus_temp_mute_and_headphone_guards_gate_delivery() {
    let (mut settings, mut runtime) = present();
    settings.pause_during_camera = true;
    runtime.presence.camera_busy = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    runtime.presence.camera_busy = false;

    settings.respect_system_focus = true;
    runtime.presence.focus_active = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    runtime.presence.focus_active = false;

    settings.require_headphones = true;
    runtime.presence.output_builtin_speaker = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    runtime.presence.output_builtin_speaker = false;
    settings.output_device = "AirPods Pro".into();
    runtime.presence.output_device_available = false;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    runtime.presence.output_device_available = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_none());

    settings.muted_until = Some(now_ms() + 60_000);
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    settings.muted_until = Some(now_ms() - 1_000);
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
}

#[test]
fn subtitle_fallback_honors_four_modes_and_never_bypasses_lock_or_away() {
    let (mut settings, mut runtime) = present();
    settings.caption_mode = "always".into();
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, false).is_none());
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, true).is_some());

    runtime.muted = true;
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, false).is_some());
    settings.caption_mode = "off".into();
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, false).is_none());
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    runtime.muted = false;
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
    settings.caption_mode = "when_muted_or_unavailable".into();
    runtime.muted = true;
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, false).is_some());
    runtime.presence.locked = true;
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, false).is_none());
    runtime.presence.locked = false;
    runtime.presence.state = "away".into();
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, true).is_none());
    runtime.presence.state = "present".into();

    settings.caption_mode = "billing_fallback_only".into();
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, false).is_none());
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, true).is_some());

    settings.caption_mode = "off".into();
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, true).is_none());
}

#[test]
fn vip_bypass_quiet_breaks_quiet_hours_for_urgent_only_and_never_bypasses_lock_or_mute() {
    let (mut settings, mut runtime) = present();
    settings.quiet_schedule_enabled = true;
    settings.quiet_start = "00:00".into();
    settings.quiet_end = "23:59".into();

    let mut urgent_job = job(false);
    urgent_job.priority = "urgent".into();
    let normal_job = job(false);
    let vip_source = Source {
        revision: 0,
        id: "vip".into(),
        name: "VIP".into(),
        kind: "mail".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: true,
        token_hint: None,
        config: serde_json::json!({"vip_bypass_quiet": true}),
        created_at: 1,
    };

    // Quiet hours block normal jobs and urgent jobs without vip_bypass_quiet.
    assert!(super::core::gate_for_source(&settings, &runtime, &normal_job, &vip_source).is_some());
    assert!(gate(&settings, &runtime, &urgent_job, false).is_some());
    // With vip_bypass_quiet on the source, urgent VIP breaks through quiet hours.
    assert!(super::core::gate_for_source(&settings, &runtime, &urgent_job, &vip_source).is_none());
    // Hard safety gates (locked, muted, away) are NEVER bypassed.
    runtime.presence.locked = true;
    assert!(super::core::gate_for_source(&settings, &runtime, &urgent_job, &vip_source).is_some());
    runtime.presence.locked = false;
    runtime.muted = true;
    assert!(super::core::gate_for_source(&settings, &runtime, &urgent_job, &vip_source).is_some());
    runtime.muted = false;
    runtime.presence.state = "away".into();
    assert!(super::core::gate_for_source(&settings, &runtime, &urgent_job, &vip_source).is_some());
}

#[test]
fn calendar_meeting_guard_blocks_speech_and_allows_subtitle_fallback() {
    let (mut settings, mut runtime) = present();
    settings.calendar_enabled = true;
    settings.calendar_meeting_guard = true;
    settings.caption_mode = "when_muted_or_unavailable".into();
    runtime.presence.calendar_busy = true;

    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    assert!(super::core::subtitle_fallback_notice(&settings, &runtime, false).is_some());

    settings.calendar_meeting_guard = false;
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
}

#[test]
fn absence_revokes_grants_without_unmuting() {
    let (settings, mut runtime) = present();
    runtime.muted = true;
    runtime.manual_grant = Some("one".into());
    runtime.manual_batch = true;
    runtime.manual_batch_jobs.insert("one".into());
    let generation = runtime.generation;
    invalidate(&mut runtime, "away", "Waiting for input");
    assert!(runtime.muted);
    assert!(runtime.manual_grant.is_none());
    assert!(!runtime.manual_batch);
    assert!(runtime.manual_batch_jobs.is_empty());
    assert!(runtime.generation > generation);
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
}

#[test]
fn camera_completion_rejects_input_not_yet_seen_by_the_sampler() {
    use super::core::input_clock_advanced;
    use std::time::Duration;
    assert!(!input_clock_advanced(
        120.0,
        Some(122.0),
        Duration::from_secs(2)
    ));
    assert!(input_clock_advanced(
        120.0,
        Some(0.2),
        Duration::from_secs(2)
    ));
    assert!(input_clock_advanced(120.0, None, Duration::from_secs(2)));
    assert!(input_clock_advanced(
        120.0,
        Some(f64::NAN),
        Duration::from_secs(2)
    ));
}

#[test]
fn language_gate_covers_late_audio_and_derived_replay_even_with_manual_grant() {
    let mut settings = Settings::default();
    let mut rt = Runtime::default();
    rt.presence.locked = false;
    rt.manual_grant = Some("one".into());
    let mut replay = job(false);
    replay.output_language = "zh".into();
    assert!(gate(&settings, &rt, &replay, false).is_none());
    settings.output_language = "en".into();
    assert!(gate(&settings, &rt, &replay, false)
        .unwrap()
        .contains("摘要语言"));
    replay.output_language.clear();
    assert!(gate(&settings, &rt, &replay, false).is_none());
    replay.kind = "event".into();
    assert!(gate(&settings, &rt, &replay, false).is_some());
    replay.output_language = "en".into();
    replay.summary_mode = Some("original".into());
    assert!(gate(&settings, &rt, &replay, false).is_some());
    replay.summary_mode = Some("ai".into());
    assert!(gate(&settings, &rt, &replay, false).is_none());
    replay.kind = "mail_review".into();
    let original = replay.text.clone();
    settings.output_language = "zh".into();
    assert!(gate(&settings, &rt, &replay, false).is_some());
    settings.output_language = "en".into();
    assert!(gate(&settings, &rt, &replay, false).is_none());
    assert_eq!(replay.text, original);
    replay.text = "old verbose review ".repeat(200);
    assert!(gate(&settings, &rt, &replay, false)
        .unwrap()
        .contains("过长"));
}

#[test]
fn system_mute_and_zero_speech_volume_block_even_manual_playback() {
    let (mut settings, mut runtime) = present();
    runtime.manual_grant = Some("one".into());
    runtime.presence.output_muted = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    runtime.presence.output_muted = false;
    settings.speech.volume = 0.0;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());
    settings.speech.volume = 0.5;
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
}

#[test]
fn reminders_are_literal_speech_not_summary_language_work() {
    let (mut settings, runtime) = present();
    let mut reminder = job(false);
    reminder.kind = "reminder".into();
    settings.output_language = "en".into();
    assert!(!reminder.requires_output_language());
    assert!(gate(&settings, &runtime, &reminder, false).is_none());
}

#[test]
fn explicit_builtin_speaker_and_unknown_speaker_block_headphones_guard() {
    let (mut settings, mut runtime) = present();
    settings.require_headphones = true;
    // Explicitly selecting MacBook built-in speakers must still be blocked even if connected.
    settings.output_device = "MacBook Pro Speakers".into();
    runtime.presence.output_device_available = true;
    runtime.presence.output_builtin_speaker = true;
    runtime.presence.output_speaker_unknown = false;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());

    // When speaker kind is unknown (e.g. Windows default output), fail safe and hold speech.
    settings.output_device = "default".into();
    runtime.presence.output_builtin_speaker = false;
    runtime.presence.output_speaker_unknown = true;
    assert!(gate(&settings, &runtime, &job(false), false).is_some());

    // Verified external headphones are permitted.
    runtime.presence.output_speaker_unknown = false;
    assert!(gate(&settings, &runtime, &job(false), false).is_none());
}

#[test]
fn backlog_bypass_allows_supported_mute_subtitles_and_vip_quiet_override_only() {
    let (mut settings, mut runtime) = present();
    let source = Source {
        revision: 0,
        id: "mail-vip".into(),
        name: "VIP Mail".into(),
        kind: "mail".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: true,
        token_hint: None,
        config: serde_json::json!({"vip_bypass_quiet": true}),
        created_at: 1,
    };
    let mut urgent = job(false);
    urgent.priority = "urgent".into();
    let normal = job(false);

    // Muted + when_muted_or_unavailable: bypasses backlog on macOS (captions_supported=true),
    // but NEVER on Windows (captions_supported=false) so jobs aren't silently completed.
    settings.caption_mode = "when_muted_or_unavailable".into();
    runtime.muted = true;
    assert!(super::core::job_bypasses_backlog(
        &settings, &runtime, &normal, &source, true
    ));
    assert!(!super::core::job_bypasses_backlog(
        &settings, &runtime, &normal, &source, false
    ));
    runtime.muted = false;

    // Quiet hours: urgent VIP with vip_bypass_quiet bypasses backlog, normal does not.
    settings.quiet_schedule_enabled = true;
    settings.quiet_start = "00:00".into();
    settings.quiet_end = "23:59".into();
    assert!(super::core::job_bypasses_backlog(
        &settings, &runtime, &urgent, &source, true
    ));
    assert!(!super::core::job_bypasses_backlog(
        &settings, &runtime, &normal, &source, true
    ));
}

#[tokio::test]
async fn new_vip_mail_and_mute_subtitle_bypass_backlog_from_pending_summary_stage() {
    let dir = tempfile::tempdir().unwrap();
    let core = super::core::Core::new_for_test(dir.path()).await;
    let source = core
        .db
        .save_source(
            &Source {
                revision: 0,
                id: "mail-vip-e2e".into(),
                name: "Work Mail".into(),
                kind: "mail".into(),
                enabled: true,
                sensitivity: "normal".into(),
                summary_enabled: true,
                token_hint: None,
                config: serde_json::json!({
                    "vip_senders": ["ceo@corp.example"],
                    "vip_bypass_quiet": true
                }),
                created_at: 1,
            },
            None,
        )
        .await
        .unwrap();

    // 1. Ingest a brand-new VIP email; it starts in `pending_summary` with `output_language = ""`.
    let vip_job = core
        .ingest(
            source.clone(),
            crate::domain::model::Incoming {
                title: "Production Incident".into(),
                body: "发件人：ceo@corp.example\nPlease join war room immediately.".into(),
                conversation_id: "vip-thread".into(),
                ..Default::default()
            },
            "event",
            None,
        )
        .await
        .unwrap();
    assert_eq!(vip_job.status, "pending_summary");
    assert_eq!(vip_job.priority, "urgent");

    // 2. Ingest a regular non-VIP email from the same source.
    let normal_job = core
        .ingest(
            source.clone(),
            crate::domain::model::Incoming {
                title: "Weekly Digest".into(),
                body: "发件人：digest@corp.example\nRegular newsletter.".into(),
                conversation_id: "digest-thread".into(),
                ..Default::default()
            },
            "event",
            None,
        )
        .await
        .unwrap();
    assert_eq!(normal_job.status, "pending_summary");
    assert_eq!(normal_job.priority, "normal");

    // 3. During quiet hours (backlog = true), VIP pending_summary bypasses summary skip, normal does not.
    let (mut settings, mut runtime) = present();
    settings.quiet_schedule_enabled = true;
    settings.quiet_start = "00:00".into();
    settings.quiet_end = "23:59".into();
    assert!(super::core::summary_bypasses_backlog(
        &settings, &runtime, &vip_job, &source, true
    ));
    assert!(!super::core::summary_bypasses_backlog(
        &settings,
        &runtime,
        &normal_job,
        &source,
        true
    ));

    // 4. Once summarized into `queued`, the VIP job also passes delivery backlog & gate checks.
    let mut ready_vip = vip_job.clone();
    ready_vip.status = "queued".into();
    ready_vip.text = "CEO 发来生产故障紧急通知。".into();
    ready_vip.output_language = "zh".into();
    ready_vip.summary_mode = Some("ai".into());
    assert!(super::core::job_bypasses_backlog(
        &settings, &runtime, &ready_vip, &source, true
    ));
    assert!(super::core::gate_for_source(&settings, &runtime, &ready_vip, &source).is_none());

    // 5. While muted with `when_muted_or_unavailable`, even normal pending_summary bypasses summary skip
    //    on caption-capable platforms, but NOT when captions are unsupported.
    settings.quiet_schedule_enabled = false;
    settings.caption_mode = "when_muted_or_unavailable".into();
    runtime.muted = true;
    assert!(super::core::summary_bypasses_backlog(
        &settings,
        &runtime,
        &normal_job,
        &source,
        true
    ));
    assert!(!super::core::summary_bypasses_backlog(
        &settings,
        &runtime,
        &normal_job,
        &source,
        false
    ));
}
