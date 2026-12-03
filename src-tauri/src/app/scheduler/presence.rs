//! Combine session, input and camera observations into playback availability and return events.
use super::*;

// Camera observations are only needed after the common input-idle threshold.
pub(super) fn camera_probe_due(
    settings: &Settings,
    rt: &crate::app::core::Runtime,
    now: Instant,
) -> bool {
    rt.camera.auto_allowed
        && settings.presence_enabled
        && settings.camera_assist_enabled
        && rt.presence.enrolled
        && !rt.presence.locked
        && !rt.camera.checking
        && !rt.camera.preview_active
        && rt.presence.identity_storage_error.is_none()
        && matches!(
            rt.presence.camera_permission.as_str(),
            "authorized" | "granted"
        )
        && rt.presence.idle_seconds >= settings.idle_seconds as f64
        && rt.identity_checked_at.is_none_or(|at| {
            now.saturating_duration_since(at) >= Duration::from_secs(settings.idle_seconds)
        })
}

pub(super) fn camera_work_eligible(
    settings: &Settings,
    rt: &crate::app::core::Runtime,
    job: &Job,
    now: i64,
    summary_ready: bool,
    speech_ready: bool,
) -> bool {
    if settings.muted
        || rt.muted
        || rt.user_paused
        || job.deleted
        || job.archived
        || job.handled
        || job.terminal()
        || job.expires_at.is_some_and(|at| at <= now)
    {
        return false;
    }
    if job.replay_of.is_some() && rt.manual_grant.as_deref() != Some(&job.id) {
        return false;
    }
    if job.requires_output_language()
        && (job.output_language != settings.output_language
            || matches!(job.summary_mode.as_deref(), Some("original" | "fallback")))
        && job.status != "pending_summary"
    {
        return false;
    }
    match job.status.as_str() {
        "pending_summary" => {
            summary_ready
                && (job.summary_retry.attempt_id.is_some()
                    || (job.ready_at <= now
                        && (job.error.is_none()
                            || (job.wait_reason.as_deref() == Some("summary_retry_scheduled")
                                && job.summary_retry.attempts < 3))))
        }
        "queued" => speech_ready && job.ready_at <= now && !job.text.trim().is_empty(),
        "synthesizing" | "playing" | "paused" => {
            speech_ready && rt.playback.job_id.as_deref() == Some(&job.id)
        }
        _ => false,
    }
}
#[cfg(test)]
pub(super) fn main_window_focused(
    visible: bool,
    minimized: bool,
    focused: bool,
    active_app: bool,
) -> bool {
    visible && !minimized && focused && active_app
}
pub(super) fn camera_context_useful(
    settings: &Settings,
    rt: &crate::app::core::Runtime,
    has_work: bool,
) -> bool {
    rt.window_focused || (!settings.muted && !rt.muted && !rt.user_paused && has_work)
}
pub(super) async fn presence_loop(core: Arc<Core>) {
    let mut previous_idle = f64::INFINITY;
    let mut previous_tick = Instant::now();
    loop {
        let settings = core.settings.read().await.clone();
        let permissions = native::permissions();
        let snapshot = native::snapshot();
        let locked = snapshot["locked"].as_bool().unwrap_or(true);
        let idle = snapshot["idle_seconds"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(f64::INFINITY);
        let now = Instant::now();
        let profile = native::identity_profile_status();
        let candidates = if settings.camera_assist_enabled {
            core.db.camera_candidates().await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let focused = core.host.main_window_focused();
        let summary_ready = services::review_missing(
            &settings.summary,
            crate::storage::secrets::get_secret("summary")
                .ok()
                .flatten()
                .is_some(),
        )
        .is_empty();
        let speech_ready = if settings.speech.provider == "openai" {
            let profile = settings
                .speech
                .openai
                .profile_for(&settings.output_language);
            !settings.speech.openai.model.trim().is_empty()
                && !profile.voice_id.trim().is_empty()
                && core
                    .read_speech_secret(&settings, settings.speech.active_credential())
                    .ok()
                    .flatten()
                    .is_some()
        } else {
            !settings.speech.model.trim().is_empty()
                && !settings.speech.voice_id.trim().is_empty()
                && core
                    .read_speech_secret(&settings, settings.speech.active_credential())
                    .ok()
                    .flatten()
                    .is_some()
        };
        let mut rt = core.runtime.lock().await;
        let previous_state = rt.presence.state.clone();
        let previous_reason = rt.presence.reason.clone();
        let previous_basis = rt.presence_basis.clone();
        let previous_camera_permission = rt.presence.camera_permission.clone();
        let previous_accessibility = rt.presence.accessibility;
        let previous_input_monitoring = rt.presence.input_monitoring;
        let previous_preview = rt.camera.preview_active;
        let previous_camera_busy = rt.presence.camera_busy;
        let previous_output_muted = rt.presence.output_muted;
        let previous_builtin_speaker = rt.presence.output_builtin_speaker;
        let previous_speaker_unknown = rt.presence.output_speaker_unknown;
        let previous_device_available = rt.presence.output_device_available;
        let previous_focus_active = rt.presence.focus_active;
        let previous_focus_status = rt.presence.focus_status.clone();
        let previous_mic_busy = rt.presence.microphone_busy;
        let previous_mic_status = rt.presence.microphone_status.clone();
        let previous_enrolled = rt.presence.enrolled;
        let previous_samples = rt.presence.identity_samples;
        let previous_identity_err = rt.presence.identity_storage_error.clone();
        let previous_focused = rt.window_focused;
        let previous_has_work = rt.camera.has_work;
        let previous_auto_allowed = rt.camera.auto_allowed;
        let was_locked = rt.presence.locked;
        let input_changed =
            !locked && idle + 0.1 < previous_idle + now.duration_since(previous_tick).as_secs_f64();
        if input_changed {
            rt.input_generation = rt.input_generation.wrapping_add(1);
            rt.camera.observation = None;
            rt.identity_checked_at = None;
        }
        rt.presence.locked = locked;
        rt.presence.idle_seconds = if idle.is_finite() { idle } else { 99999.0 };
        rt.presence.camera_permission = permissions.camera;
        rt.presence.accessibility = permissions.accessibility;
        rt.presence.input_monitoring = permissions.input_monitoring;
        rt.camera.preview_active = rt.camera.manual_preview_pending
            || snapshot["camera_preview_active"].as_bool().unwrap_or(false);
        rt.presence.camera_busy = snapshot["camera_busy"].as_bool().unwrap_or(false);
        rt.presence.output_muted = snapshot["output_muted"].as_bool().unwrap_or(false);
        match native::output_device_builtin_state(&settings.output_device) {
            Some(is_builtin) => {
                rt.presence.output_builtin_speaker = is_builtin;
                rt.presence.output_speaker_unknown = false;
            }
            None => {
                rt.presence.output_builtin_speaker = false;
                // On platforms without built-in speaker classification (Windows/Linux),
                // keep "default" conservatively blocked, but honor an explicitly chosen
                // headset device whose connection is verified by `output_device_available`.
                rt.presence.output_speaker_unknown = settings.output_device == "default";
            }
        }
        rt.presence.output_device_available =
            if settings.require_headphones && settings.output_device != "default" {
                crate::platform::speech::output_device_connected(&settings.output_device)
            } else {
                true
            };
        rt.presence.focus_active = snapshot["focus_active"].as_bool().unwrap_or(false);
        rt.presence.focus_status = snapshot["focus_status"]
            .as_str()
            .unwrap_or("unsupported")
            .into();
        rt.presence.microphone_busy = snapshot["microphone_busy"].as_bool().unwrap_or(false);
        rt.presence.microphone_status = snapshot["microphone_status"]
            .as_str()
            .unwrap_or("unsupported")
            .into();
        match profile {
            Ok(samples) => {
                rt.presence.enrolled = samples > 0;
                rt.presence.identity_samples = samples;
                rt.presence.identity_storage_error = None;
            }
            Err(error) => {
                rt.presence.identity_storage_error = Some(error);
            }
        }
        rt.window_focused = focused;
        let has_work = candidates.iter().any(|job| {
            camera_work_eligible(&settings, &rt, job, now_ms(), summary_ready, speech_ready)
        });
        rt.camera.has_work = has_work;
        let allowed = camera_context_useful(&settings, &rt, has_work)
            && settings.presence_enabled
            && settings.camera_assist_enabled
            && rt.presence.enrolled
            && !locked
            && !rt.camera.preview_active
            && idle.is_finite()
            && idle >= settings.idle_seconds as f64
            && matches!(
                rt.presence.camera_permission.as_str(),
                "authorized" | "granted"
            )
            && rt.presence.identity_storage_error.is_none();
        if allowed && !rt.camera.auto_allowed {
            rt.identity_checked_at = None;
        }
        rt.camera.auto_allowed = allowed;
        if !allowed && rt.cancel_automatic_camera() {
            let _ = crate::platform::camera::stop_preview(None);
        }
        let should_probe = camera_probe_due(&settings, &rt, now);
        if locked {
            if !was_locked || previous_state != "locked" {
                invalidate(&mut rt, "locked", "电脑已锁屏或休眠");
                rt.history.lock();
                rt.camera.observation = None;
            }
            rt.presence_basis = "system_lock".into();
        } else if idle < settings.idle_seconds as f64 {
            rt.presence.state = "present".into();
            rt.presence_basis = "input".into();
            rt.presence.reason = "最近有键鼠活动".into();
        } else if settings.camera_assist_enabled
            && rt.camera.observation.is_some_and(|(at, owner)| {
                owner
                    && now.saturating_duration_since(at)
                        < Duration::from_secs(settings.idle_seconds)
            })
        {
            rt.presence.state = "present".into();
            rt.presence_basis = "camera".into();
            rt.presence.reason = "摄像头确认你仍在电脑前".into();
        } else if (should_probe || rt.camera.checking) && previous_state == "present" {
            // Keep the preceding observation until the bounded camera check finishes.
            rt.presence.reason = "键鼠已空闲，正在检查是否仍在场".into();
        } else {
            if previous_state != "away" {
                invalidate(&mut rt, "away", "键鼠已空闲，等待你回来");
                rt.history.lock();
            }
            rt.presence_basis = "idle".into();
        }
        let returned = previous_state != "present" && rt.presence.state == "present";
        if returned {
            rt.returned(now_ms());
        }
        let blocked = rt.presence.state != "present" && previous_state == "present";
        if !crate::app::live_sms::code_allowed(&settings, &rt) {
            native::set_sms_codes_allowed(false);
        }
        let runtime_delta = rt.presence.state != previous_state
            || rt.presence.reason != previous_reason
            || rt.presence_basis != previous_basis
            || rt.presence.locked != was_locked
            || rt.presence.camera_permission != previous_camera_permission
            || rt.presence.accessibility != previous_accessibility
            || rt.presence.input_monitoring != previous_input_monitoring
            || rt.camera.preview_active != previous_preview
            || rt.presence.camera_busy != previous_camera_busy
            || rt.presence.output_muted != previous_output_muted
            || rt.presence.output_builtin_speaker != previous_builtin_speaker
            || rt.presence.output_speaker_unknown != previous_speaker_unknown
            || rt.presence.output_device_available != previous_device_available
            || rt.presence.focus_active != previous_focus_active
            || rt.presence.focus_status != previous_focus_status
            || rt.presence.microphone_busy != previous_mic_busy
            || rt.presence.microphone_status != previous_mic_status
            || rt.presence.enrolled != previous_enrolled
            || rt.presence.identity_samples != previous_samples
            || rt.presence.identity_storage_error != previous_identity_err
            || rt.window_focused != previous_focused
            || rt.camera.has_work != previous_has_work
            || rt.camera.auto_allowed != previous_auto_allowed;
        drop(rt);
        previous_idle = idle;
        previous_tick = now;
        if blocked || (locked && !was_locked) {
            core.player.stop_now();
            let _ = core.requeue_active("等待你回来后继续播报").await;
            let _ = core.db.begin_backlog().await;
        }
        if returned {
            core.fire("presence.returned", None, json!({"at":now_ms()}))
                .await;
        }
        if should_probe {
            let c = core.clone();
            c.clone().spawn_background(async move {
                let _ = c.verify_automatic().await;
            });
        }
        if runtime_delta || blocked || returned {
            core.runtime_changed();
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(1)) => {},
            _ = core.refresh_changed.notified() => {},
            _ = core.presence_changed.notified() => {},
        }
    }
}
