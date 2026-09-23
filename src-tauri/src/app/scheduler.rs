// Background loops decide when to collect messages, summarize them, and speak.
use crate::{
    app::core::{gate, invalidate, Core},
    domain::model::*,
    integrations::{mail, services},
    platform::{native, notifications},
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

// Start independent workers; they still use the same Core and database.
pub fn start(core: Arc<Core>) {
    tauri::async_runtime::spawn(presence_loop(core.clone()));
    tauri::async_runtime::spawn(delivery_loop(core.clone()));
    tauri::async_runtime::spawn(summary_loop(core.clone()));
    tauri::async_runtime::spawn(notification_loop(core.clone()));
    tauri::async_runtime::spawn(maintenance_loop(core.clone()));
    tauri::async_runtime::spawn(mail_manager(core));
}

// Decide whether another camera check is needed. A valid identity avoids repeated checks while typing.
fn camera_probe_due(
    settings: &Settings,
    rt: &crate::app::core::Runtime,
    last_probe: Option<Instant>,
    previous_idle: f64,
    pending_wakeup: bool,
    synthetic: bool,
    now: Instant,
) -> bool {
    if !rt.permissions_ready
        || !settings.presence_enabled
        || !rt.presence.enrolled
        || rt.presence.locked
        || rt.presence.identity_storage_error.is_some()
        || rt.camera_checking
        || rt.camera_preview_active
    {
        return false;
    }
    // Include manual/private verification, so those refreshes also suppress
    // redundant scheduled captures. Keyboard activity never extends a grant.
    let elapsed = rt
        .identity_checked_at
        .into_iter()
        .chain(last_probe)
        .max()
        .map(|at| now.saturating_duration_since(at))
        .unwrap_or(Duration::MAX);
    if elapsed < Duration::from_secs(3) {
        return false;
    }
    let cache_valid = rt.identity_deadline.is_some_and(|deadline| now < deadline);
    let idle = rt.presence.idle_seconds;
    let returned_input = !synthetic
        && idle < 2.0
        && previous_idle >= 2.0
        && (rt.presence.state != "present" || !cache_valid);
    if pending_wakeup || returned_input {
        return true;
    }
    if rt.presence.state == "away" {
        return elapsed >= Duration::from_secs(settings.away_poll_seconds);
    }
    if !cache_valid {
        return elapsed >= Duration::from_secs(15);
    }
    if idle >= settings.idle_seconds as f64 {
        return previous_idle < settings.idle_seconds as f64 || elapsed >= Duration::from_secs(60);
    }
    false
}

#[cfg(test)]
mod presence_schedule_tests {
    use super::*;
    use crate::app::core::Runtime;

    fn owner(at: Instant) -> (Settings, Runtime) {
        let mut settings = Settings::default();
        settings.presence_enabled = true;
        let mut rt = Runtime::default();
        rt.permissions_ready = true;
        rt.presence.enrolled = true;
        rt.presence.state = "present".into();
        rt.presence.identity_valid = true;
        rt.identity_checked_at = Some(at);
        rt.identity_deadline = Some(at + Duration::from_secs(300));
        (settings, rt)
    }

    #[test]
    fn short_typing_pauses_do_not_reopen_camera_during_valid_grant() {
        let at = Instant::now();
        let (settings, rt) = owner(at);
        for elapsed in [10, 60, 150, 299] {
            assert!(!camera_probe_due(
                &settings,
                &rt,
                Some(at),
                10.0,
                false,
                false,
                at + Duration::from_secs(elapsed)
            ));
        }
        // Ongoing keyboard input does not extend the original deadline.
        assert!(camera_probe_due(
            &settings,
            &rt,
            Some(at),
            0.0,
            false,
            false,
            at + Duration::from_secs(300)
        ));
    }

    #[test]
    fn confirmed_absence_waits_for_configured_poll_instead_of_error_retry() {
        let at = Instant::now();
        let (mut settings, mut rt) = owner(at);
        settings.away_poll_seconds = 90;
        invalidate(&mut rt, "away", "No face");
        rt.presence.idle_seconds = 180.0;
        assert!(!camera_probe_due(
            &settings,
            &rt,
            Some(at),
            179.0,
            false,
            false,
            at + Duration::from_secs(89)
        ));
        assert!(camera_probe_due(
            &settings,
            &rt,
            Some(at),
            180.0,
            false,
            false,
            at + Duration::from_secs(90)
        ));
    }

    #[test]
    fn returning_input_wakes_away_check_but_synthetic_input_does_not() {
        let at = Instant::now();
        let (settings, mut rt) = owner(at);
        invalidate(&mut rt, "away", "No face");
        let now = at + Duration::from_secs(10);
        assert!(camera_probe_due(
            &settings,
            &rt,
            Some(at),
            30.0,
            false,
            false,
            now
        ));
        assert!(!camera_probe_due(
            &settings,
            &rt,
            Some(at),
            30.0,
            false,
            true,
            now
        ));
    }

    #[test]
    fn idle_threshold_checks_presence_before_cache_expiry() {
        let at = Instant::now();
        let (settings, mut rt) = owner(at);
        rt.presence.idle_seconds = 120.0;
        assert!(camera_probe_due(
            &settings,
            &rt,
            Some(at),
            119.0,
            false,
            false,
            at + Duration::from_secs(120)
        ));
    }

    #[test]
    fn retained_wakeup_runs_after_cooldown_without_another_input_edge() {
        let at = Instant::now();
        let (settings, mut rt) = owner(at);
        invalidate(&mut rt, "away", "No face");
        assert!(!camera_probe_due(
            &settings,
            &rt,
            Some(at),
            0.0,
            true,
            false,
            at + Duration::from_secs(2)
        ));
        assert!(camera_probe_due(
            &settings,
            &rt,
            Some(at),
            0.0,
            true,
            false,
            at + Duration::from_secs(3)
        ));
    }
}

// Refresh device state and permissions, then schedule short camera checks when needed.
async fn presence_loop(core: Arc<Core>) {
    let mut last_probe = None;
    let mut was_locked = true;
    let mut previous_idle = 0.0;
    let mut pending_wakeup = false;
    loop {
        let settings = core.settings.read().await.clone();
        let permissions = native::permissions();
        let snapshot = native::snapshot();
        let locked = snapshot
            .get("locked")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let idle = snapshot
            .get("idle_seconds")
            .and_then(Value::as_f64)
            .unwrap_or(99999.0);
        let synthetic = snapshot
            .get("input_is_synthetic")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let profile = native::identity_profile_status();
        let mut rt = core.runtime.lock().await;
        let permissions_lost = rt.permissions_ready && !permissions.is_ready();
        rt.permissions_ready = permissions.is_ready();
        if permissions_lost {
            core.player.stop_now();
            let _ = crate::platform::camera::stop_preview(None);
            native::set_notifications_enabled(false);
            invalidate(&mut rt, "unknown", "必要权限已撤销，请重新授权");
        }
        rt.presence.locked = locked;
        rt.presence.idle_seconds = idle;
        match profile {
            Ok(samples) => {
                rt.presence.enrolled = samples > 0;
                rt.presence.identity_samples = samples;
                rt.presence.identity_storage_error = None;
            }
            Err(error) => {
                let changed = rt.presence.identity_storage_error.as_ref() != Some(&error);
                rt.presence.identity_storage_error = Some(error);
                // Revoke automatic identity once, not each tick after a manual approval.
                if changed {
                    invalidate(
                        &mut rt,
                        "unknown",
                        "身份档案暂不可读，请在设置中恢复钥匙串访问",
                    );
                }
            }
        }
        rt.presence.camera_permission = permissions.camera.clone();
        rt.camera_preview_active = snapshot
            .get("camera_preview_active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        rt.presence.camera_busy = snapshot
            .get("camera_busy")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        rt.presence.microphone_busy = snapshot
            .get("microphone_busy")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        rt.presence.microphone_status = snapshot
            .get("microphone_status")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .into();
        rt.presence.accessibility = permissions.accessibility;
        rt.presence.input_monitoring = permissions.input_monitoring;
        if locked && !was_locked {
            invalidate(&mut rt, "locked", "电脑已锁屏或休眠");
            let _ = core.player.pause();
        } else if locked {
            rt.presence.state = "locked".into();
            rt.presence.reason = "电脑已锁屏或休眠".into();
        } else if was_locked {
            invalidate(&mut rt, "unknown", "已解锁，等待本人核验");
        }
        if rt.identity_deadline.is_some_and(|t| Instant::now() >= t) {
            rt.presence.identity_valid = false;
            rt.presence.identity_expires_at = None;
            rt.identity_deadline = None;
            rt.private_grant = None;
            rt.presence.reason = "身份缓存已过期".into();
        }
        if !settings.presence_enabled && !locked {
            rt.presence.reason = "在场检测未启用，可在界面手动播放".into();
        }
        let cache_valid = rt.identity_deadline.is_some_and(|at| Instant::now() < at);
        if locked || (rt.presence.state == "present" && cache_valid) {
            pending_wakeup = false;
        } else if was_locked || (!synthetic && idle < 2.0 && previous_idle >= 2.0) {
            // Preserve an input/unlock edge while capture is busy or cooling
            // down. Continuous input in the next tick must not lose the request.
            pending_wakeup = true;
        }
        let should_probe = camera_probe_due(
            &settings,
            &rt,
            last_probe,
            previous_idle,
            pending_wakeup,
            synthetic,
            Instant::now(),
        );
        drop(rt);
        was_locked = locked;
        previous_idle = idle;
        if permissions_lost {
            let _ = core.requeue_active("权限已撤销，等待重新授权").await;
        }
        if should_probe {
            pending_wakeup = false;
            last_probe = Some(Instant::now());
            let c = core.clone();
            tauri::async_runtime::spawn(async move {
                let _ = c.verify("verify").await;
            });
        }
        core.changed();
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn update_wait(core: &Core, id: &str, reason: Option<String>) {
    let _ = core
        .db
        .edit_job(id, move |j| {
            if matches!(j.status.as_str(), "queued" | "paused" | "pending_summary") {
                j.wait_reason = reason;
            }
            Ok(())
        })
        .await;
}
async fn fail(core: &Core, id: &str, e: String) {
    let _ = core
        .db
        .edit_job(id, move |j| {
            if !j.terminal() {
                j.status = "failed".into();
                j.error = Some(e);
                j.wait_reason = None;
            }
            Ok(())
        })
        .await;
    core.changed();
}
// Private speech needs a fresh check for this job, unless the user approved this one job manually.
async fn private_check(core: &Arc<Core>, job: &Job) -> bool {
    let rt = core.runtime.lock().await;
    if rt.manual_grant.as_deref() == Some(&job.id) || job.sensitivity != "private" {
        return true;
    }
    if rt.camera_checking {
        return false;
    }
    drop(rt);
    match core.verify("verify").await {
        Ok(result) if result.get("outcome").and_then(Value::as_str) == Some("owner") => {
            let mut rt = core.runtime.lock().await;
            if rt.presence.identity_valid && !rt.presence.locked {
                rt.private_grant = Some((job.id.clone(), Instant::now()));
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

async fn summary_loop(core: Arc<Core>) {
    loop {
        if let Err(e) = summary_tick(&core).await {
            log::warn!("Summary loop: {e}");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
// Process saved originals into a summary only when the source allows it.
async fn summary_tick(core: &Arc<Core>) -> Result<(), String> {
    if !core.runtime.lock().await.permissions_ready {
        return Ok(());
    }
    let jobs = core.db.pending_jobs().await?;
    for job in jobs {
        if job.status != "pending_summary" || job.handled || job.ready_at > now_ms() {
            continue;
        }
        if job.expires_at.is_some_and(|t| t <= now_ms()) {
            core.db
                .edit_job(&job.id, |j| {
                    j.status = "expired".into();
                    j.wait_reason = None;
                    Ok(())
                })
                .await?;
            continue;
        }
        let source = match core.db.source(&job.source_id).await {
            Ok(s) if s.enabled => s,
            _ => {
                update_wait(core, &job.id, Some("来源已停用或删除".into())).await;
                continue;
            }
        };
        if !source.summary_enabled {
            core.db
                .edit_job(&job.id, |j| {
                    if j.status == "pending_summary" {
                        j.text = j.original_text.clone();
                        j.status = "queued".into();
                        j.wait_reason = None;
                    }
                    Ok(())
                })
                .await?;
            continue;
        }
        let events = core
            .db
            .job_events(&job)
            .await?
            .into_iter()
            .filter(|e| !e.handled)
            .collect::<Vec<_>>();
        if events.is_empty() {
            core.db.mark_handled(&job.id, true).await?;
            continue;
        }
        // Remember which messages were summarized. Do not overwrite a batch that changed during the request.
        let expected_events = job.event_ids.clone();
        update_wait(core, &job.id, Some("AI 正在整理消息".into())).await;
        core.changed();
        let config = core.settings.read().await.summary.clone();
        if !core.runtime.lock().await.permissions_ready {
            return Ok(());
        }
        let result = services::summarize(&config, &events).await;
        if !core.runtime.lock().await.permissions_ready {
            return Ok(());
        }
        match result {
            Ok(text) => {
                let current = core.db.source(&job.source_id).await.ok();
                if current
                    .as_ref()
                    .is_none_or(|s| !s.enabled || !s.summary_enabled)
                {
                    continue;
                }
                let stored = text.clone();
                let changed = core
                    .db
                    .edit_job(&job.id, move |j| {
                        if j.status != "pending_summary"
                            || j.handled
                            || j.event_ids != expected_events
                        {
                            return Ok(false);
                        }
                        j.text = stored;
                        j.status = "queued".into();
                        j.error = None;
                        j.wait_reason = None;
                        Ok(true)
                    })
                    .await?;
                if changed {
                    core.fire(
                        "summary.ready",
                        Some(job.source_id),
                        json!({"job_id":job.id,"summary":text}),
                    );
                }
            }
            Err(e) => {
                let _ = core
                    .db
                    .edit_job(&job.id, move |j| {
                        if j.status == "pending_summary"
                            && j.event_ids == expected_events
                            && !j.handled
                        {
                            j.status = "failed".into();
                            j.error = Some(e);
                            j.wait_reason = None;
                        }
                        Ok(())
                    })
                    .await;
            }
        }
        core.changed();
        return Ok(());
    }
    Ok(())
}

async fn delivery_loop(core: Arc<Core>) {
    loop {
        if let Err(e) = delivery_tick(&core).await {
            log::warn!("Delivery loop: {e}");
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}
// Keep one audio job active. Recheck the job and its permissions before any sound starts.
async fn delivery_tick(core: &Arc<Core>) -> Result<(), String> {
    let settings = core.settings.read().await.clone();
    let active = core.runtime.lock().await.playback.job_id.clone();
    if let Some(id) = active {
        let job = match core.db.job(&id).await {
            Ok(j) => j,
            Err(_) => {
                core.stop_if_active(&id).await?;
                return Ok(());
            }
        };
        if job.terminal() || job.handled {
            core.stop_if_active(&id).await?;
            return Ok(());
        }
        let source = core.db.source(&job.source_id).await.ok();
        let mut rt = core.runtime.lock().await;
        let reason = if source.as_ref().is_none_or(|s| !s.enabled)
            && rt.manual_grant.as_deref() != Some(&id)
        {
            Some("来源已停用或删除".into())
        } else if rt.user_paused {
            Some("手动暂停".into())
        } else {
            gate(&settings, &rt, &job, false)
        };
        if let Some(reason) = reason {
            core.player.pause()?;
            rt.playback.status = "paused".into();
            drop(rt);
            core.db
                .edit_job(&id, move |j| {
                    if !j.terminal() {
                        j.status = "paused".into();
                        j.wait_reason = Some(reason);
                    }
                    Ok(())
                })
                .await?;
            return Ok(());
        }
        let need_resume = rt.playback.status == "paused";
        drop(rt);
        if need_resume {
            if !private_check(core, &job).await {
                return Ok(());
            }
            let settings = core.settings.read().await.clone();
            let mut rt = core.runtime.lock().await;
            let latest = core.db.job(&id).await?;
            let source = core.db.source(&latest.source_id).await.ok();
            let raw_locked = native::snapshot()
                .get("locked")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let disabled = source.as_ref().is_none_or(|s| !s.enabled)
                && rt.manual_grant.as_deref() != Some(&id);
            if latest.status != "paused"
                || latest.handled
                || latest.expires_at.is_some_and(|t| t <= now_ms())
                || raw_locked
                || disabled
                || rt.playback.job_id.as_deref() != Some(&id)
                || gate(&settings, &rt, &latest, true).is_some()
            {
                return Ok(());
            }
            core.db
                .edit_job(&id, |j| {
                    if j.status != "paused" || j.handled {
                        return Err("任务状态已改变".into());
                    }
                    j.status = "playing".into();
                    j.wait_reason = None;
                    Ok(())
                })
                .await?;
            if let Err(e) = core.player.resume() {
                core.player.stop_now();
                rt.playback = Playback::default();
                drop(rt);
                fail(core, &id, e).await;
                return Ok(());
            }
            rt.playback.status = "playing".into();
        }
        let player = core.player.clone();
        let audio = match tokio::task::spawn_blocking(move || player.status())
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r)
        {
            Ok(audio) => audio,
            Err(e) => {
                core.stop_if_active(&id).await?;
                fail(core, &id, e).await;
                return Ok(());
            }
        };
        let mut rt = core.runtime.lock().await;
        rt.playback.elapsed_ms = audio.position_ms;
        rt.playback.duration_ms = audio.duration_ms;
        if audio.finished {
            rt.playback = Playback::default();
            rt.manual_grant = None;
            rt.private_grant = None;
            drop(rt);
            core.db
                .edit_job(&id, |j| {
                    if !j.terminal() {
                        j.status = "completed".into();
                        j.wait_reason = None;
                    }
                    Ok(())
                })
                .await?;
            core.fire(
                "speech.completed",
                Some(job.source_id),
                json!({"job_id":id}),
            );
            core.changed();
        }
        return Ok(());
    }
    let mut jobs = core.db.pending_jobs().await?;
    jobs.sort_by_key(|j| (if j.priority == "urgent" { 0 } else { 1 }, j.created_at));
    // A manual request is a one-item grant, not a global authorization switch.
    let manual = core.runtime.lock().await.manual_grant.clone();
    if let Some(id) = manual {
        jobs.sort_by_key(|j| if j.id == id { 0 } else { 1 });
    }
    for mut job in jobs {
        if !matches!(job.status.as_str(), "pending_summary" | "queued")
            || job.handled
            || job.ready_at > now_ms()
        {
            continue;
        }
        if job.expires_at.is_some_and(|t| t <= now_ms()) {
            core.db
                .edit_job(&job.id, |j| {
                    j.status = "expired".into();
                    j.wait_reason = None;
                    Ok(())
                })
                .await?;
            continue;
        }
        let is_manual = core.runtime.lock().await.manual_grant.as_deref() == Some(&job.id);
        let _source = match core.db.source(&job.source_id).await {
            Ok(s) if s.enabled || is_manual => s,
            _ => {
                update_wait(core, &job.id, Some("来源已停用或删除".into())).await;
                continue;
            }
        };
        if job.status == "pending_summary" {
            continue;
        }
        let rt = core.runtime.lock().await;
        let reason = gate(&settings, &rt, &job, false);
        drop(rt);
        if reason.is_some() {
            update_wait(core, &job.id, reason).await;
            continue;
        }
        if job.text.trim().is_empty() {
            fail(core, &job.id, "没有可播报文本".into()).await;
            continue;
        }
        let claimed = core
            .db
            .edit_job(&job.id, |j| {
                if j.status != "queued" || j.handled {
                    return Ok(false);
                }
                j.status = "synthesizing".into();
                j.wait_reason = None;
                j.error = None;
                Ok(true)
            })
            .await?;
        if !claimed {
            continue;
        }
        {
            let mut rt = core.runtime.lock().await;
            rt.playback = Playback {
                job_id: Some(job.id.clone()),
                status: "synthesizing".into(),
                elapsed_ms: 0,
                duration_ms: None,
            };
        }
        core.changed();
        let audio = match services::synthesize(&settings.speech, &job.text).await {
            Ok(audio) => audio,
            Err(e) => {
                core.stop_if_active(&job.id).await?;
                fail(core, &job.id, e).await;
                return Ok(());
            }
        };
        job = core.db.job(&job.id).await?;
        if job.status != "synthesizing" || job.handled {
            core.stop_if_active(&job.id).await?;
            return Ok(());
        }
        let player = core.player.clone();
        let device = settings.output_device.clone();
        let volume = settings.speech.volume;
        let prepared =
            tokio::task::spawn_blocking(move || player.prepare(audio, Some(device), volume))
                .await
                .map_err(|e| e.to_string())?;
        if let Err(e) = prepared {
            core.stop_if_active(&job.id).await?;
            fail(core, &job.id, e).await;
            return Ok(());
        }
        // Preparing is silent. Private identity is checked only after the audio
        // device and decoder are ready, immediately before the commit to sound.
        if !private_check(core, &job).await {
            core.requeue_active("私密内容等待本人核验").await?;
            core.db
                .edit_job(&job.id, |j| {
                    if j.status == "queued" {
                        j.ready_at = now_ms() + 15000;
                    }
                    Ok(())
                })
                .await?;
            return Ok(());
        }
        let settings = core.settings.read().await.clone();
        let mut rt = core.runtime.lock().await;
        let latest = core.db.job(&job.id).await?;
        let latest_source = core.db.source(&job.source_id).await.ok();
        let raw_locked = native::snapshot()
            .get("locked")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let source_blocked = latest_source.as_ref().is_none_or(|s| !s.enabled)
            && rt.manual_grant.as_deref() != Some(&job.id);
        let reason = if raw_locked {
            Some("电脑已锁屏".into())
        } else if source_blocked {
            Some("来源已停用或删除".into())
        } else {
            gate(&settings, &rt, &latest, true)
        };
        if latest.status != "synthesizing"
            || latest.handled
            || latest.expires_at.is_some_and(|t| t <= now_ms())
            || rt.playback.job_id.as_deref() != Some(&job.id)
            || reason.is_some()
        {
            core.player.stop_now();
            if rt.playback.job_id.as_deref() == Some(&job.id) {
                rt.playback = Playback::default();
            }
            drop(rt);
            core.db
                .edit_job(&job.id, move |j| {
                    if j.status == "synthesizing" && !j.handled {
                        j.status = "queued".into();
                        j.wait_reason = reason;
                    }
                    Ok(())
                })
                .await?;
            return Ok(());
        }
        // All local playback mutations use this same runtime lock. The native
        // lock callback additionally cancels the audio generation synchronously.
        core.db
            .edit_job(&job.id, |j| {
                if j.status != "synthesizing" || j.handled {
                    return Err("播放任务已改变".into());
                }
                j.status = "playing".into();
                j.wait_reason = None;
                Ok(())
            })
            .await?;
        if let Err(e) = core.player.resume() {
            core.player.stop_now();
            rt.playback = Playback::default();
            drop(rt);
            fail(core, &job.id, e).await;
            return Ok(());
        }
        rt.playback.status = "playing".into();
        drop(rt);
        core.changed();
        return Ok(());
    }
    Ok(())
}

// Collect enabled notification sources and save read progress after processing each batch.
async fn notification_loop(core: Arc<Core>) {
    let stored = core
        .db
        .meta("notification_cursor")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok());
    let mut cursor = stored.unwrap_or_else(now_ms);
    let mut was_enabled = false;
    let mut first_iteration = true;
    loop {
        if !core.runtime.lock().await.permissions_ready {
            native::set_notifications_enabled(false);
            core.runtime.lock().await.notification_access = json!({
                "available":false,"status":"permission_required",
                "message":"完成首次权限授权后开始检查通知来源","apps":[]
            });
            tokio::time::sleep(Duration::from_secs(3)).await;
            continue;
        }
        let enabled = core.settings.read().await.notifications_enabled;
        native::set_notifications_enabled(enabled);
        let status = tokio::task::spawn_blocking(notifications::access_status)
            .await
            .unwrap_or(
                json!({"available":false,"status":"error","message":"无法读取通知权限","apps":[]}),
            );
        core.runtime.lock().await.notification_access = status;
        if enabled {
            if !was_enabled && !first_iteration {
                cursor = now_ms();
            }
            let since = cursor.saturating_sub(2000);
            let result =
                tokio::task::spawn_blocking(move || notifications::collect_since(since)).await;
            if !core.runtime.lock().await.permissions_ready {
                continue;
            }
            match result {
                Ok(Ok(mut items)) => {
                    items.sort_by_key(|n| n.timestamp);
                    let sources = match core.db.sources().await {
                        Ok(s) => s,
                        Err(e) => {
                            core.runtime.lock().await.notification_access["message"] = json!(e);
                            tokio::time::sleep(Duration::from_secs(3)).await;
                            continue;
                        }
                    };
                    let mut next_cursor = cursor;
                    for item in items {
                        if let Some(source) = sources.iter().find(|s| {
                            s.enabled
                                && s.kind == "notification"
                                && s.config.get("bundle_id").and_then(Value::as_str)
                                    == Some(&item.source)
                        }) {
                            let mut body = item.body;
                            if body.chars().count() > 9900 {
                                body = body.chars().take(9850).collect::<String>()
                                    + "\n[通知正文超出长度上限，已截断]";
                            }
                            let input = Incoming {
                                title: item.title,
                                body,
                                conversation_id: item.source.clone(),
                                event_id: Some(item.id),
                                ..Default::default()
                            };
                            if let Err(e) = core.ingest(source.clone(), input, "event", None).await
                            {
                                core.runtime.lock().await.notification_access["message"] =
                                    json!(format!("通知保存失败，将重试：{e}"));
                                next_cursor = next_cursor.min(item.timestamp.saturating_sub(1));
                                break;
                            }
                        }
                        next_cursor = next_cursor.max(item.timestamp);
                    }
                    match core
                        .db
                        .set_meta("notification_cursor", &next_cursor.to_string())
                        .await
                    {
                        Ok(()) => cursor = next_cursor,
                        Err(e) => {
                            core.runtime.lock().await.notification_access["message"] =
                                json!(format!("通知游标保存失败，将重试：{e}"))
                        }
                    }
                }
                Ok(Err(e)) => core.runtime.lock().await.notification_access["message"] = json!(e),
                Err(e) => {
                    core.runtime.lock().await.notification_access["message"] = json!(e.to_string())
                }
            }
        }
        first_iteration = false;
        was_enabled = enabled;
        core.changed();
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

// Keep at most one email worker running for each enabled account source.
async fn mail_manager(core: Arc<Core>) {
    let running = Arc::new(tokio::sync::Mutex::new(HashSet::<String>::new()));
    loop {
        if !core.runtime.lock().await.permissions_ready {
            tokio::time::sleep(Duration::from_secs(3)).await;
            continue;
        }
        for source in core.db.sources().await.unwrap_or_default() {
            if source.kind != "mail" || !source.enabled {
                continue;
            }
            let mut set = running.lock().await;
            if !set.insert(source.id.clone()) {
                continue;
            }
            drop(set);
            let c = core.clone();
            let r = running.clone();
            tauri::async_runtime::spawn(async move {
                let id = source.id.clone();
                mail_worker(c, &id).await;
                r.lock().await.remove(&id);
            });
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}
// Resume from the last saved email ID. Retry failed reads without losing the saved position.
async fn mail_worker(core: Arc<Core>, id: &str) {
    let mut backoff = 5u64;
    loop {
        if !core.runtime.lock().await.permissions_ready {
            break;
        }
        let source = match core.db.source(id).await {
            Ok(s) if s.enabled => s,
            _ => break,
        };
        let cfg: MailConfig = match serde_json::from_value(source.config.clone()) {
            Ok(c) => c,
            Err(e) => {
                core.runtime
                    .lock()
                    .await
                    .mail
                    .insert(id.into(), e.to_string());
                break;
            }
        };
        let fingerprint = crate::storage::config::mail_fingerprint(&cfg);
        let key = format!("mail_cursor:{id}:{fingerprint}");
        let cursor = core
            .db
            .meta(&key)
            .await
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<mail::MailCursor>(&raw).ok());
        let result = mail::poll(&cfg, cursor.as_ref()).await;
        if !core.runtime.lock().await.permissions_ready {
            break;
        }
        match result {
            Ok(batch) => {
                let validity = batch.cursor.uid_validity;
                let mut ingest_failed = false;
                for message in batch.messages {
                    let input = Incoming {
                        title: message.subject,
                        body: format!("发件人：{}\n{}", message.from, message.body)
                            .chars()
                            .take(9900)
                            .collect(),
                        conversation_id: format!("{id}:{fingerprint}:{}", message.uid),
                        event_id: Some(format!("{fingerprint}:{validity}:{}", message.uid)),
                        ..Default::default()
                    };
                    if core
                        .ingest(source.clone(), input, "event", None)
                        .await
                        .is_err()
                    {
                        ingest_failed = true;
                        break;
                    }
                }
                if ingest_failed {
                    core.runtime
                        .lock()
                        .await
                        .mail
                        .insert(id.into(), "消息保存失败，将重试；邮箱游标未推进".into());
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    continue;
                }
                if let Ok(raw) = serde_json::to_string(&batch.cursor) {
                    if let Err(e) = core.db.set_meta(&key, &raw).await {
                        core.runtime
                            .lock()
                            .await
                            .mail
                            .insert(id.into(), format!("游标保存失败：{e}"));
                        tokio::time::sleep(Duration::from_secs(10)).await;
                        continue;
                    }
                }
                let status = batch.warning.unwrap_or_else(|| {
                    if batch.initialized {
                        "已建立新邮件监听，历史邮件不播报".into()
                    } else {
                        "已连接，等待新邮件".into()
                    }
                });
                core.runtime.lock().await.mail.insert(id.into(), status);
                core.changed();
                backoff = 5;
                if batch.has_more {
                    continue;
                }
                let _ = mail::wait_for_change(&cfg, 60).await;
            }
            Err(e) => {
                core.runtime
                    .lock()
                    .await
                    .mail
                    .insert(id.into(), format!("连接失败：{e}；{backoff} 秒后重试"));
                core.changed();
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(300);
            }
        }
    }
}
// Apply the data retention setting at a slow interval.
async fn maintenance_loop(core: Arc<Core>) {
    loop {
        let days = core.settings.read().await.retention_days;
        let _ = core.db.prune(days).await;
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}
