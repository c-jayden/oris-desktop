//! Advance queued speech through eligibility checks, synthesis, and playback checkpoints.
mod active;
mod prefetch;
mod subtitle;

use super::*;
use active::tick_active_playback;
#[cfg(test)]
use prefetch::await_inflight_prefetch;
use prefetch::{spawn_next_part_prefetch, take_inflight_receiver, wait_inflight_receiver};
use subtitle::deliver_subtitle_only;
#[cfg(test)]
pub(crate) use subtitle::{mark_subtitle_interrupted, release_subtitle_runtime};

#[cfg(test)]
pub(super) fn speech_account_fingerprint(settings: &Settings) -> String {
    services::speech_account_fingerprint_with(settings, crate::storage::secrets::get_secret)
}

pub(crate) fn speech_cache_scope_matches(
    expected_settings: &Settings,
    expected_account_fp: &str,
    live: &services::SpeechRequestAuth,
) -> bool {
    live.account_fingerprint == expected_account_fp
        && live.settings.output_language == expected_settings.output_language
        && serde_json::to_string(&live.settings.speech).ok()
            == serde_json::to_string(&expected_settings.speech).ok()
}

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
        if core.is_stopping() {
            break;
        }
        let progressed = match delivery_tick(&core).await {
            Ok(progressed) => progressed,
            Err(error) => {
                log::warn!(
                    "DELIVERY_FAILED category={}",
                    crate::app::diagnostics::category(&error)
                );
                false
            }
        };
        let wait = next_delivery_sleep(&core, progressed).await;
        tokio::select! {
            _ = core.delivery_wake.notified() => {}
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

pub(super) async fn next_delivery_sleep(core: &Arc<Core>, progressed: bool) -> Duration {
    let active_playback = {
        let rt = core.runtime.lock().await;
        rt.playback.job_id.is_some() || rt.caption_job_id.is_some()
    };
    if active_playback {
        return Duration::from_millis(250);
    }
    let now = now_ms();
    let mut next_due = match core.db.next_delivery_wake_ms().await {
        Ok(value) => value,
        Err(error) => {
            log::warn!(
                "DELIVERY_WAKE_QUERY_FAILED category={}",
                crate::app::diagnostics::category(&error)
            );
            None
        }
    };
    let muted_until = core.settings.read().await.muted_until;
    if let Some(until) = muted_until {
        if until > now {
            next_due = Some(next_due.map_or(until, |cur| cur.min(until)));
        }
    }
    match next_due {
        // Only poll quickly when the previous tick made progress; otherwise all due
        // jobs are currently gated, so wait for `delivery_wake` (or 5s fallback).
        Some(due) if due <= now => Duration::from_millis(if progressed { 250 } else { 5_000 }),
        Some(due) => Duration::from_millis(((due - now) as u64).clamp(100, 5_000)),
        None => Duration::from_millis(5_000),
    }
}

async fn delivery_tick(core: &Arc<Core>) -> Result<bool, String> {
    let mut progressed = false;
    if core.db.emit_reminders(now_ms()).await? > 0 {
        core.changed();
        progressed = true;
    }
    let settings = core.settings.read().await.clone();
    if settings.muted_until.is_some_and(|until| until <= now_ms()) {
        let _ = core.update_settings(json!({"muted_until": null})).await;
        progressed = true;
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
    if let Some(id) = active {
        tick_active_playback(core, &settings, id, active_generation).await?;
        return Ok(true);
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
        if job.kind == "event"
            && (backlog_pending || (timeline_pending && job.priority != "urgent"))
        {
            let rt = core.runtime.lock().await;
            if !crate::app::core::job_bypasses_backlog(
                &settings,
                &rt,
                &job,
                &source,
                native::captions_supported(),
            ) {
                continue;
            }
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
                update_wait(
                    core,
                    &job.id,
                    Some("这条播报使用其他语言；切回原语言可继续，邮件回顾也可按当前语言重新检查范围".into()),
                )
                .await;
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
        let current_account_fp = core.speech_account_fingerprint().await;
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
        let billing_blocked = rt
            .tts_billing_blocked
            .as_ref()
            .is_some_and(|(fp, _)| fp == &current_account_fp);
        if let Some(reason) = crate::app::core::gate_for_source(&settings, &rt, &job, &source) {
            let subtitle_notice = if native::captions_supported() {
                crate::app::core::subtitle_fallback_notice(&settings, &rt, billing_blocked)
            } else {
                None
            };
            drop(rt);
            if let Some(notice) = subtitle_notice {
                if deliver_subtitle_only(core, &settings, &job, &notice).await? {
                    return Ok(true);
                }
            }
            update_wait(core, &job.id, Some(reason)).await;
            continue;
        }
        if billing_blocked {
            let notice = rt
                .tts_billing_blocked
                .as_ref()
                .map(|(_, reason)| reason.clone())
                .unwrap_or_else(|| "语音余额或额度不足，已切换为纯字幕显示".into());
            let subtitle_notice = if native::captions_supported() {
                crate::app::core::subtitle_fallback_notice(&settings, &rt, true)
            } else {
                None
            };
            drop(rt);
            if subtitle_notice.is_some()
                && deliver_subtitle_only(core, &settings, &job, &notice).await?
            {
                return Ok(true);
            }
            update_wait(core, &job.id, Some(notice)).await;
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
                &current_account_fp,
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
        // Grab any in-flight prefetch receiver BEFORE checking DB so a prefetch that
        // finishes between the DB miss and the in-flight check can never trigger duplicate synthesis.
        let inflight_rx = take_inflight_receiver(core, &job.id, &part.key);
        let mut cached = core.db.speech_audio(&job.id, &part.key).await?;
        if cached.is_none() {
            if let Some(rx) = inflight_rx {
                if let Some(prefetched) = wait_inflight_receiver(rx).await {
                    let _ = core
                        .db
                        .cache_speech_audio(&job.id, &part.key, prefetched.clone())
                        .await;
                    cached = Some(prefetched);
                }
            }
            if cached.is_none() {
                cached = core.db.speech_audio(&job.id, &part.key).await?;
            }
        }
        let mut prepared = None;
        if let Some(audio) = cached {
            {
                let rt = core.runtime.lock().await;
                if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
                    return Ok(true);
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
                    return Ok(true);
                }
            }
        }
        if prepared.is_none() {
            // Re-verify active playback ownership after awaiting prefetch so a job skipped
            // during a failed prefetch never triggers redundant foreground TTS synthesis.
            {
                let rt = core.runtime.lock().await;
                if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
                    return Ok(true);
                }
            }
            // Atomically snapshot live TTS endpoint + secret under `settings_control` right before
            // foreground synthesis (including after awaiting a failed prefetch) so rotating summary
            // or OpenAI TTS credentials mid-flight can never send a new key to an old URL.
            let speech_auth = match core.snapshot_speech_auth().await {
                Ok(auth) => auth,
                Err(error) => {
                    fail_active(core, &job.id, generation, error.message).await?;
                    return Ok(true);
                }
            };
            if !speech_cache_scope_matches(&settings, &current_account_fp, &speech_auth) {
                // Language, speech settings, or TTS account/gateway rotated while waiting on
                // prefetch: requeue so the next tick regenerates `speech_key` and `part.key`
                // instead of writing new audio under the previous configuration's cache key.
                core.requeue_active("语音设置或凭据已更新，等待重新准备")
                    .await?;
                return Ok(true);
            }
            let attempted_account_fp = speech_auth.account_fingerprint.clone();
            let audio = match services::synthesize_with_auth(
                &speech_auth,
                &speech_auth.settings.output_language,
                &part.text,
            )
            .await
            {
                Ok(audio) => {
                    if let Err(error) = core
                        .db
                        .cache_speech_audio(&job.id, &part.key, audio.clone())
                        .await
                    {
                        fail_active(core, &job.id, generation, error).await?;
                        return Ok(true);
                    }
                    audio
                }
                Err(error) if error.is_billing() => {
                    let billing_notice = error.message.clone();
                    let active_account_fp = core.speech_account_fingerprint().await;
                    #[derive(PartialEq, Eq)]
                    enum BillingOutcome {
                        Stale,
                        RequeueRotated,
                        SubtitleFallback,
                        FailJob,
                    }
                    let outcome = {
                        let mut rt = core.runtime.lock().await;
                        let same_attempt = rt.generation == generation
                            && rt.playback.job_id.as_deref() == Some(&job.id);
                        if !same_attempt {
                            BillingOutcome::Stale
                        } else if active_account_fp != attempted_account_fp {
                            // User rotated API key or switched TTS endpoint while this request was
                            // in flight: never fail/downgrade the job for the superseded account.
                            BillingOutcome::RequeueRotated
                        } else {
                            rt.tts_billing_blocked =
                                Some((attempted_account_fp, billing_notice.clone()));
                            if native::captions_supported()
                                && crate::app::core::subtitle_fallback_notice(&settings, &rt, true)
                                    .is_some()
                            {
                                rt.playback = Playback::default();
                                rt.speech_part = None;
                                BillingOutcome::SubtitleFallback
                            } else {
                                // Preserve rt.playback so fail_active matches this attempt and marks DB status failed.
                                BillingOutcome::FailJob
                            }
                        }
                    };
                    match outcome {
                        BillingOutcome::Stale => {}
                        BillingOutcome::RequeueRotated => {
                            core.requeue_active("语音凭据已更新，等待重新合成").await?;
                        }
                        BillingOutcome::SubtitleFallback => {
                            if !deliver_subtitle_only(core, &settings, &job, &billing_notice)
                                .await?
                            {
                                fail(core, &job.id, billing_notice).await;
                            }
                        }
                        BillingOutcome::FailJob => {
                            fail_active(core, &job.id, generation, billing_notice).await?;
                        }
                    }
                    return Ok(true);
                }
                Err(error) => {
                    fail_active(core, &job.id, generation, error.message).await?;
                    return Ok(true);
                }
            };
            {
                let rt = core.runtime.lock().await;
                if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
                    return Ok(true);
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
                return Ok(true);
            }
        }
        if job.kind == "briefing" && !core.db.validate_briefing(&job.id).await? {
            core.stop_if_active(&job.id).await?;
            return Ok(true);
        }
        let settings = core.settings.read().await;
        let mut rt = core.runtime.lock().await;
        let latest = core.db.job(&job.id).await?;
        if !core.db.notification_playback_allowed(&latest).await? {
            drop(rt);
            core.stop_if_active(&job.id).await?;
            return Ok(true);
        }
        if rt.generation != generation || rt.playback.job_id.as_deref() != Some(&job.id) {
            // This buffer belongs to revoked work; do not requeue a newer control action.
            if rt.playback.job_id.is_none() || rt.playback.job_id.as_deref() == Some(&job.id) {
                core.player.stop_now();
            }
            return Ok(true);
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
            crate::app::core::gate_for_source(&settings, &rt, &latest, &source)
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
            return Ok(true);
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
            return Ok(true);
        }
        rt.playback.status = "playing".into();
        let show_live_caption = settings.caption_mode == "always"
            && !rt.presence.locked
            && rt.presence.state == "present";
        if part.welcome {
            core.db
                .speech_checkpoint(&job.id, &speech_key, index, true)
                .await?;
            if rt.welcome_pending == welcome {
                rt.welcome_pending = None;
            }
        }
        let next_part = plan.parts.get(index + 1).cloned();
        let prefetch_settings = settings.clone();
        drop(rt);
        drop(settings);
        if show_live_caption && native::captions_supported() {
            let _ = native::show_caption(
                &job.id,
                &job.source_name,
                &part.text,
                false,
                None,
                job.kind == "reminder",
                0,
            );
        }
        if let Some(next_part) = next_part {
            let prefetch_account_fp = core.speech_account_fingerprint().await;
            spawn_next_part_prefetch(
                core,
                prefetch_settings,
                prefetch_account_fp,
                job.id.clone(),
                generation,
                next_part,
            );
        }
        core.changed();
        return Ok(true);
    }
    Ok(progressed)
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

    #[tokio::test]
    async fn inflight_prefetch_coalesces_foreground_waiter_without_double_synthesis() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::new_for_test(dir.path()).await;
        let key = prefetch::inflight_key("job-42", "part-1");
        let (tx, rx) = tokio::sync::watch::channel(None);
        core.speech_inflight.lock().unwrap().insert(key.clone(), rx);

        let waiter_core = core.clone();
        let waiter =
            tokio::spawn(
                async move { await_inflight_prefetch(&waiter_core, "job-42", "part-1").await },
            );
        tokio::task::yield_now().await;
        tx.send(Some(Ok(b"MP3-BYTES".to_vec()))).unwrap();
        core.speech_inflight.lock().unwrap().remove(&key);

        let received = waiter.await.unwrap();
        assert_eq!(received.as_deref(), Some(&b"MP3-BYTES"[..]));
    }

    #[test]
    fn speech_account_fingerprint_distinguishes_endpoints_under_same_openai_provider() {
        let mut a = Settings::default();
        a.speech.provider = "openai".into();
        a.speech.openai.reuse_summary_credentials = false;
        a.speech.openai.base_url = "https://tts-a.example/v1".into();

        let mut b = a.clone();
        b.speech.openai.base_url = "https://tts-b.example/v1".into();

        assert_ne!(
            speech_account_fingerprint(&a),
            speech_account_fingerprint(&b)
        );

        let mut c = a.clone();
        c.speech.openai.reuse_summary_credentials = true;
        c.summary.base_url = "https://summary-gateway.example/v1".into();
        assert_ne!(
            speech_account_fingerprint(&a),
            speech_account_fingerprint(&c)
        );
    }

    #[tokio::test]
    async fn update_wait_reason_skips_redundant_writes_and_delivery_sleep_avoids_busy_spin() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::new_for_test(dir.path()).await;
        let source = core.db.source("local-ui").await.unwrap();
        let job = core
            .ingest(
                source,
                Incoming {
                    text: "Queued announcement".into(),
                    ..Default::default()
                },
                "speak",
                None,
            )
            .await
            .unwrap();

        assert!(core
            .db
            .update_wait_reason(&job.id, Some("已静音".into()))
            .await
            .unwrap());
        assert!(!core
            .db
            .update_wait_reason(&job.id, Some("已静音".into()))
            .await
            .unwrap());
        assert!(core
            .db
            .update_wait_reason(&job.id, Some("定时勿扰".into()))
            .await
            .unwrap());

        // When a due job exists but delivery tick did not progress (gate-blocked),
        // sleep 5s (waiting on delivery_wake) instead of spinning every 250ms.
        assert_eq!(
            next_delivery_sleep(&core, false).await,
            Duration::from_secs(5)
        );
        assert_eq!(
            next_delivery_sleep(&core, true).await,
            Duration::from_millis(250)
        );
    }

    #[tokio::test]
    async fn subtitle_interruption_transitions_synthesizing_job_back_to_queued() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::new_for_test(dir.path()).await;
        let source = core.db.source("local-ui").await.unwrap();
        let job = core
            .ingest(
                source,
                Incoming {
                    text: "Billing fallback subtitle".into(),
                    ..Default::default()
                },
                "speak",
                None,
            )
            .await
            .unwrap();
        core.db
            .edit_job(&job.id, |j| {
                j.status = "synthesizing".into();
                Ok(())
            })
            .await
            .unwrap();

        subtitle::mark_subtitle_interrupted(&core, &job.id).await;
        let updated = core.db.job(&job.id).await.unwrap();
        assert_eq!(updated.status, "queued");
        assert!(updated
            .wait_reason
            .as_deref()
            .unwrap_or("")
            .contains("字幕展示被中断"));
    }
}
