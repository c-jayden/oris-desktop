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
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

// Start independent workers; they still use the same Core and database.
pub struct Workers {
    handles: Vec<tokio::task::JoinHandle<()>>,
}
impl Workers {
    pub fn push(&mut self, handle: tokio::task::JoinHandle<()>) {
        self.handles.push(handle);
    }
    pub fn abort(&mut self) {
        for handle in self.handles.drain(..) {
            handle.abort();
        }
    }
}
impl Drop for Workers {
    fn drop(&mut self) {
        self.abort();
    }
}
pub fn start(core: Arc<Core>) -> Workers {
    let mut workers = Workers {
        handles: Vec::new(),
    };
    workers.push(core.spawn_background(presence_loop(core.clone())));
    workers.push(core.spawn_background(delivery_loop(core.clone())));
    workers.push(core.spawn_background(summary_loop(core.clone())));
    workers.push(core.spawn_background(translation_loop(core.clone())));
    workers.push(core.spawn_background(notification_loop(core.clone())));
    workers.push(core.spawn_background(maintenance_loop(core.clone())));
    workers.push(core.spawn_background(super::live_sms::run(core.clone())));
    workers.push(core.spawn_background(super::automation::run(core.clone())));
    workers.push(core.spawn_background(mail_manager(core.clone())));
    workers
}

// Camera observations are only needed after the common input-idle threshold.
fn camera_probe_due(settings: &Settings, rt: &crate::app::core::Runtime, now: Instant) -> bool {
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

fn camera_work_eligible(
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
fn main_window_focused(visible: bool, minimized: bool, focused: bool, active_app: bool) -> bool {
    visible && !minimized && focused && active_app
}
fn camera_context_useful(
    settings: &Settings,
    rt: &crate::app::core::Runtime,
    has_work: bool,
) -> bool {
    rt.window_focused || (!settings.muted && !rt.muted && !rt.user_paused && has_work)
}
async fn presence_loop(core: Arc<Core>) {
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
        let candidates = core.db.camera_candidates().await.unwrap_or_default();
        let focused = core.host.main_window_focused();
        let summary_ready = services::review_missing(
            &settings.summary,
            crate::storage::secrets::get_secret("summary")
                .ok()
                .flatten()
                .is_some(),
        )
        .is_empty();
        let speech_ready = !settings.speech.model.trim().is_empty()
            && !settings.speech.voice_id.trim().is_empty()
            && crate::storage::secrets::get_secret("minimax")
                .ok()
                .flatten()
                .is_some();
        let mut rt = core.runtime.lock().await;
        let previous_state = rt.presence.state.clone();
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
        if !super::live_sms::code_allowed(&settings, &rt) {
            native::set_sms_codes_allowed(false);
        }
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
        core.runtime_changed();
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(1)) => {},
            _ = core.refresh_changed.notified() => {},
            _ = core.presence_changed.notified() => {},
        }
    }
}

