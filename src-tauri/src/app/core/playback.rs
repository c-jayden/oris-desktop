//! Explicit message actions and playback eligibility.
use super::*;

impl Core {
    pub async fn job_action(
        self: &Arc<Self>,
        id: String,
        action: String,
        _confirm_private: bool,
    ) -> Result<(), String> {
        let j = self.db.job(&id).await?;
        if j.deleted {
            return Err("记录已删除".into());
        }
        if matches!(
            action.as_str(),
            "play" | "retry" | "replay" | "play_original"
        ) && self.db.timeline_member(&id).await?
        {
            return Err("消息已归入返回简报，请播放该简报".into());
        }
        match action.as_str() {
            "snooze" => {
                if j.kind != "reminder" || j.handled || j.status == "cancelled" {
                    return Err("仅可延后未完成的提醒".into());
                }
                self.stop_if_active(&id).await?;
                let mut rt = self.runtime.lock().await;
                rt.manual_batch_jobs.remove(&id);
                if rt.manual_grant.as_deref() == Some(&id) {
                    rt.manual_grant = None;
                }
                self.db
                    .edit_job(&id, |job| {
                        job.ready_at = now_ms() + 600_000;
                        job.status = "queued".into();
                        job.wait_reason = None;
                        job.error = None;
                        job.speech = Default::default();
                        job.playback_run_id.clear();
                        Ok(())
                    })
                    .await?;
                drop(rt);
            }

            "archive" | "restore" | "delete" => {
                self.db.set_history_visibility(&id, &action).await?;
                if action == "delete" {
                    let active = self.runtime.lock().await.playback.job_id.clone();
                    if let Some(active) = active {
                        if self.db.replay_owner(&active).await?.as_deref() == Some(&id) {
                            self.stop_if_active(&active).await?;
                        }
                    }
                }
            }
            "handled" | "unhandled" => {
                if action == "handled" {
                    self.stop_if_active(&id).await?;
                }
                self.db.mark_handled(&id, action == "handled").await?;
            }
            "cancel" if j.kind == "reminder" => {
                self.stop_if_active(&id).await?;
                self.db
                    .edit_job(&id, |job| {
                        job.status = "cancelled".into();
                        job.wait_reason = None;
                        Ok(())
                    })
                    .await?;
            }
            "cancel" => {
                if self.db.cancel_job(&id).await? {
                    self.stop_if_active(&id).await?;
                }
            }
            "skip" => {
                if j.terminal() {
                    return Ok(());
                }
                self.stop_if_active(&id).await?;
                let status = "skipped".to_string();
                self.db
                    .edit_job(&id, move |j| {
                        j.status = status;
                        j.wait_reason = None;
                        Ok(())
                    })
                    .await?;
            }
            "pause" => {
                self.player_action("pause").await?;
            }
            "play_original" => {
                let mut rt = self.runtime.lock().await;
                if self.db.job_has_private_notifications(&j).await? {
                    return Err("此应用仅播报发件人；如需朗读正文，请先关闭该选项".into());
                }
                if j.kind != "event" {
                    return Err("请从原消息中选择播放原文".into());
                }
                if native::snapshot()["locked"].as_bool().unwrap_or(true) {
                    return Err("请先解锁电脑".into());
                }
                if rt.playback.job_id.is_some() {
                    return Err("请先结束当前播放".into());
                }
                if j.original_text.chars().count() > 10000 {
                    return Err("原文超过手动播报预算，完整正文已保留；请使用简报与详细要点".into());
                }
                // An explicit raw read is a separate utterance; it never consumes a briefing.
                let source = self.db.source("local-ui").await?;
                if self.is_stopping() {
                    return Err("Service is stopping".into());
                }
                // The runtime guard fences source-policy changes. Do not call
                // Core::ingest here: it takes settings after runtime, opposite
                // to the settings-save lock order. Exact speech never merges.
                let (raw, fresh) = self
                    .db
                    .ingest(
                        source,
                        Incoming {
                            text: j.original_text.clone(),
                            title: format!("原文 · {}", j.title),
                            ..Default::default()
                        },
                        "speak".into(),
                        None,
                        0,
                    )
                    .await?;
                if fresh {
                    self.changed();
                }
                if self
                    .db
                    .source(&j.source_id)
                    .await
                    .is_ok_and(|source| source.kind == "notification")
                {
                    let ids = j.event_ids.clone();
                    self.db
                        .edit_job(&raw.id, move |job| {
                            job.event_ids = ids;
                            Ok(())
                        })
                        .await?;
                }
                rt.manual_grant = Some(raw.id);
                rt.user_paused = false;
            }
            "play" | "replay" => {
                if !self.db.notification_playback_allowed(&j).await? {
                    return Err("此应用已改为仅播报发件人，旧正文播报不可重播".into());
                }
                let locked = native::snapshot()
                    .get("locked")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                if locked {
                    return Err("请先解锁电脑".into());
                }
                if j.handled && action == "play" {
                    return Err("事项已处理，请使用重播".into());
                }
                if j.requires_output_language()
                    && !j.text.is_empty()
                    && j.output_language != self.settings.read().await.output_language
                {
                    return Err(
                        "这条摘要的语言与当前设置不同，请重新整理；原文仍可查看或明确选择播放原文"
                            .into(),
                    );
                }
                // Resume unfinished work on its original ID so completion also consumes
                // briefing membership. Historical replays are separate utterances.
                let resume_original = !j.handled
                    && !j.terminal()
                    && (j.kind == "briefing"
                        || j.text.is_empty()
                        || (!j.speech.parts.is_empty() && j.speech.next < j.speech.parts.len()));
                if (action == "replay" || j.terminal()) && !resume_original {
                    if j.text.trim().is_empty() {
                        return Err("摘要尚未生成，请重试摘要或明确选择播放原文".into());
                    }
                    let rt = self.runtime.lock().await;
                    if rt.playback.job_id.is_some() {
                        return Err("请先结束当前播放再重播".into());
                    }
                    drop(rt);
                    let replay = self.db.enqueue_replay(&id).await?;
                    let mut rt = self.runtime.lock().await;
                    if native::snapshot()
                        .get("locked")
                        .and_then(Value::as_bool)
                        .unwrap_or(true)
                    {
                        return Err("请先解锁电脑".into());
                    }
                    rt.manual_grant = Some(replay.id);
                    rt.user_paused = false;
                    drop(rt);
                    self.changed();
                    return Ok(());
                }
                let mut rt = self.runtime.lock().await;
                if rt
                    .playback
                    .job_id
                    .as_ref()
                    .is_some_and(|active| active != &id)
                {
                    return Err("已有内容正在播放，请先暂停或结束".into());
                }

                self.db
                    .edit_job(&id, move |j| {
                        if j.handled {
                            return Err("事项已处理，请使用重播".into());
                        }
                        j.status = if j.text.is_empty()
                            && matches!(j.kind.as_str(), "event" | "briefing")
                        {
                            "pending_summary"
                        } else {
                            "queued"
                        }
                        .into();
                        j.error = None;
                        j.wait_reason = None;
                        j.expires_at = None;
                        j.ready_at = now_ms();
                        j.merge_until = now_ms();
                        Ok(())
                    })
                    .await?;
                rt.manual_grant = Some(id.clone());
                rt.user_paused = false;
                drop(rt);
            }
            "retry" => {
                self.db.retry_job(&id, now_ms()).await?;
            }
            _ => return Err("未知任务操作".into()),
        }
        // Cancelling an original can invalidate the aggregate currently speaking.
        let active_id = self.runtime.lock().await.playback.job_id.clone();
        if let Some(active_id) = active_id {
            let active = self.db.job(&active_id).await?;
            if active.kind == "briefing" && !self.db.validate_briefing(&active_id).await? {
                self.stop_if_active(&active_id).await?;
            }
        }
        self.changed();
        Ok(())
    }
    pub async fn stop_if_active(&self, id: &str) -> Result<(), String> {
        let mut rt = self.runtime.lock().await;
        if rt.caption_job_id.as_deref() == Some(id) {
            rt.caption_job_id = None;
            native::hide_caption();
        }
        if rt.playback.job_id.as_deref() == Some(id) {
            self.player.stop()?;
            native::hide_caption();
            rt.generation = rt.generation.wrapping_add(1);
            rt.playback = Playback::default();
            rt.manual_grant = None;
            rt.user_paused = false;
        }
        Ok(())
    }
    // Stop the current audio and put unfinished work back in the queue.
    pub async fn requeue_active(&self, reason: &str) -> Result<(), String> {
        self.player.stop_now();
        native::hide_caption();
        let mut rt = self.runtime.lock().await;
        rt.caption_job_id = None;
        let id = rt.playback.job_id.clone();
        rt.generation = rt.generation.wrapping_add(1);
        rt.playback = Playback::default();
        // Pausing while synthesis is in flight must survive the late result.
        if !rt.user_paused {
            rt.manual_grant = None;
        }
        drop(rt);
        if let Some(id) = id {
            let reason = reason.to_string();
            self.db
                .edit_job(&id, move |j| {
                    if !j.terminal() && !j.handled {
                        j.status = "queued".into();
                        j.wait_reason = Some(reason);
                        j.ready_at = now_ms();
                    }
                    Ok(())
                })
                .await?;
        }
        self.changed();
        Ok(())
    }
    // Apply player controls to the shared player, not to a separate UI-only player.
    pub async fn player_action(&self, action: &str) -> Result<(), String> {
        let mut rt = self.runtime.lock().await;
        let id = rt.playback.job_id.clone();
        match action {
            "pause" => {
                rt.user_paused = true;
                self.player.pause()?;
                native::hide_caption();
                rt.playback.status = "paused".into();
            }
            "resume" => {
                rt.user_paused = false;
            }
            "stop" | "skip" => {
                self.player.stop()?;
                native::hide_caption();
                rt.caption_job_id = None;
                rt.generation = rt.generation.wrapping_add(1);
                rt.playback = Playback::default();
                rt.manual_grant = None;
                rt.user_paused = false;
            }
            _ => return Err("未知播放操作".into()),
        };
        drop(rt);
        if let Some(id) = id {
            match action {
                "pause" => {
                    self.db
                        .edit_job(&id, |j| {
                            j.status = "paused".into();
                            j.wait_reason = Some("手动暂停".into());
                            Ok(())
                        })
                        .await?;
                }
                "stop" | "skip" => {
                    let status = if action == "skip" {
                        "skipped"
                    } else {
                        "interrupted"
                    }
                    .to_string();
                    self.db
                        .edit_job(&id, move |j| {
                            j.status = status;
                            j.wait_reason = None;
                            Ok(())
                        })
                        .await?;
                }
                _ => {}
            }
        }
        self.changed();
        Ok(())
    }
    pub async fn toggle_playback_pause(&self) -> Result<(), String> {
        let (has_active, paused) = {
            let rt = self.runtime.lock().await;
            (
                rt.playback.job_id.is_some(),
                rt.user_paused || rt.playback.status == "paused",
            )
        };
        if paused {
            self.player_action("resume").await
        } else if has_active {
            self.player_action("pause").await
        } else {
            Ok(())
        }
    }
    pub async fn replay_last_spoken(self: &Arc<Self>) -> Result<(), String> {
        if self.runtime.lock().await.playback.job_id.is_some() {
            return Err("已有内容正在播放，请先暂停或结束".into());
        }
        let Some(id) = self.db.last_completed_spoken_job().await? else {
            return Err("暂无可重听的播报记录".into());
        };
        self.job_action(id, "replay".into(), false).await
    }
}
// Automatic delivery does not depend on history protection or camera identity caches.
pub fn automatic_block_reason(settings: &Settings, rt: &Runtime) -> Option<String> {
    automatic_block_reason_with_quiet_bypass(settings, rt, false)
}

