//! Monitor and advance an active in-flight audio playback utterance.
use super::super::*;

pub(super) async fn tick_active_playback(
    core: &Arc<Core>,
    settings: &Settings,
    id: String,
    active_generation: u64,
) -> Result<(), String> {
    let job = match core.db.job(&id).await {
        Ok(job) => job,
        Err(_) => {
            core.stop_if_active(&id).await?;
            return Ok(());
        }
    };
    if !core.db.notification_playback_allowed(&job).await? || !core.db.valid_replay(&job).await? {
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
    let reason = match source.as_ref() {
        None => Some("来源已停用或删除".into()),
        Some(src) if !src.enabled => Some("来源已停用或删除".into()),
        Some(src) => crate::app::core::gate_for_source(settings, &rt, &job, src),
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
            rt.clear_manual_grant_for(&id);
            rt.manual_batch_jobs.remove(&id);
        }
        drop(rt);
        if finished {
            native::finish_caption(&id);
            let _ = core
                .db
                .edit_job(&id, |j| {
                    if j.delivery_mode.is_none() {
                        j.delivery_mode = Some("audio".into());
                    }
                    Ok(())
                })
                .await;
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
    Ok(())
}
