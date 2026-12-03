//! Subtitle-only delivery path for caption-only mode and TTS billing fallback.
use super::super::*;
use crate::app::core::Runtime;

fn subtitle_duration_ms(language: &str, text: &str) -> u64 {
    let chars = text.chars().count() as u64;
    if language == "en" {
        (chars.saturating_mul(75) + 3_000).clamp(4_500, 12_000)
    } else {
        (chars.saturating_mul(180) + 3_000).clamp(4_500, 12_000)
    }
}

pub(crate) async fn mark_subtitle_interrupted(core: &Core, job_id: &str) {
    let _ = core
        .db
        .edit_job(job_id, |j| {
            // Only re-queue jobs still actively displaying/synthesizing; never overwrite
            // explicit user actions (`interrupted`, `paused`, `skipped`, etc.).
            if matches!(j.status.as_str(), "playing" | "synthesizing") && !j.handled && !j.deleted {
                j.status = "queued".into();
                j.wait_reason = Some("字幕展示被中断，等待恢复".into());
            }
            Ok(())
        })
        .await;
}

pub(crate) fn release_subtitle_runtime(
    rt: &mut Runtime,
    job_id: &str,
    dismissed_early: bool,
) -> bool {
    let paused = rt.user_paused;
    if rt.caption_job_id.as_deref() == Some(job_id) {
        rt.caption_job_id = None;
    }
    if paused && rt.paused_caption_job_id.is_none() && !dismissed_early {
        rt.paused_caption_job_id = Some(job_id.to_owned());
    }
    rt.clear_manual_grant_for(job_id);
    rt.manual_batch_jobs.remove(job_id);
    paused
}

pub(super) async fn deliver_subtitle_only(
    core: &Arc<Core>,
    settings: &Settings,
    job: &Job,
    notice: &str,
) -> Result<bool, String> {
    if !native::captions_supported() {
        return Ok(false);
    }
    let muted = {
        let rt = core.runtime.lock().await;
        crate::app::core::audio_muted(settings, &rt)
    };
    // Keep the queue slot through the countdown so a burst cannot replace the caption after one second.
    let countdown_delay_ms = if muted { 1_000 } else { 0 };
    let duration_ms = if muted {
        countdown_delay_ms + 5_000
    } else {
        subtitle_duration_ms(&settings.output_language, &job.text)
    };
    let started = Instant::now();
    let presented = native::show_caption(
        &job.id,
        &job.source_name,
        &job.text,
        true,
        Some(notice),
        job.kind == "reminder",
        countdown_delay_ms,
    );
    if !presented {
        return Ok(false);
    }
    {
        let mut rt = core.runtime.lock().await;
        rt.caption_job_id = Some(job.id.clone());
    }
    let notice_owned = notice.to_owned();
    core.db
        .edit_job(&job.id, move |j| {
            if !j.terminal() && !j.handled {
                j.status = "playing".into();
                j.delivery_mode = Some("subtitle_only".into());
                j.error = None;
                j.wait_reason = Some(notice_owned.clone());
            }
            Ok(())
        })
        .await?;
    let _ = core
        .db
        .record_usage(
            "caption".into(),
            "subtitle_only".into(),
            job.text.chars().count() as u64,
            0,
            0,
            0,
        )
        .await;
    core.changed();
    let mut dismissed_early = false;
    while started.elapsed() < Duration::from_millis(duration_ms) {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if core.is_stopping() || native::snapshot()["locked"].as_bool().unwrap_or(true) {
            native::hide_caption();
            {
                let mut rt = core.runtime.lock().await;
                if rt.caption_job_id.as_deref() == Some(&job.id) {
                    rt.caption_job_id = None;
                }
            }
            mark_subtitle_interrupted(core, &job.id).await;
            core.changed();
            return Ok(true);
        }
        let (still_active, user_paused) = {
            let rt = core.runtime.lock().await;
            (
                rt.caption_job_id.as_deref() == Some(&job.id),
                rt.user_paused,
            )
        };
        if !still_active || user_paused {
            dismissed_early = true;
            break;
        }
        if let Ok(latest) = core.db.job(&job.id).await {
            if latest.terminal()
                || latest.handled
                || latest.deleted
                || !matches!(latest.status.as_str(), "playing" | "synthesizing")
            {
                dismissed_early = true;
                break;
            }
        }
    }
    let ended_paused = {
        let mut rt = core.runtime.lock().await;
        release_subtitle_runtime(&mut rt, &job.id, dismissed_early)
    };
    if !dismissed_early && !ended_paused {
        if !muted {
            native::finish_caption(&job.id);
        }
        let _ = core.db.complete_job(&job.id).await?;
    } else if ended_paused {
        let _ = core
            .db
            .edit_job(&job.id, |j| {
                if matches!(j.status.as_str(), "playing" | "synthesizing")
                    && !j.handled
                    && !j.deleted
                {
                    j.status = "paused".into();
                    j.wait_reason = Some("手动暂停".into());
                }
                Ok(())
            })
            .await;
    } else {
        // Ensure a caption interrupted by lock/preemption never stays stuck in `playing` or
        // `synthesizing`, while preserving explicit `interrupted`/`skipped`/`paused` states.
        mark_subtitle_interrupted(core, &job.id).await;
    }
    core.changed();
    Ok(true)
}