fn automatic_block_reason_with_quiet_bypass(
    settings: &Settings,
    rt: &Runtime,
    bypass_quiet: bool,
) -> Option<String> {
    if rt.presence.locked {
        return Some("电脑已锁屏或休眠".into());
    }
    if rt.presence.output_muted || settings.speech.volume <= 0.0 {
        return Some("系统或播报音量已静音，等待恢复声音".into());
    }
    if rt.muted || settings.muted {
        return Some("已静音，消息继续积累".into());
    }
    if config::temp_mute_active(settings, now_ms()) {
        return Some("已临时静音，消息继续积累".into());
    }
    if rt.user_paused {
        return Some("手动暂停".into());
    }
    if !settings.presence_enabled {
        return Some("自动播报未开启，可手动播放".into());
    }
    if !bypass_quiet && config::quiet_now(settings) {
        return Some("勿扰时段，消息继续积累".into());
    }
    if settings.pause_during_meetings && rt.presence.microphone_busy {
        return Some("麦克风正在使用，会议保护中".into());
    }
    if settings.pause_during_camera && rt.presence.camera_busy {
        return Some("摄像头正在被其他应用使用，会议保护中".into());
    }
    if settings.respect_system_focus && rt.presence.focus_active {
        return Some("系统专注模式已开启，消息继续积累".into());
    }
    if settings.require_headphones {
        if settings.output_device != "default" && !rt.presence.output_device_available {
            return Some("指定音频设备未连接，等待接入耳机后播报".into());
        }
        if settings.output_device == "default" && rt.presence.output_builtin_speaker {
            return Some("当前为本机外放扬声器，等待接入耳机后播报".into());
        }
    }
    if rt.presence.state != "present" {
        return Some(rt.presence.reason.clone());
    }
    None
}

