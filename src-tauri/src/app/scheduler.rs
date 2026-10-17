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
pub fn start(core: Arc<Core>) {
    tauri::async_runtime::spawn(presence_loop(core.clone()));
    tauri::async_runtime::spawn(delivery_loop(core.clone()));
    tauri::async_runtime::spawn(summary_loop(core.clone()));
    tauri::async_runtime::spawn(notification_loop(core.clone()));
    tauri::async_runtime::spawn(maintenance_loop(core.clone()));
    tauri::async_runtime::spawn(super::live_sms::run(core.clone()));
    tauri::async_runtime::spawn(mail_manager(core));
}

// Camera observations are only needed after the common input-idle threshold.
fn camera_probe_due(settings: &Settings, rt: &crate::app::core::Runtime, now: Instant) -> bool {
    settings.presence_enabled && settings.camera_assist_enabled && rt.presence.enrolled
        && !rt.presence.locked && !rt.camera_checking
        && rt.presence.identity_storage_error.is_none()
        && !matches!(rt.presence.camera_permission.as_str(), "denied" | "restricted" | "unavailable")
        && rt.presence.idle_seconds >= settings.idle_seconds as f64
        && rt.identity_checked_at.is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(settings.idle_seconds))
}

async fn presence_loop(core: Arc<Core>) {
    let mut previous_idle = f64::INFINITY;
    let mut previous_tick = Instant::now();
    loop {
        let settings = core.settings.read().await.clone();
        let permissions = native::permissions();
        let snapshot = native::snapshot();
        let locked = snapshot["locked"].as_bool().unwrap_or(true);
        let idle = snapshot["idle_seconds"].as_f64().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(f64::INFINITY);
        let now = Instant::now();
        let profile = native::identity_profile_status();
        let mut rt = core.runtime.lock().await;
        let previous_state = rt.presence.state.clone();
        let was_locked = rt.presence.locked;
        let input_changed = !locked && idle + 0.1 < previous_idle + now.duration_since(previous_tick).as_secs_f64();
        if input_changed {
            rt.input_generation = rt.input_generation.wrapping_add(1);
            rt.camera_observation = None;
            rt.identity_checked_at = None;
        }
        rt.presence.locked = locked;
        rt.presence.idle_seconds = if idle.is_finite() { idle } else { 99999.0 };
        rt.presence.camera_permission = permissions.camera;
        rt.presence.accessibility = permissions.accessibility;
        rt.presence.input_monitoring = permissions.input_monitoring;
        rt.camera_preview_active = snapshot["camera_preview_active"].as_bool().unwrap_or(false);
        rt.presence.camera_busy = snapshot["camera_busy"].as_bool().unwrap_or(false);
        rt.presence.microphone_busy = snapshot["microphone_busy"].as_bool().unwrap_or(false);
        rt.presence.microphone_status = snapshot["microphone_status"].as_str().unwrap_or("unsupported").into();
        match profile {
            Ok(samples) => {
                rt.presence.enrolled = samples > 0;
                rt.presence.identity_samples = samples;
                rt.presence.identity_storage_error = None;
            }
            Err(error) => { rt.presence.identity_storage_error = Some(error); }
        }
        let should_probe = camera_probe_due(&settings, &rt, now);
        if locked {
            if !was_locked || previous_state != "locked" {
                invalidate(&mut rt, "locked", "电脑已锁屏或休眠");
                rt.history.lock();
                rt.camera_observation = None;
            }
            rt.presence_basis = "system_lock".into();
        } else if idle < settings.idle_seconds as f64 {
            rt.presence.state = "present".into();
            rt.presence_basis = "input".into();
            rt.presence.reason = "最近有键鼠活动".into();
            rt.away_since = None;
        } else if settings.camera_assist_enabled
            && rt.camera_observation.is_some_and(|(at, owner)| owner && now.saturating_duration_since(at) < Duration::from_secs(settings.idle_seconds)) {
            rt.presence.state = "present".into();
            rt.presence_basis = "camera".into();
            rt.presence.reason = "摄像头确认你仍在电脑前".into();
        } else if (should_probe || rt.camera_checking) && previous_state == "present" {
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
        let blocked = rt.presence.state != "present" && previous_state == "present";
        if !super::live_sms::code_allowed(&settings, &rt) { native::set_sms_codes_allowed(false); }
        drop(rt);
        previous_idle = idle;
        previous_tick = now;
        if blocked || (locked && !was_locked) {
            core.player.stop_now();
            let _ = core.requeue_active("等待你回来后继续播报").await;
            let _ = core.db.begin_backlog().await;
        }
        if returned { core.fire("presence.returned", None, json!({"at":now_ms()})); }
        if should_probe {
            let c = core.clone();
            tauri::async_runtime::spawn(async move { let _ = c.verify("verify").await; });
        }
        core.changed();
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(1)) => {},
            _ = core.refresh_changed.notified() => {},
        }
    }
}

