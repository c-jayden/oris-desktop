//! Prepare local notices or AI summaries under durable, bounded retry attempts.
use super::*;

pub(super) async fn summary_loop(core: Arc<Core>) {
    loop {
        if let Err(e) = summary_tick(&core).await {
            log::warn!(
                "SUMMARY_FAILED category={}",
                crate::app::diagnostics::category(&e)
            );
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
// Local return scripts and sender-only notices are prepared before claiming remaining AI work.
async fn summary_tick(core: &Arc<Core>) -> Result<(), String> {
    if core.db.recover_ai_work().await? {
        core.changed();
    }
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
    for job in core.db.summary_jobs().await? {
        if job.status != "pending_summary" || job.handled || job.ready_at > now_ms() {
            continue;
        }
        if let Some(changed) = core
            .db
            .prepare_return_timeline(&job.id, &core.settings.read().await.output_language)
            .await?
        {
            if changed {
                core.changed();
            }
            continue;
        }
        if core
            .db
            .prepare_notification_notice(&job.id, &core.settings.read().await.output_language)
            .await?
        {
            core.changed();
            continue;
        }
        let source = match core.db.source(&job.source_id).await {
            Ok(source) if source.enabled => source,
            _ => continue,
        };
        let notification_source = source.kind == "notification";
        if backlog
            && !notification_source
            && job.kind == "event"
            && job.summary_retry.attempts == 0
            && job.wait_reason.as_deref() != Some("summary_retry_requested")
            && !core.db.timeline_member(&job.id).await?
        {
            let settings = core.settings.read().await;
            let rt = core.runtime.lock().await;
            if !crate::app::core::summary_bypasses_backlog(
                &settings,
                &rt,
                &job,
                &source,
                native::captions_supported(),
            ) {
                continue;
            }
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
                    crate::app::diagnostics::category(&error)
                );
            }
            core.changed();
        });
    }
    Ok(())
}
// Reclassify uncertain mail, run the resumable content pipeline, then commit only the current attempt.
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
    let work = async {
        if super::classification::recover(
            core,
            &attempt,
            &settings,
            credential_tag.clone(),
            &events,
        )
        .await?
        {
            return Ok(None);
        }
        let current = core.db.job(&attempt.job_id).await?;
        if current.status != "pending_summary"
            || current.summary_retry.attempt_id.as_deref() != Some(&attempt.token)
        {
            return Ok(None);
        }
        let (events, _) = core.db.summary_events(&current).await?;
        if events.is_empty() {
            return Err(SummaryFailure::new(
                FailureKind::InvalidResponse,
                "没有可核实的原始消息，未生成简报",
            ));
        }
        let key = crate::integrations::content::context_key(
            &settings.summary,
            &settings.output_language,
            &events,
            credential_tag.as_deref().unwrap_or(""),
        );
        crate::integrations::content::run_with_style(
            &core.db,
            &attempt,
            &key,
            &settings.output_language,
            &settings.summary.style,
            &events,
            crate::domain::content::model_chunk_bytes(settings.summary.context_tokens),
            |prompt, input| {
                let core = core.clone();
                let saved = settings.clone();
                let tag = credential_tag.clone();
                let event_job = attempt.job_id.clone();
                async move {
                    let current = core.db.job(&event_job).await?;
                    if core.db.job_has_private_notifications(&current).await? {
                        return Err(crate::domain::summary_retry::SummaryFailure::new(
                            crate::domain::summary_retry::FailureKind::Configuration,
                            "通知已改为仅播报发件人，正文整理已停止",
                        ));
                    }
                    checked_content_call(&core, &saved, tag, prompt, input).await
                }
            },
        )
        .await
        .map(Some)
    };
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
        || guard.summary.style != settings.summary.style
        || guard.summary.context_tokens != settings.summary.context_tokens
        || guard.summary.fallback_base_url != settings.summary.fallback_base_url
        || guard.summary.fallback_model != settings.summary.fallback_model
        || guard.summary.fallback_reuse_key != settings.summary.fallback_reuse_key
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
        Ok(None) => {
            core.changed();
        }
        Ok(Some(summary)) => {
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
