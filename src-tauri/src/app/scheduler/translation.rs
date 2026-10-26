//! Translate original mail separately from speech preparation, reusing completed body fragments.
use super::*;

pub(super) async fn translation_loop(core: Arc<Core>) {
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
                            let privacy_job = current.clone();
                            async move {
                                let check = || async {
                                    let active = core.settings.read().await;
                                    let tag = crate::storage::secrets::get_secret("summary")
                                        .ok()
                                        .flatten()
                                        .map(|s| crate::storage::db::token_hash(&s))
                                        .unwrap_or_default();
                                    !core
                                        .db
                                        .job_has_private_notifications(&privacy_job)
                                        .await
                                        .unwrap_or(true)
                                        && active.output_language == saved.output_language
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