#[cfg(test)]
mod presence_schedule_tests {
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
// Finalize only the exact active attempt. Control cancellation is queued again,
// while a service/device failure remains visible for an explicit retry.
async fn fail_active(core: &Core, id: &str, generation: u64, error: String) -> Result<(), String> {
    let mut rt = core.runtime.lock().await;
    if rt.generation != generation || rt.playback.job_id.as_deref() != Some(id) {
        return Ok(());
    }
    let cancelled = rt.muted
        || rt.presence.locked
        || *core
            .mute_intent
            .lock()
            .unwrap_or_else(|error| error.into_inner())
        || native::snapshot()["locked"].as_bool().unwrap_or(true);
    core.player.stop_now();
    rt.generation = rt.generation.wrapping_add(1);
    rt.playback = Playback::default();
    rt.manual_grant = None;
    core.db
        .edit_job(id, move |job| {
            if !job.terminal() && !job.handled {
                job.status = if cancelled { "queued" } else { "failed" }.into();
                job.error = if cancelled { None } else { Some(error) };
                job.wait_reason = if cancelled {
                    Some("播放已中断，等待恢复".into())
                } else {
                    None
                };
            }
            Ok(())
        })
        .await?;
    drop(rt);
    if cancelled {
        core.db.begin_backlog().await?;
    }
    core.changed();
    Ok(())
}
async fn summary_loop(core: Arc<Core>) {
    loop {
        if let Err(e) = summary_tick(&core).await {
            log::warn!(
                "SUMMARY_FAILED category={}",
                super::diagnostics::category(&e)
            );
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
// A claimed briefing is summarized from its fixed originals, never from other summaries.
async fn summary_tick(core: &Arc<Core>) -> Result<(), String> {
    core.db.expire_mail_recoveries(now_ms()).await?;
    // Freeze incoming external batches without issuing an untracked AI request.
    // They then share the same durable attempt budget as ordinary summaries.
    if let Some(batch) = core.db.claim_external_batch(now_ms()).await? {
        if let Some(job) = core.db.finish_external_batch(batch, None).await? {
            let _ = job; // Its script intents were committed with the batch.
        }
        core.changed();
    }
    let backlog = core.db.backlog_pending().await?;
    for job in core.db.pending_jobs().await? {
        if job.status != "pending_summary" || job.handled || job.ready_at > now_ms() {
            continue;
        }
        if backlog
            && job.kind == "event"
            && job.summary_retry.attempts == 0
            && core.runtime.lock().await.manual_grant.as_deref() != Some(&job.id)
        {
            continue;
        }
        if job.kind == "briefing" && !core.db.validate_briefing(&job.id).await? {
            continue;
        }
        if job.expires_at.is_some_and(|at| at <= now_ms()) {
            core.db
                .edit_job(&job.id, |j| {
                    j.status = "expired".into();
                    Ok(())
                })
                .await?;
            continue;
        }
        if matches!(job.kind.as_str(), "mail_notice" | "mail_review" | "speak") {
            update_wait(
                core,
                &job.id,
                Some("语言已改变，请重新检查邮件或重新发起回顾；不会自动重读原文".into()),
            )
            .await;
            continue;
        }
        let source = match core.db.source(&job.source_id).await {
            Ok(source) if source.enabled => source,
            _ => continue,
        };
        if job.kind != "briefing" && !source.summary_enabled {
            update_wait(
                core,
                &job.id,
                Some("未启用 AI 整理；消息已保留，不自动播报原文".into()),
            )
            .await;
            continue;
        }
        let Ok(permit) = core.summary_slots.clone().try_acquire_owned() else {
            break;
        };
        let Some(attempt) = core
            .db
            .claim_summary(&job.id, job.event_ids.clone(), now_ms())
            .await?
        else {
            continue;
        };
        // Claim ownership before loading refreshed input. A recovery cannot
        // replace that input between projection and request admission.
        let (input_events, refreshed) = match core.db.summary_events(&job).await {
            Ok(input) => input,
            Err(error) => {
                core.db
                    .fail_summary_attempt(&attempt, error.into(), now_ms())
                    .await?;
                continue;
            }
        };
        let events: Vec<_> = input_events
            .into_iter()
            .filter(|event| !event.handled)
            .collect();
        if events.is_empty() {
            core.db
                .fail_summary_attempt(&attempt, "没有可整理的原始消息".into(), now_ms())
                .await?;
            continue;
        }
        let core = core.clone();
        core.changed();
        core.clone().spawn_background(async move {
            let _permit = permit;
            if let Err(error) =
                run_summary_attempt(&core, attempt, job.kind, job.source_id, events, refreshed)
                    .await
            {
                log::warn!(
                    "SUMMARY_SCHEDULER_FAILED category={}",
                    super::diagnostics::category(&error)
                );
            }
            core.changed();
        });
    }
    Ok(())
}
async fn run_summary_attempt(
    core: &Arc<Core>,
    attempt: crate::domain::summary_retry::SummaryAttempt,
    _kind: String,
    _source_id: String,
    events: Vec<EventRecord>,
    _refreshed: bool,
) -> Result<(), String> {
    use crate::domain::summary_retry::{FailureKind, SummaryFailure};
    let settings = core.settings.read().await.clone();
    log::info!(
        "SUMMARY_ATTEMPT_STARTED attempt={} number={} event_count={} input_characters={}",
        attempt.token,
        attempt.number,
        events.len(),
        events
            .iter()
            .map(|event| event.title.chars().count() + event.body.chars().count())
            .sum::<usize>()
    );
    let started = Instant::now();
    let credential_tag = crate::storage::secrets::get_secret("summary")
        .ok()
        .flatten()
        .map(|s| crate::storage::db::token_hash(&s));
    let key = crate::integrations::content::context_key(
        &settings.summary,
        &settings.output_language,
        &events,
        credential_tag.as_deref().unwrap_or(""),
    );
    let work = crate::integrations::content::run(
        &core.db,
        &attempt,
        &key,
        &settings.output_language,
        &events,
        crate::domain::content::model_chunk_bytes(settings.summary.context_tokens),
        |prompt, input| {
            let core = core.clone();
            let saved = settings.clone();
            let tag = credential_tag.clone();
            async move { checked_content_call(&core, &saved, tag, prompt, input).await }
        },
    );
    let result = services::SUMMARY_ATTEMPT
        .scope(attempt.token.clone(), async {
            tokio::time::timeout(Duration::from_secs(900), work)
                .await
                .unwrap_or_else(|_| Err(SummaryFailure::timeout()))
        })
        .await;
    let guard = core.settings.read().await;
    let result = if guard.output_language != settings.output_language
        || guard.summary.base_url != settings.summary.base_url
        || guard.summary.model != settings.summary.model
        || guard.summary.context_tokens != settings.summary.context_tokens
        || credential_tag
            != crate::storage::secrets::get_secret("summary")
                .ok()
                .flatten()
                .map(|s| crate::storage::db::token_hash(&s))
    {
        Err(SummaryFailure::new(
            FailureKind::Configuration,
            "摘要设置已改变，请手动重试",
        ))
    } else {
        result
    };
    match result {
        Ok(summary) => {
            if core.db.save_summary_attempt(&attempt, summary).await? {
                log::info!(
                    "SUMMARY_ATTEMPT_SUCCEEDED attempt={} elapsed_ms={}",
                    attempt.token,
                    started.elapsed().as_millis()
                );
            } else {
                core.db
                    .fail_summary_attempt(
                        &attempt,
                        SummaryFailure::new(
                            FailureKind::Configuration,
                            "消息或来源设置已改变，请检查后重试",
                        ),
                        now_ms(),
                    )
                    .await?;
            }
        }
        Err(failure) => {
            log::warn!(
                "SUMMARY_ATTEMPT_FAILED attempt={} category={} elapsed_ms={}",
                attempt.token,
                failure.kind.name(),
                started.elapsed().as_millis()
            );
            core.db
                .fail_summary_attempt(&attempt, failure, now_ms())
                .await?;
        }
    }
    Ok(())
}

fn speech_with_welcome(settings: &Settings, welcome: bool, text: &str) -> String {
    if !welcome {
        return text.into();
    }
    let name = settings.salutation.trim();
    let greeting = if settings.output_language == "en" {
        if name.is_empty() {
            "Welcome back.".into()
        } else {
            format!("Welcome back, {name}.")
        }
    } else if name.is_empty() {
        "欢迎回来。".into()
    } else {
        format!("欢迎回来，{name}。")
    };
    format!("{greeting}\n{text}")
}

async fn delivery_loop(core: Arc<Core>) {
    loop {
        if let Err(error) = delivery_tick(&core).await {
            log::warn!(
                "DELIVERY_FAILED category={}",
                super::diagnostics::category(&error)
            );
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

async fn delivery_tick(core: &Arc<Core>) -> Result<(), String> {
    let settings = core.settings.read().await.clone();
    {
        let mut rt = core.runtime.lock().await;
        if rt.refresh.running
            && rt
                .refresh
                .started_at
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(60))
        {
            let pending: Vec<_> = rt.refresh.pending.drain().collect();
            for id in pending {
                rt.refresh.errors.insert(id.clone());
                rt.refresh
                    .results
                    .insert(id, "刷新超时，后台会继续重试".into());
            }
            rt.refresh.completed_at = Some(now_ms());
            rt.refresh.running = false;
        }
        let available = super::core::automatic_block_reason(&settings, &rt).is_none()
            || (rt.manual_batch && !rt.muted && !rt.presence.locked && !rt.user_paused);
        let start_backlog = !available && rt.delivery_available != Some(false);
        rt.delivery_available = Some(available);
        if start_backlog {
            core.db.begin_backlog().await?;
        }
        // A new refresh cannot start between checking its state and freezing membership.
        if available
            && !rt.refresh.running
            && rt.manual_grant.is_none()
            && core.db.backlog_pending().await?
        {
            core.db.prepare_briefings().await?;
        }
        if available && rt.manual_batch && !rt.refresh.running {
            let ids = core
                .db
                .pending_jobs()
                .await?
                .into_iter()
                .map(|j| j.id)
                .collect();
            rt.manual_batch_jobs = ids;
            rt.manual_batch = false;
        }
    }
    let (active, active_generation) = {
        let rt = core.runtime.lock().await;
        (rt.playback.job_id.clone(), rt.generation)
    };
    if let Some(id) = active {
        let job = match core.db.job(&id).await {
            Ok(job) => job,
            Err(_) => {
                core.stop_if_active(&id).await?;
                return Ok(());
            }
        };
        if !core.db.valid_replay(&job).await? {
            core.stop_if_active(&id).await?;
            return Ok(());
        }
        if (job.requires_output_language() && job.output_language != settings.output_language)
            || job.terminal()
            || job.handled
            || (job.kind == "briefing" && !core.db.validate_briefing(&id).await?)
        {
            core.stop_if_active(&id).await?;
            return Ok(());
        }
        let source = core.db.source(&job.source_id).await.ok();
        let mut rt = core.runtime.lock().await;
        if rt.user_paused {
            core.player.pause()?;
            rt.playback.status = "paused".into();
            drop(rt);
            core.db
                .edit_job(&id, |j| {
                    if !j.terminal() {
                        j.status = "paused".into();
                    }
                    Ok(())
                })
                .await?;
            return Ok(());
        }
        let reason = if source.as_ref().is_none_or(|s| !s.enabled) {
            Some("来源已停用或删除".into())
        } else {
            gate(&settings, &rt, &job, false)
        };
        if let Some(reason) = reason {
            drop(rt);
            core.requeue_active(&reason).await?;
            core.db.begin_backlog().await?;
            return Ok(());
        }
        if job.expires_at.is_some_and(|at| at <= now_ms()) {
            drop(rt);
            core.stop_if_active(&id).await?;
            core.db
                .edit_job(&id, |j| {
                    j.status = "expired".into();
                    Ok(())
                })
                .await?;
            return Ok(());
        }
        if rt.playback.status == "paused" {
            if native::snapshot()["locked"].as_bool().unwrap_or(true) {
                return Ok(());
            }
            core.db
                .edit_job(&id, |j| {
                    if j.status == "paused" {
                        j.status = "playing".into();
                    }
                    Ok(())
                })
                .await?;
            if let Err(error) = core.player.resume() {
                drop(rt);
                fail_active(core, &id, active_generation, error).await?;
                return Ok(());
            }
            rt.playback.status = "playing".into();
        }
        drop(rt);
        let player = core.player.clone();
        let audio = match tokio::task::spawn_blocking(move || player.status())
            .await
            .map_err(|e| e.to_string())
            .and_then(|status| status)
        {
            Ok(audio) => audio,
            Err(error) => {
                fail_active(core, &id, active_generation, error).await?;
                return Ok(());
            }
        };
        let mut rt = core.runtime.lock().await;
        if rt.playback.job_id.as_deref() != Some(&id) {
            return Ok(());
        }
        rt.playback.elapsed_ms = audio.position_ms;
        rt.playback.duration_ms = audio.duration_ms;
        if audio.finished {
            let part = rt.speech_part.take();
            rt.playback = Playback::default();
            let finished = if let Some((key, index)) = part {
                core.db.speech_checkpoint(&id, &key, index, false).await?
            } else {
                true
            };
            if finished {
                rt.manual_grant = None;
                rt.manual_batch_jobs.remove(&id);
            }
            drop(rt);
            if finished {
                let _ = core.db.complete_job(&id).await?;
            } else {
                core.db
                    .edit_job(&id, |j| {
                        if !j.terminal() && !j.handled {
                            j.status = "queued".into();
                            j.wait_reason = Some("等待下一语音片段".into());
                        }
                        Ok(())
                    })
                    .await?;
            }
            core.changed();
        }
        return Ok(());
    }
    let mut jobs = core.db.pending_jobs().await?;
    jobs.sort_by_key(|job| (if job.priority == "urgent" { 0 } else { 1 }, job.created_at));
    let manual = core.runtime.lock().await.manual_grant.clone();
    if let Some(id) = manual {
        jobs.sort_by_key(|job| if job.id == id { 0 } else { 1 });
    }
    let backlog_pending = core.db.backlog_pending().await?;
    for job in jobs {
        if !core.db.valid_replay(&job).await? {
            core.db
                .edit_job(&job.id, |j| {
                    j.status = "cancelled".into();
                    j.deleted = true;
                    Ok(())
                })
                .await?;
            continue;
        }
        if job.status != "queued" || job.handled || job.ready_at > now_ms() {
            continue;
        }
        if job.kind == "event"
            && backlog_pending
            && core.runtime.lock().await.manual_grant.as_deref() != Some(&job.id)
        {
            continue;
        }
        if job.kind == "briefing" && !core.db.validate_briefing(&job.id).await? {
            continue;
        }
        if job.expires_at.is_some_and(|at| at <= now_ms()) {
            core.db
                .edit_job(&job.id, |j| {
                    j.status = "expired".into();
                    Ok(())
                })
                .await?;
            continue;
        }
        let Ok(source) = core.db.source(&job.source_id).await else {
            continue;
        };
        if !source.enabled {
            continue;
        }
        if matches!(job.kind.as_str(), "event" | "webhook_batch") && !source.summary_enabled {
            update_wait(
                core,
                &job.id,
                Some("未启用 AI 整理；消息已保留，不自动播报原文".into()),
            )
            .await;
            continue;
        }
        let missing_mail_translation =
            job.kind == "event" && source.kind == "mail" && job.mail_presentations.is_empty();
        if job.requires_output_language()
            && (missing_mail_translation
                || job.output_language != settings.output_language
                || matches!(job.summary_mode.as_deref(), Some("original" | "fallback")))
        {
            if matches!(job.kind.as_str(), "mail_notice" | "mail_review" | "speak") {
                update_wait(core,&job.id,Some("这条播报使用其他语言；切回原语言可继续，邮件回顾也可按当前语言重新检查范围".into())).await;
                continue;
            }
            core.db
                .edit_job(&job.id, |j| {
                    j.wait_reason =
                        Some("摘要语言已改变或尚未整理，请按当前语言重新整理；原文已保留".into());
                    j.status = "pending_summary".into();
                    j.text.clear();
                    j.summary_mode = None;
                    Ok(())
                })
                .await?;
            continue;
        }
        let mut rt = core.runtime.lock().await;
        if let Some(reason) = gate(&settings, &rt, &job, false) {
            drop(rt);
            update_wait(core, &job.id, Some(reason)).await;
            continue;
        }
        if job.text.trim().is_empty() {
            drop(rt);
            fail(core, &job.id, "没有可播报文本".into()).await;
            continue;
        }
        let speech_key = crate::storage::db::token_hash(
            &serde_json::to_string(&(
                &settings.speech,
                &job.text,
                &settings.output_language,
                crate::storage::secrets::get_secret("minimax")
                    .ok()
                    .flatten()
                    .map(|s| crate::storage::db::token_hash(&s)),
            ))
            .map_err(|e| e.to_string())?,
        );
        let body_parts = match crate::domain::content::speech_parts(
            &job.text,
            if settings.output_language == "en" {
                1200
            } else {
                400
            },
        ) {
            Ok(parts) => parts,
            Err(error) => {
                drop(rt);
                fail(core, &job.id, error).await;
                continue;
            }
        };
        let parts = body_parts
            .into_iter()
            .map(|text| crate::domain::content::SpeechPart {
                key: crate::storage::db::token_hash(&format!("{speech_key}:{text}")),
                text,
                welcome: false,
            })
            .collect();
        let welcome = if job.replay_of.is_some() {
            None
        } else {
            rt.welcome_pending
        };
        let plan = core
            .db
            .speech_plan(
                &job.id,
                speech_key.clone(),
                parts,
                welcome.map(|token| {
                    (
                        token,
                        speech_with_welcome(&settings, true, "").trim().to_owned(),
                    )
                }),
            )
            .await?;
        if plan.next >= plan.parts.len() {
            drop(rt);
            let _ = core.db.complete_job(&job.id).await?;
            continue;
        }
        core.db.ensure_playback_run(&job.id).await?;
        let index = plan.next;
        let part = plan.parts[index].clone();
        let generation = rt.generation;
        let claimed = core
            .db
            .edit_job(&job.id, |j| {
                if j.status != "queued" || j.handled {
                    return Ok(false);
                }
                j.status = "synthesizing".into();
                j.error = None;
                j.wait_reason = None;
                Ok(true)
            })
            .await?;
        if !claimed {
            continue;
        }
        rt.playback = Playback {
            job_id: Some(job.id.clone()),
            status: "synthesizing".into(),
            elapsed_ms: 0,
            duration_ms: None,
        };
        rt.speech_part = Some((speech_key.clone(), index));
        drop(rt);
        core.changed();
        let cached = core.db.speech_audio(&job.id, &part.key).await?;
        let cached = if let Some(audio) = cached {
            if rodio::Decoder::new_mp3(std::io::Cursor::new(audio.clone())).is_ok() {
                Some(audio)
            } else {
                core.db.discard_speech_audio(&job.id, &part.key).await?;
                None
            }
        } else {
            None
        };
        let audio = if let Some(audio) = cached {
            audio
        } else {
            match services::synthesize(&settings.speech, &part.text).await {
                Ok(audio) => {
                    if let Err(error) = core
                        .db
                        .cache_speech_audio(&job.id, &part.key, audio.clone())
                        .await
                    {
                        fail_active(core, &job.id, generation, error).await?;
                        return Ok(());
                    }
                    audio
                }
                Err(error) => {
                    fail_active(core, &job.id, generation, error).await?;
                    return Ok(());
                }
            }
        };
        {
            let rt = core.runtime.lock().await;
            if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
                return Ok(());
            }
        }
        let player = core.player.clone();
        let device = settings.output_device.clone();
        let volume = settings.speech.volume;
        let prepared =
            tokio::task::spawn_blocking(move || player.prepare(audio, Some(device), volume))
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result);
        if let Err(error) = prepared {
            fail_active(core, &job.id, generation, error).await?;
            return Ok(());
        }
        if job.kind == "briefing" && !core.db.validate_briefing(&job.id).await? {
            core.stop_if_active(&job.id).await?;
            return Ok(());
        }
        let settings = core.settings.read().await;
        let mut rt = core.runtime.lock().await;
        let latest = core.db.job(&job.id).await?;
        if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
            // This buffer belongs to revoked work; do not requeue a newer control action.
            if rt.playback.job_id.is_none() || rt.playback.job_id.as_deref() == Some(&job.id) {
                core.player.stop_now();
            }
            return Ok(());
        }
        let enabled = core.db.source(&job.source_id).await.is_ok_and(|s| {
            s.enabled
                && (!matches!(latest.kind.as_str(), "event" | "webhook_batch") || s.summary_enabled)
        });
        let reason = if latest.text != job.text || latest.output_language != job.output_language {
            Some("播报内容已更新，等待重新准备".into())
        } else if native::snapshot()["locked"].as_bool().unwrap_or(true) {
            Some("电脑已锁屏或休眠".into())
        } else {
            gate(&settings, &rt, &latest, false)
        };
        if !matches!(latest.status.as_str(), "synthesizing" | "paused")
            || latest.handled
            || !enabled
            || latest.expires_at.is_some_and(|at| at <= now_ms())
            || reason.is_some()
        {
            drop(rt);
            core.requeue_active(reason.as_deref().unwrap_or("播放条件已改变"))
                .await?;
            return Ok(());
        }
        core.db
            .edit_job(&job.id, |j| {
                if !matches!(j.status.as_str(), "synthesizing" | "paused") || j.handled {
                    return Err("播放任务已改变".into());
                }
                j.status = "playing".into();
                j.wait_reason = None;
                Ok(())
            })
            .await?;
        if let Err(error) = core.player.resume() {
            drop(rt);
            fail_active(core, &job.id, generation, error).await?;
            return Ok(());
        }
        rt.playback.status = "playing".into();
        if part.welcome {
            core.db
                .speech_checkpoint(&job.id, &speech_key, index, true)
                .await?;
            if rt.welcome_pending == welcome {
                rt.welcome_pending = None;
            }
        }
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
        let observed_epoch = core.refresh_epoch.load(Ordering::SeqCst);
        let enabled = core.settings.read().await.notifications_enabled;
        native::set_notifications_enabled(enabled);
        let status = tokio::task::spawn_blocking(notifications::access_status)
            .await
            .unwrap_or(
                json!({"available":false,"status":"error","message":"无法读取通知权限","apps":[]}),
            );
        core.runtime.lock().await.notification_access = status.clone();
        if enabled && status["available"].as_bool().unwrap_or(false) {
            if !was_enabled && !first_iteration {
                cursor = now_ms();
            }
            let since = cursor.saturating_sub(2000);
            let result =
                tokio::task::spawn_blocking(move || notifications::collect_since(since)).await;

            match result {
                Ok(Ok(mut items)) => {
                    core.runtime.lock().await.notification_access["message"] =
                        json!("通知检查完成");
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
                                conversation_id: String::new(),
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
        if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
            continue;
        }
        let message = core.runtime.lock().await.notification_access["message"]
            .as_str()
            .unwrap_or("通知检查完成")
            .to_string();
        for source in core
            .db
            .sources()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.kind == "notification")
        {
            core.finish_refresh(
                &source.id,
                message.clone(),
                !matches!(message.as_str(), "通知检查完成" | "已连接"),
                observed_epoch,
            )
            .await;
        }
        core.changed();
        tokio::select! {
            _ = core.refresh_changed.notified() => {},
            _ = tokio::time::sleep(Duration::from_secs(3)) => {},
        }
    }
}

// Keep at most one email worker running for each enabled account source.
async fn mail_manager(core: Arc<Core>) {
    let running = Arc::new(tokio::sync::Mutex::new(HashSet::<String>::new()));
    let mut children = tokio::task::JoinSet::new();
    loop {
        if core.is_stopping() {
            break;
        }
        while children.try_join_next().is_some() {}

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
            core.tasks.spawn_in(&mut children, async move {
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
        let observed_epoch = core.refresh_epoch.load(Ordering::SeqCst);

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
                core.finish_refresh(id, format!("邮箱配置无效：{e}"), true, observed_epoch)
                    .await;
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

        match result {
            Ok(batch) => {
                let validity = batch.cursor.uid_validity;
                let mut ingest_failed = false;
                for message in batch.messages {
                    let identity = match core
                        .db
                        .cache_mail(
                            &crate::domain::mail_review::account(&cfg),
                            &cfg.mailbox,
                            validity,
                            message.clone(),
                        )
                        .await
                    {
                        Ok(key) => key,
                        Err(_) => {
                            ingest_failed = true;
                            break;
                        }
                    };
                    let delivery =
                        match super::live_mail::classify(&core, &source, &cfg, &identity, &message)
                            .await
                        {
                            Ok(value) => value,
                            Err(_) => {
                                ingest_failed = true;
                                break;
                            }
                        };
                    if matches!(delivery, super::live_mail::Delivery::Consumed) {
                        continue;
                    }
                    let (notice, notice_language) = match delivery {
                        super::live_mail::Delivery::Notice(text, language) => {
                            (Some(text), language)
                        }
                        _ => (None, String::new()),
                    };
                    let input = Incoming {
                        mail_notice: notice,
                        notice_language,
                        mail_identity: Some(identity),
                        mail_date: Some(message.date.clone()),
                        title: message.subject,
                        body: format!("发件人：{}\n{}", message.from, message.body),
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
                let warning = batch.warning.is_some();
                let status = batch.warning.unwrap_or_else(|| {
                    if batch.initialized {
                        "已建立新邮件监听，历史邮件不播报".into()
                    } else {
                        "已连接，等待新邮件".into()
                    }
                });
                core.runtime
                    .lock()
                    .await
                    .mail
                    .insert(id.into(), status.clone());
                core.changed();
                backoff = 5;
                if batch.has_more {
                    continue;
                }
                if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
                    continue;
                }
                core.finish_refresh(id, status, warning, observed_epoch)
                    .await;
                let _ = mail::wait_for_change(
                    &cfg,
                    60,
                    core.mail_interrupts.clone(),
                    core.refresh_epoch.clone(),
                    observed_epoch,
                )
                .await;
            }
            Err(e) => {
                core.runtime
                    .lock()
                    .await
                    .mail
                    .insert(id.into(), format!("连接失败：{e}；{backoff} 秒后重试"));
                core.changed();
                if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
                    continue;
                }
                core.finish_refresh(id, format!("检查失败：{e}"), true, observed_epoch)
                    .await;
                let wake = core.refresh_changed.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
                    continue;
                }
                tokio::select! {
                    _ = wake => {},
                    _ = tokio::time::sleep(Duration::from_secs(backoff)) => {},
                }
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

async fn translation_loop(core: Arc<Core>) {
    loop {
        if core.db.pending_summary_work().await.unwrap_or(true) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        if let Ok(jobs) = core.db.translation_jobs().await {
            for job in jobs {
                let settings = core.settings.read().await.clone();
                if job.output_language != settings.output_language {
                    continue;
                }
                let credential = crate::storage::secrets::get_secret("summary")
                    .ok()
                    .flatten()
                    .map(|s| crate::storage::db::token_hash(&s))
                    .unwrap_or_default();
                let config_key = crate::storage::db::token_hash(&format!(
                    "{}:{}:{}:{}:{}:{}",
                    job.content.input_key,
                    settings.output_language,
                    settings.summary.base_url,
                    settings.summary.model,
                    settings.summary.context_tokens,
                    credential
                ));
                let Some(token) = core
                    .db
                    .claim_translation(&job.id, &job.content.input_key, config_key, now_ms())
                    .await
                    .ok()
                    .flatten()
                else {
                    continue;
                };
                let mut current = match core.db.job(&job.id).await {
                    Ok(job) => job,
                    Err(_) => continue,
                };
                current.content.chunk_bytes =
                    crate::domain::content::model_chunk_bytes(settings.summary.context_tokens);
                if let Ok((events, _)) = core.db.summary_events(&current).await {
                    let translation = crate::integrations::content::translate_with(
                        &core.db,
                        &current,
                        &token,
                        &settings.output_language,
                        &events,
                        |prompt, input| {
                            let core = core.clone();
                            let saved = settings.clone();
                            let credential = credential.clone();
                            async move {
                                let check = || async {
                                    let active = core.settings.read().await;
                                    let tag = crate::storage::secrets::get_secret("summary")
                                        .ok()
                                        .flatten()
                                        .map(|s| crate::storage::db::token_hash(&s))
                                        .unwrap_or_default();
                                    active.output_language == saved.output_language
                                        && active.summary.base_url == saved.summary.base_url
                                        && active.summary.model == saved.summary.model
                                        && active.summary.context_tokens
                                            == saved.summary.context_tokens
                                        && tag == credential
                                };
                                if !check().await {
                                    return Err(crate::domain::summary_retry::SummaryFailure::new(
                                        crate::domain::summary_retry::FailureKind::Configuration,
                                        "翻译配置已改变，旧结果已停止",
                                    ));
                                }
                                while core.db.pending_summary_work().await.unwrap_or(true) {
                                    if !check().await {
                                        return Err(crate::domain::summary_retry::SummaryFailure::new(crate::domain::summary_retry::FailureKind::Configuration,"翻译配置已改变"));
                                    }
                                    tokio::time::sleep(Duration::from_secs(1)).await;
                                }
                                let value = services::CONTENT_STAGE
                                    .scope(
                                        "translation".into(),
                                        services::content_json(&saved.summary, prompt, input),
                                    )
                                    .await?;
                                if !check().await {
                                    return Err(crate::domain::summary_retry::SummaryFailure::new(
                                        crate::domain::summary_retry::FailureKind::Configuration,
                                        "翻译配置已改变，旧结果已停止",
                                    ));
                                }
                                Ok(value)
                            }
                        },
                    );
                    let result = match tokio::time::timeout(Duration::from_secs(900), translation)
                        .await
                    {
                        Ok(result) => result,
                        Err(_) => {
                            if let Ok(latest) = core.db.job(&current.id).await {
                                let _=core.db.update_translation(&current.id,&current.content.input_key,&token,latest.mail_presentations,latest.content.translation_done,latest.content.translation_total,Some(("全文翻译达到本轮时间预算，成功片段已保留，请继续未完成翻译".into(),false))).await;
                            }
                            Err(crate::domain::summary_retry::SummaryFailure::new(
                                crate::domain::summary_retry::FailureKind::InvalidResponse,
                                "全文翻译达到本轮时间预算",
                            ))
                        }
                    };
                    if let Err(error) = result {
                        log::warn!("TRANSLATION_STEP_FAILED category={}", error.kind.name());
                    }
                }
                core.changed();
                break;
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn checked_content_call(
    core: &Core,
    saved: &Settings,
    tag: Option<String>,
    prompt: String,
    input: Value,
) -> Result<Value, crate::domain::summary_retry::SummaryFailure> {
    let valid = || async {
        let current = core.settings.read().await;
        let now = crate::storage::secrets::get_secret("summary")
            .ok()
            .flatten()
            .map(|s| crate::storage::db::token_hash(&s));
        current.summary.base_url == saved.summary.base_url
            && current.summary.model == saved.summary.model
            && current.summary.context_tokens == saved.summary.context_tokens
            && current.output_language == saved.output_language
            && now == tag
    };
    if !valid().await {
        return Err(crate::domain::summary_retry::SummaryFailure::new(
            crate::domain::summary_retry::FailureKind::Configuration,
            "摘要服务或语言已改变，旧步骤已停止",
        ));
    }
    let value = services::content_json(&saved.summary, prompt, input).await?;
    if !valid().await {
        return Err(crate::domain::summary_retry::SummaryFailure::new(
            crate::domain::summary_retry::FailureKind::Configuration,
            "摘要服务或语言已改变，旧步骤已停止",
        ));
    }
    Ok(value)
}
#[cfg(test)]
mod camera_resource_tests {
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
}
#[cfg(test)]
mod camera_focus_regressions {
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
    fn activation_without_input_new_work_and_last_work_completion_recalculate_automatic_ownership()
    {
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
}