/// Determine whether a queued job should be delivered as a non-activating pure-subtitle capsule.
/// Hard non-audio gates (lock, away, quiet hours, Focus, manual mode, user pause) are NEVER bypassed.
pub fn subtitle_fallback_notice(
    settings: &Settings,
    rt: &Runtime,
    billing_blocked: bool,
) -> Option<String> {
    if settings.caption_mode == "off"
        || rt.stopping
        || rt.presence.locked
        || rt.user_paused
        || !settings.presence_enabled
        || config::quiet_now(settings)
        || (settings.respect_system_focus && rt.presence.focus_active)
        || rt.presence.state != "present"
    {
        return None;
    }
    if billing_blocked {
        return Some("语音余额或额度不足，已切换为纯字幕显示".into());
    }
    if settings.caption_mode == "when_muted_or_unavailable" {
        let audio_blocked = rt.muted
            || settings.muted
            || config::temp_mute_active(settings, now_ms())
            || rt.presence.output_muted
            || settings.speech.volume <= 0.0
            || (settings.pause_during_meetings && rt.presence.microphone_busy)
            || (settings.pause_during_camera && rt.presence.camera_busy)
            || (settings.require_headphones
                && ((settings.output_device != "default" && !rt.presence.output_device_available)
                    || (settings.output_device == "default"
                        && rt.presence.output_builtin_speaker)));
        if audio_blocked {
            return Some("当前静音或处于防打扰保护，已切换为纯字幕显示".into());
        }
    }
    None
}
pub fn gate(settings: &Settings, rt: &Runtime, job: &Job, legacy_private: bool) -> Option<String> {
    gate_with_quiet_bypass(settings, rt, job, legacy_private, false)
}