#[cfg(test)]
mod presence_schedule_tests {
    use super::*;
    #[test]
    fn camera_only_runs_after_idle_and_repeats_at_the_same_interval() {
        let mut settings = Settings::default();
        settings.camera_assist_enabled = true;
        let mut rt = crate::app::core::Runtime::default();
        rt.presence.enrolled = true;
        rt.presence.camera_permission = "authorized".into();
        let now = Instant::now();
        rt.presence.idle_seconds = 119.0;
        assert!(!camera_probe_due(&settings, &rt, now));
        rt.presence.idle_seconds = 120.0;
        assert!(camera_probe_due(&settings, &rt, now));
        rt.identity_checked_at = Some(now);
        assert!(!camera_probe_due(&settings, &rt, now + Duration::from_secs(119)));
        assert!(camera_probe_due(&settings, &rt, now + Duration::from_secs(120)));
        rt.presence.locked = true;
        assert!(!camera_probe_due(&settings, &rt, now + Duration::from_secs(121)));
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
    if rt.generation != generation || rt.playback.job_id.as_deref() != Some(id) { return Ok(()); }
    let cancelled = rt.muted || rt.presence.locked
        || *core.mute_intent.lock().unwrap_or_else(|error| error.into_inner())
        || native::snapshot()["locked"].as_bool().unwrap_or(true);
    core.player.stop_now();
    rt.generation = rt.generation.wrapping_add(1);
    rt.playback = Playback::default();
    rt.manual_grant = None;
    core.db.edit_job(id, move |job| {
        if !job.terminal() && !job.handled {
            job.status = if cancelled { "queued" } else { "failed" }.into();
            job.error = if cancelled { None } else { Some(error) };
            job.wait_reason = if cancelled { Some("播放已中断，等待恢复".into()) } else { None };
        }
        Ok(())
    }).await?;
    drop(rt);
    if cancelled { core.db.begin_backlog().await?; }
    core.changed();
    Ok(())
}
async fn summary_loop(core: Arc<Core>) {
    loop {
        if let Err(e) = summary_tick(&core).await {
            log::warn!("SUMMARY_FAILED category={}", super::diagnostics::category(&e));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
// A claimed briefing is summarized from its fixed originals, never from other summaries.
async fn summary_tick(core: &Arc<Core>) -> Result<(), String> {
    if let Some(batch)=core.db.claim_external_batch(now_ms()).await? {
        let mut result=if batch.use_ai {let settings=core.settings.read().await.clone();Some(services::summarize_briefing(&settings.summary,&settings.output_language,&batch.events).await)}else{None};
        let language_guard=core.settings.read().await;
        if result.as_ref().is_some_and(|result|result.as_ref().is_ok_and(|summary|summary.output_language!=language_guard.output_language)) {result=Some(Err("输出语言已改变，等待重新整理".into()));}
        if let Some(job)=core.db.finish_external_batch(batch,result).await?{core.fire("message.received",Some(job.source_id.clone()),json!({"job_id":job.id,"title":job.title,"text":job.original_text}));}
        core.changed();
    }

    let backlog = core.db.backlog_pending().await?;
    for job in core.db.pending_jobs().await? {
        if job.status != "pending_summary" || job.handled || job.ready_at > now_ms() { continue; }
        if backlog && job.kind == "event" && core.runtime.lock().await.manual_grant.as_deref() != Some(&job.id) { continue; }
        if job.kind == "briefing" && !core.db.validate_briefing(&job.id).await? { continue; }
        if job.expires_at.is_some_and(|at| at <= now_ms()) {
            core.db.edit_job(&job.id, |j| { j.status = "expired".into(); Ok(()) }).await?;
            continue;
        }
        if matches!(job.kind.as_str(),"mail_notice"|"mail_review"|"speak") {
            update_wait(core,&job.id,Some("语言已改变，请重新检查邮件或重新发起回顾；不会自动重读原文".into())).await;
            continue;
        }
        let source = match core.db.source(&job.source_id).await {
            Ok(source) if source.enabled => source,
            _ => continue,
        };
        if job.kind != "briefing" && !source.summary_enabled {
            update_wait(core, &job.id, Some("未启用 AI 整理；消息已保留，不自动播报原文".into())).await;
            continue;
        }
        let events: Vec<_> = core.db.job_events(&job).await?.into_iter().filter(|e| !e.handled).collect();
        if events.is_empty() { continue; }
        update_wait(core, &job.id, Some("AI 正在整理消息".into())).await;
        let settings = core.settings.read().await.clone();
        let config = settings.summary.clone();
        let cached=if events.len()==1 {core.db.cached_live_summary(&events[0],&settings.output_language).await?} else {None};
        let result = if let Some(summary)=cached { Ok(summary) } else if config.model.trim().is_empty() {
            Err("请在设置中配置摘要 AI；消息已保留，配置后会重试".into())
        } else if job.kind == "briefing" {
            services::summarize_briefing(&config, &settings.output_language, &events).await
        } else {
            services::summarize(&config, &settings.output_language, &events).await
        };
        match result {
            Ok(summary) => {
                let guard=core.settings.read().await;
                if guard.output_language != settings.output_language { continue; }
                if core.db.save_summary(&job.id, job.event_ids.clone(), summary.text.clone(), summary.covered_event_ids, settings.output_language.clone()).await? {
                    core.fire("summary.ready", Some(job.source_id), json!({"job_id":job.id,"summary":summary.text}));
                }
            }
            Err(error) => {
                core.db.edit_job(&job.id, move |j| {
                    if j.status == "pending_summary" {
                        j.error = Some(error);
                        j.wait_reason = Some("摘要暂不可用，消息已保留并等待重试".into());
                        j.ready_at = now_ms() + 30_000;
                    }
                    Ok(())
                }).await?;
            }
        }
        core.changed();
        return Ok(());
    }
    Ok(())
}

async fn delivery_loop(core: Arc<Core>) {
    loop {
        if let Err(error) = delivery_tick(&core).await { log::warn!("DELIVERY_FAILED category={}", super::diagnostics::category(&error)); }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

async fn delivery_tick(core: &Arc<Core>) -> Result<(), String> {
    let settings = core.settings.read().await.clone();
    {
        let mut rt = core.runtime.lock().await;
        if rt.refresh_running && rt.refresh_started_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(60)) {
            let pending: Vec<_> = rt.refresh_pending.drain().collect();
            for id in pending { rt.refresh_results.insert(id, "刷新超时，后台会继续重试".into()); }
            rt.refresh_running = false;
        }
        let available = super::core::automatic_block_reason(&settings, &rt).is_none()
            || (rt.manual_batch && !rt.muted && !rt.presence.locked && !rt.user_paused);
        let start_backlog = !available && rt.delivery_available != Some(false);
        rt.delivery_available = Some(available);
        if start_backlog { core.db.begin_backlog().await?; }
        // A new refresh cannot start between checking its state and freezing membership.
        if available && !rt.refresh_running && rt.manual_grant.is_none() && core.db.backlog_pending().await? {
            core.db.prepare_briefings().await?;
        }
        if available && rt.manual_batch && !rt.refresh_running {
            let ids = core.db.pending_jobs().await?.into_iter().map(|j| j.id).collect();
            rt.manual_batch_jobs = ids;
            rt.manual_batch = false;
        }
    }
    let (active, active_generation) = { let rt = core.runtime.lock().await; (rt.playback.job_id.clone(), rt.generation) };
    if let Some(id) = active {
        let job = match core.db.job(&id).await { Ok(job) => job, Err(_) => { core.stop_if_active(&id).await?; return Ok(()); } };
        if (job.requires_output_language() && job.output_language != settings.output_language) || job.terminal() || job.handled || (job.kind == "briefing" && !core.db.validate_briefing(&id).await?) {
            core.stop_if_active(&id).await?;
            return Ok(());
        }
        let source = core.db.source(&job.source_id).await.ok();
        let mut rt = core.runtime.lock().await;
        if rt.user_paused {
            core.player.pause()?;
            rt.playback.status = "paused".into();
            drop(rt);
            core.db.edit_job(&id, |j| { if !j.terminal() { j.status = "paused".into(); } Ok(()) }).await?;
            return Ok(());
        }
        let reason = if source.as_ref().is_none_or(|s| !s.enabled) {
            Some("来源已停用或删除".into())
        } else { gate(&settings, &rt, &job, false) };
        if let Some(reason) = reason {
            drop(rt);
            core.requeue_active(&reason).await?;
            core.db.begin_backlog().await?;
            return Ok(());
        }
        if job.expires_at.is_some_and(|at| at <= now_ms()) {
            drop(rt);
            core.stop_if_active(&id).await?;
            core.db.edit_job(&id, |j| { j.status = "expired".into(); Ok(()) }).await?;
            return Ok(());
        }
        if rt.playback.status == "paused" {
            if native::snapshot()["locked"].as_bool().unwrap_or(true) { return Ok(()); }
            core.db.edit_job(&id, |j| { if j.status == "paused" { j.status = "playing".into(); } Ok(()) }).await?;
            if let Err(error) = core.player.resume() {
                drop(rt);
                fail_active(core, &id, active_generation, error).await?;
                return Ok(());
            }
            rt.playback.status = "playing".into();
        }
        drop(rt);
        let player = core.player.clone();
        let audio = match tokio::task::spawn_blocking(move || player.status()).await.map_err(|e| e.to_string()).and_then(|status| status) {
            Ok(audio) => audio,
            Err(error) => {
                fail_active(core, &id, active_generation, error).await?;
                return Ok(());
            }
        };
        let mut rt = core.runtime.lock().await;
        if rt.playback.job_id.as_deref() != Some(&id) { return Ok(()); }
        rt.playback.elapsed_ms = audio.position_ms;
        rt.playback.duration_ms = audio.duration_ms;
        if audio.finished {
            rt.playback = Playback::default();
            rt.manual_grant = None;
            rt.manual_batch_jobs.remove(&id);
            drop(rt);
            if core.db.complete_job(&id).await? {
                core.fire("speech.completed", Some(job.source_id), json!({"job_id":id}));
            }
            core.changed();
        }
        return Ok(());
    }
    let mut jobs = core.db.pending_jobs().await?;
    jobs.sort_by_key(|job| (if job.priority == "urgent" { 0 } else { 1 }, job.created_at));
    let manual = core.runtime.lock().await.manual_grant.clone();
    if let Some(id) = manual { jobs.sort_by_key(|job| if job.id == id { 0 } else { 1 }); }
    let backlog_pending = core.db.backlog_pending().await?;
    for job in jobs {
        if job.status != "queued" || job.handled || job.ready_at > now_ms() { continue; }
        if job.kind == "event" && backlog_pending && core.runtime.lock().await.manual_grant.as_deref() != Some(&job.id) { continue; }
        if job.kind == "briefing" && !core.db.validate_briefing(&job.id).await? { continue; }
        if job.expires_at.is_some_and(|at| at <= now_ms()) {
            core.db.edit_job(&job.id, |j| { j.status = "expired".into(); Ok(()) }).await?;
            continue;
        }
        let Ok(source)=core.db.source(&job.source_id).await else {continue};
        if !source.enabled {continue;}
        if matches!(job.kind.as_str(),"event"|"webhook_batch") && !source.summary_enabled {
            update_wait(core,&job.id,Some("未启用 AI 整理；消息已保留，不自动播报原文".into())).await;
            continue;
        }
        if job.requires_output_language() && (job.output_language != settings.output_language || matches!(job.summary_mode.as_deref(),Some("original"|"fallback"))) {
            if matches!(job.kind.as_str(),"mail_notice"|"mail_review"|"speak") {
                update_wait(core,&job.id,Some("这条播报使用其他语言；切回原语言可继续，邮件回顾也可按当前语言重新检查范围".into())).await;
                continue;
            }
            core.db.edit_job(&job.id, |j| {
                j.wait_reason=Some("摘要语言已改变或尚未整理，请按当前语言重新整理；原文已保留".into());
                j.status="pending_summary".into(); j.text.clear(); j.summary_mode=None;
                Ok(())
            }).await?;
            continue;
        }
        let mut rt = core.runtime.lock().await;
        if let Some(reason) = gate(&settings, &rt, &job, false) {
            drop(rt);
            update_wait(core, &job.id, Some(reason)).await;
            continue;
        }
        if job.text.trim().is_empty() { drop(rt); fail(core, &job.id, "没有可播报文本".into()).await; continue; }
        let generation = rt.generation;
        let claimed = core.db.edit_job(&job.id, |j| {
            if j.status != "queued" || j.handled { return Ok(false); }
            j.status = "synthesizing".into(); j.error = None; j.wait_reason = None;
            Ok(true)
        }).await?;
        if !claimed { continue; }
        rt.playback = Playback { job_id: Some(job.id.clone()), status: "synthesizing".into(), elapsed_ms: 0, duration_ms: None };
        drop(rt);
        core.changed();
        let audio = match services::synthesize(&settings.speech, &job.text).await {
            Ok(audio) => audio,
            Err(error) => {
                fail_active(core, &job.id, generation, error).await?;
                return Ok(());
            }
        };
        {
            let rt = core.runtime.lock().await;
            if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) { return Ok(()); }
        }
        let player = core.player.clone();
        let device = settings.output_device.clone();
        let volume = settings.speech.volume;
        let prepared = tokio::task::spawn_blocking(move || player.prepare(audio, Some(device), volume)).await.map_err(|e| e.to_string()).and_then(|result| result);
        if let Err(error) = prepared {
            fail_active(core, &job.id, generation, error).await?;
            return Ok(());
        }
        if job.kind == "briefing" && !core.db.validate_briefing(&job.id).await? { core.stop_if_active(&job.id).await?; return Ok(()); }
        let settings = core.settings.read().await;
        let mut rt = core.runtime.lock().await;
        let latest = core.db.job(&job.id).await?;
        if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
            // This buffer belongs to revoked work; do not requeue a newer control action.
            if rt.playback.job_id.is_none() || rt.playback.job_id.as_deref() == Some(&job.id) { core.player.stop_now(); }
            return Ok(());
        }
        let enabled = core.db.source(&job.source_id).await.is_ok_and(|s| s.enabled && (!matches!(latest.kind.as_str(),"event"|"webhook_batch") || s.summary_enabled));
        let reason = if latest.text != job.text || latest.output_language != job.output_language {
            Some("播报内容已更新，等待重新准备".into())
        } else if native::snapshot()["locked"].as_bool().unwrap_or(true) {
            Some("电脑已锁屏或休眠".into())
        } else { gate(&settings, &rt, &latest, false) };
        if !matches!(latest.status.as_str(), "synthesizing" | "paused") || latest.handled || !enabled
            || latest.expires_at.is_some_and(|at| at <= now_ms())
            || reason.is_some() {
            drop(rt);
            core.requeue_active(reason.as_deref().unwrap_or("播放条件已改变")).await?;
            return Ok(());
        }
        core.db.edit_job(&job.id, |j| {
            if !matches!(j.status.as_str(), "synthesizing" | "paused") || j.handled { return Err("播放任务已改变".into()); }
            j.status = "playing".into(); j.wait_reason = None;
            Ok(())
        }).await?;
        if let Err(error) = core.player.resume() {
            drop(rt);
            fail_active(core, &job.id, generation, error).await?;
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
        if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch { continue; }
        let message = core.runtime.lock().await.notification_access["message"].as_str().unwrap_or("通知检查完成").to_string();
        for source in core.db.sources().await.unwrap_or_default().into_iter().filter(|s| s.kind == "notification") {
            core.finish_refresh(&source.id, message.clone(), observed_epoch).await;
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
    loop {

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
                core.finish_refresh(id, format!("邮箱配置无效：{e}"), observed_epoch).await;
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
                    let identity=match core.db.cache_mail(&crate::domain::mail_review::account(&cfg),&cfg.mailbox,validity,message.clone()).await {Ok(key)=>key,Err(_)=>{ingest_failed=true;break;}};
                    let delivery=match super::live_mail::classify(&core,&source,&cfg,&identity,&message).await {Ok(value)=>value,Err(_)=>{ingest_failed=true;break;}};
                    if matches!(delivery,super::live_mail::Delivery::Consumed){continue;}
                    let (notice,notice_language)=match delivery{super::live_mail::Delivery::Notice(text,language)=>(Some(text),language),_=>(None,String::new())};
                    let input = Incoming {
                        mail_notice:notice,
                        notice_language,
                        mail_identity:Some(identity),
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
                core.runtime.lock().await.mail.insert(id.into(), status.clone());
                core.changed();
                backoff = 5;
                if batch.has_more {
                    continue;
                }
                if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch { continue; }
                core.finish_refresh(id, status, observed_epoch).await;
                let _ = mail::wait_for_change(&cfg, 60, core.mail_interrupts.clone(), core.refresh_epoch.clone(), observed_epoch).await;
            }
            Err(e) => {
                core.runtime
                    .lock()
                    .await
                    .mail
                    .insert(id.into(), format!("连接失败：{e}；{backoff} 秒后重试"));
                core.changed();
                if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch { continue; }
                core.finish_refresh(id, format!("检查失败：{e}"), observed_epoch).await;
                let wake = core.refresh_changed.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch { continue; }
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
