//! Advance queued speech through eligibility checks, synthesis and playback checkpoints.
use super::*;

fn source_allows_speech(source: &Source, kind: &str) -> bool {
    source.enabled
        && (!matches!(kind, "event" | "webhook_batch")
            || source.summary_enabled
            || crate::domain::notification_policy::sender_only(source))
}

pub(super) fn speech_with_welcome(settings: &Settings, welcome: bool, text: &str) -> String {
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

pub(super) async fn delivery_loop(core: Arc<Core>) {
    loop {
        if let Err(error) = delivery_tick(&core).await {
            log::warn!(
                "DELIVERY_FAILED category={}",
                crate::app::diagnostics::category(&error)
            );
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

async fn delivery_tick(core: &Arc<Core>) -> Result<(), String> {
    if core.db.emit_reminders(now_ms()).await? > 0 {
        core.changed();
    }
    let settings = core.settings.read().await.clone();
    if settings.muted_until.is_some_and(|until| until <= now_ms()) {
        let _ = core.update_settings(json!({"muted_until": null})).await;
    }
    let settings = core.settings.read().await.clone();
    core.runtime.lock().await.presence.output_muted = native::snapshot()["output_muted"]
        .as_bool()
        .unwrap_or(false);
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
        let available = crate::app::core::automatic_block_reason(&settings, &rt).is_none()
            || (rt.manual_batch
                && !rt.muted
                && !rt.presence.locked
                && !rt.presence.output_muted
                && settings.speech.volume > 0.0
                && !rt.user_paused);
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
                .filter(|job| job.kind != "reminder" || job.ready_at <= now_ms())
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
    // An active utterance is rechecked before the worker considers another queued job.
    if let Some(id) = active {
        let job = match core.db.job(&id).await {
            Ok(job) => job,
            Err(_) => {
                core.stop_if_active(&id).await?;
                return Ok(());
            }
        };
        if !core.db.notification_playback_allowed(&job).await?
            || !core.db.valid_replay(&job).await?
        {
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
            if let Err(error) = core.player.resume(settings.duck_other_audio) {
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
    // Select the next eligible job only after handling the current playback state.
    let mut jobs = core.db.pending_jobs().await?;
    jobs.sort_by_key(|job| (if job.priority == "urgent" { 0 } else { 1 }, job.created_at));
    let manual = core.runtime.lock().await.manual_grant.clone();
    if let Some(id) = manual {
        jobs.sort_by_key(|job| if job.id == id { 0 } else { 1 });
    }
    let backlog_pending = core.db.backlog_pending().await?;
    let timeline_pending = core.db.return_batch_pending().await?;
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
            && (backlog_pending || (timeline_pending && job.priority != "urgent"))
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
        if !source_allows_speech(&source, &job.kind) {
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
        if !core.db.notification_playback_allowed(&job).await? {
            drop(rt);
            if core
                .db
                .prepare_notification_notice(&job.id, &settings.output_language)
                .await?
            {
                core.changed();
            } else {
                update_wait(
                    core,
                    &job.id,
                    Some("此应用仅播报发件人，正文播报已停止".into()),
                )
                .await;
            }
            continue;
        }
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
                crate::storage::secrets::get_secret(settings.speech.credential())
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
                if j.status != "queued" || j.handled || j.ready_at > now_ms() {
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
        let mut prepared = None;
        if let Some(audio) = cached {
            {
                let rt = core.runtime.lock().await;
                if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
                    return Ok(());
                }
            }
            let player = core.player.clone();
            let device = settings.output_device.clone();
            let volume = settings.speech.volume;
            match tokio::task::spawn_blocking(move || player.prepare(audio, Some(device), volume))
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result)
            {
                Ok(ok) => prepared = Some(ok),
                Err(error) if error.contains("invalid MP3") => {
                    core.db.discard_speech_audio(&job.id, &part.key).await?;
                }
                Err(error) => {
                    fail_active(core, &job.id, generation, error).await?;
                    return Ok(());
                }
            }
        }
        if prepared.is_none() {
            let audio =
                match services::synthesize(&settings.speech, &settings.output_language, &part.text)
                    .await
                {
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
            let result =
                tokio::task::spawn_blocking(move || player.prepare(audio, Some(device), volume))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|result| result);
            if let Err(error) = result {
                fail_active(core, &job.id, generation, error).await?;
                return Ok(());
            }
        }
        if job.kind == "briefing" && !core.db.validate_briefing(&job.id).await? {
            core.stop_if_active(&job.id).await?;
            return Ok(());
        }
        let settings = core.settings.read().await;
        let mut rt = core.runtime.lock().await;
        let latest = core.db.job(&job.id).await?;
        if !core.db.notification_playback_allowed(&latest).await? {
            drop(rt);
            core.stop_if_active(&job.id).await?;
            return Ok(());
        }
        if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
            // This buffer belongs to revoked work; do not requeue a newer control action.
            if rt.playback.job_id.is_none() || rt.playback.job_id.as_deref() == Some(&job.id) {
                core.player.stop_now();
            }
            return Ok(());
        }
        let enabled = core
            .db
            .source(&job.source_id)
            .await
            .is_ok_and(|source| source_allows_speech(&source, &latest.kind));
        let sys = native::snapshot();
        let reason = if latest.text != job.text || latest.output_language != job.output_language {
            Some("播报内容已更新，等待重新准备".into())
        } else if sys["output_muted"].as_bool().unwrap_or(false) {
            Some("系统或播报音量已静音，等待恢复声音".into())
        } else if sys["locked"].as_bool().unwrap_or(true) {
            Some("电脑已锁屏或休眠".into())
        } else {
            gate(&settings, &rt, &latest, false)
        };
        if !matches!(latest.status.as_str(), "synthesizing" | "paused")
            || latest.handled
            || latest.ready_at > now_ms()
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
        if let Err(error) = core.player.resume(settings.duck_other_audio) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_policy_allows_sender_announcements_without_ai_at_both_speech_gates() {
        let mut source: Source = serde_json::from_value(serde_json::json!({
            "id":"chat", "name":"Chat", "kind":"notification", "enabled":true,
            "summary_enabled":false, "sensitivity":"normal", "token_hint":null,
            "created_at":1, "config":{}
        }))
        .unwrap();
        assert!(!source_allows_speech(&source, "event"));
        source.config["sender_only"] = true.into();
        assert!(source_allows_speech(&source, "event"));
        source.enabled = false;
        assert!(!source_allows_speech(&source, "event"));
        source.enabled = true;
        source.kind = "webhook".into();
        assert!(!source_allows_speech(&source, "webhook_batch"));
        source.summary_enabled = true;
        assert!(source_allows_speech(&source, "webhook_batch"));
    }
}