pub fn gate_for_source(
    settings: &Settings,
    rt: &Runtime,
    job: &Job,
    source: &Source,
) -> Option<String> {
    let bypass_quiet = job.priority == "urgent"
        && source
            .config
            .get("vip_bypass_quiet")
            .and_then(serde_json::Value::as_bool)
            == Some(true);
    gate_with_quiet_bypass(settings, rt, job, false, bypass_quiet)
}

fn gate_with_quiet_bypass(
    settings: &Settings,
    rt: &Runtime,
    job: &Job,
    _legacy_private: bool,
    bypass_quiet: bool,
) -> Option<String> {
    if rt.stopping {
        return Some("后台正在停止".into());
    }
    if job.kind == "mail_review"
        && crate::domain::spoken::validate_length(&job.text, &settings.output_language, 3).is_err()
    {
        return Some("旧汇总过长，请重新检查范围并整理".into());
    }

    if job.requires_output_language()
        && (job.output_language != settings.output_language
            || matches!(job.summary_mode.as_deref(), Some("original" | "fallback")))
    {
        return Some("摘要语言或整理状态已改变，等待重新整理".into());
    }
    if rt.presence.locked {
        return Some("电脑已锁屏或休眠".into());
    }
    if rt.presence.output_muted || settings.speech.volume <= 0.0 {
        return Some("系统或播报音量已静音，等待恢复声音".into());
    }
    if rt.muted || settings.muted {
        return Some("已静音，消息继续积累".into());
    }
    if config::temp_mute_active(settings, now_ms()) {
        return Some("已临时静音，消息继续积累".into());
    }
    if rt.user_paused {
        return Some("手动暂停".into());
    }
    if rt.manual_grant.as_deref() == Some(&job.id) {
        return None;
    }
    if job.replay_of.is_some() {
        return Some("重播等待手动继续".into());
    }
    if rt.manual_batch_jobs.contains(&job.id) {
        return None;
    }
    automatic_block_reason_with_quiet_bypass(settings, rt, bypass_quiet)
}
