//! Explicit message actions and playback eligibility.
use super::*;

impl Core {
    pub(crate) async fn remind_from_caption(
        self: &Arc<Self>,
        id: &str,
        at: i64,
    ) -> Result<(), String> {
        let now = now_ms();
        if at <= now || at > now + 366 * 86_400_000 {
            return Err("请选择未来一年内的提醒时间".into());
        }
        let job = self.db.job(id).await?;
        if job.deleted || !self.db.notification_playback_allowed(&job).await? {
            return Err("当前无法设置提醒".into());
        }
        if job.kind == "reminder" {
            return self.snooze_until(id, at).await;
        }
        let source = self.db.source("local-ui").await?;
        self.ingest(
            source,
            Incoming {
                title: job.title,
                text: job.text,
                reminder_at: Some(at),
                ..Default::default()
            },
            "reminder",
            Some(format!("caption-reminder:{id}:{at}")),
        )
        .await?;
        Ok(())
    }

    async fn snooze_until(&self, id: &str, at: i64) -> Result<(), String> {
        self.stop_if_active(id).await?;
        let mut rt = self.runtime.lock().await;
        rt.manual_batch_jobs.remove(id);
        rt.clear_manual_grant_for(id);
        self.db
            .edit_job(id, move |job| {
                if job.kind != "reminder" || job.deleted || job.handled || job.status == "cancelled"
                {
                    return Err("仅可延后未完成的提醒".into());
                }
                job.ready_at = at;
                job.status = "queued".into();
                job.wait_reason = None;
                job.error = None;
                job.speech = Default::default();
                job.playback_run_id.clear();
                Ok(())
            })
            .await?;
        drop(rt);
        self.changed();
        Ok(())
    }

    pub async fn job_action(
        self: &Arc<Self>,
        id: String,
        action: String,
        _confirm_private: bool,
    ) -> Result<(), String> {
        if let Some(request) = action.strip_prefix("caption-time:") {
            let (token, selection) = request.split_once(':').ok_or("无效的提醒时间")?;
            let mut rt = self.runtime.lock().await;
            if !rt
                .caption_time_picker
                .as_ref()
                .is_some_and(|(job, nonce)| job == &id && nonce == token)
            {
                return Err("提醒时间选择已过期".into());
            }
            if selection != "cancel" {
                let at = selection.parse().map_err(|_| "无效的提醒时间")?;
                drop(rt);
                self.remind_from_caption(&id, at).await?;
                rt = self.runtime.lock().await;
            }
            if rt
                .caption_time_picker
                .as_ref()
                .is_some_and(|(_, nonce)| nonce == token)
            {
                rt.caption_time_picker = None;
            }
            drop(rt);
            self.changed();
            return Ok(());
        }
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
                self.snooze_until(&id, now_ms() + 600_000).await?;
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
                rt.paused_caption_job_id = None;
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
                    rt.paused_caption_job_id = None;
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
                rt.paused_caption_job_id = None;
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
        if rt.paused_caption_job_id.as_deref() == Some(id) {
            rt.paused_caption_job_id = None;
        }
        if rt.playback.job_id.as_deref() == Some(id) {
            self.player.stop()?;
            native::hide_caption();
            rt.generation = rt.generation.wrapping_add(1);
            rt.playback = Playback::default();
            rt.clear_manual_grant_for(id);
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
        let caption_id = rt.caption_job_id.clone();
        let paused_caption_id = rt.paused_caption_job_id.clone();
        let mut resume_caption_id: Option<String> = None;
        let subtitle_only_active = caption_id
            .clone()
            .filter(|cid| id.as_deref() != Some(cid.as_str()));
        match action {
            "pause" => {
                rt.user_paused = true;
                self.player.pause()?;
                native::hide_caption();
                rt.playback.status = "paused".into();
                if let Some(cap_id) = subtitle_only_active.clone() {
                    rt.caption_job_id = None;
                    rt.paused_caption_job_id = Some(cap_id);
                }
            }
            "resume" => {
                rt.user_paused = false;
                resume_caption_id = rt.paused_caption_job_id.take();
            }
            "stop" | "skip" => {
                self.player.stop()?;
                native::hide_caption();
                rt.caption_job_id = None;
                if id.is_none() {
                    rt.paused_caption_job_id = None;
                }
                rt.generation = rt.generation.wrapping_add(1);
                rt.playback = Playback::default();
                rt.manual_grant = None;
                rt.user_paused = false;
            }
            _ => return Err("未知播放操作".into()),
        };
        drop(rt);
        if let Some(id) = &id {
            match action {
                "pause" => {
                    self.db
                        .edit_job(id, |j| {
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
                        .edit_job(id, move |j| {
                            j.status = status;
                            j.wait_reason = None;
                            Ok(())
                        })
                        .await?;
                }
                _ => {}
            }
        }
        // Handle pure subtitle-only jobs across pause, resume, stop, and skip so they never
        // auto-complete while paused or get re-queued after an explicit stop/skip.
        match action {
            "pause" => {
                if let Some(cap_id) = subtitle_only_active {
                    let _ = self
                        .db
                        .edit_job(&cap_id, |j| {
                            if !j.terminal() && !j.handled && !j.deleted {
                                j.status = "paused".into();
                                j.wait_reason = Some("手动暂停".into());
                            }
                            Ok(())
                        })
                        .await;
                }
            }
            "resume" => {
                if let Some(cap_id) = resume_caption_id {
                    let _ = self
                        .db
                        .edit_job(&cap_id, |j| {
                            if j.status == "paused" && !j.handled && !j.deleted {
                                j.status = "queued".into();
                                j.wait_reason = None;
                                j.ready_at = now_ms();
                            }
                            Ok(())
                        })
                        .await;
                    self.delivery_wake.notify_one();
                }
            }
            "stop" | "skip" => {
                // Only target a paused/active pure-subtitle job when no active audio playback
                // job was already the target of this stop/skip, so one action affects at most one job.
                let target_cap = if id.is_some() {
                    None
                } else {
                    subtitle_only_active.or(paused_caption_id)
                };
                if let Some(cap_id) = target_cap {
                    let status = if action == "skip" {
                        "skipped"
                    } else {
                        "interrupted"
                    }
                    .to_string();
                    let _ = self
                        .db
                        .edit_job(&cap_id, move |j| {
                            if !j.terminal() && !j.handled && !j.deleted {
                                j.status = status;
                                j.wait_reason = None;
                            }
                            Ok(())
                        })
                        .await;
                }
            }
            _ => {}
        }
        self.changed();
        Ok(())
    }
    pub async fn toggle_playback_pause(&self) -> Result<(), String> {
        let (has_active, paused) = {
            let rt = self.runtime.lock().await;
            (
                rt.playback.job_id.is_some()
                    || rt.caption_job_id.is_some()
                    || rt.paused_caption_job_id.is_some(),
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
        {
            let rt = self.runtime.lock().await;
            let history_locked = if crate::app::context::active_session_id().is_some() {
                rt.history.is_locked()
            } else {
                rt.presence.locked || !rt.history.is_unlocked_for_local_shortcut()
            };
            if history_locked {
                return Err("请先解锁历史消息".into());
            }
            if rt.playback.job_id.is_some() {
                return Err("已有内容正在播放，请先暂停或结束".into());
            }
        }
        let Some(id) = self.db.last_completed_spoken_job().await? else {
            return Err("暂无可重听的播报记录".into());
        };
        self.job_action(id, "replay".into(), false).await
    }
}

#[cfg(test)]
mod caption_reminder_tests {
    use super::*;

    #[tokio::test]
    async fn ordinary_caption_creates_one_reminder_and_reminder_is_rescheduled_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::new_for_test(dir.path()).await;
        let speech = core.submit_speech("Caption fixture".into()).await.unwrap();
        let at = now_ms() + 300_000;
        assert!(core
            .remind_from_caption(&speech.id, at - 600_000)
            .await
            .is_err());
        core.remind_from_caption(&speech.id, at).await.unwrap();
        core.remind_from_caption(&speech.id, at).await.unwrap();
        let reminders = core.db.reminders().await.unwrap();
        assert_eq!(reminders.len(), 1);
        assert_eq!(reminders[0].ready_at, at);
        assert_eq!(reminders[0].text, speech.text);
        core.remind_from_caption(&reminders[0].id, at + 600_000)
            .await
            .unwrap();
        let updated = core.db.reminders().await.unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].ready_at, at + 600_000);
    }
}
