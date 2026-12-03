//! Mail setup, mail review workflows, SMS access checks, and reading-points actions.
use super::App;
use crate::{domain::model::*, platform::native, storage::secrets};
use serde_json::{json, Value};

pub async fn mail_setup(
    core: App<'_>,
    draft: Source,
    password: String,
    save: bool,
) -> Result<crate::app::mail_setup::Outcome, String> {
    core.require_history_unlocked().await?;
    crate::app::mail_setup::authorize_mode(
        &draft.id,
        save,
        crate::storage::config::environment_value("ORIS_IMAP_HOST"),
    )?;
    if save && !password.trim().is_empty() {
        if let Some(old) = core
            .db
            .sources()
            .await?
            .into_iter()
            .find(|s| s.id == draft.id)
        {
            let c: MailConfig =
                serde_json::from_value(old.config).map_err(|_| "现有邮箱配置无效")?;
            #[cfg(all(target_os = "macos", feature = "isolated-release"))]
            if crate::storage::env_file::global()?.origin(&c.secret_env) == Some("process_env") {
                return Err("授权码由启动环境提供，请在启动环境中修改".into());
            }
        }
    }
    let id = draft.id.clone();
    let enabled = draft.enabled;
    let result = crate::app::mail_setup::run(
        &core.db,
        draft,
        password,
        save,
        crate::integrations::mail::password,
        secrets::set_secret,
        |config, secret| async move {
            crate::integrations::mail::test_with_secret(&config, secret).await
        },
        || core.credentials_changed(true),
    )
    .await?;
    if result.activated {
        core.runtime.lock().await.mail.insert(
            id.clone(),
            if enabled {
                "配置已验证，等待新连接"
            } else {
                "已停用"
            }
            .into(),
        );
    }
    if result.activated && !enabled && core.revoke_source_output(&id).await.is_err() {
        log::warn!("MAIL_DISABLE_OUTPUT_PENDING; details redacted");
    }
    if result.saved {
        core.changed();
    }
    Ok(result)
}

pub async fn plan_mail_review(
    core: App<'_>,
    source_id: String,
    from: String,
    through: String,
) -> Result<crate::app::mail_review::PlanOutcome, String> {
    crate::app::mail_review::plan(&core, source_id, from, through).await
}

pub async fn start_mail_review(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    let config = core.settings.read().await.summary.clone();
    if !crate::integrations::services::review_missing(
        &config,
        secrets::get_secret("summary").ok().flatten().is_some(),
    )
    .is_empty()
    {
        return Err("请先在AI摘要设置中填写有效服务地址、模型与可用密钥".into());
    }
    core.db.queue_review(&id).await?;
    core.changed();
    let owned = core.inner().clone();
    core.spawn_background(async move {
        crate::app::mail_review::execute(owned, id).await;
    });
    Ok(())
}

pub async fn get_mail_reviews(core: App<'_>) -> Result<Vec<Value>, String> {
    core.require_history_unlocked().await?;
    let mut rows = core.db.review_history().await?;
    let mut output = Vec::new();
    for row in &mut rows {
        let (total, done, failed) = core.db.review_counts(&row.id).await?;
        row.total = total;
        row.completed = done;
        row.failed = failed;
        if row.state == "completed" && done < total {
            row.state = if done + failed < total {
                "interrupted"
            } else {
                "partial"
            }
            .into();
        }
        let mut value = serde_json::to_value(&row).map_err(|_| "回顾状态无法读取")?;
        let delivery = core.db.review_delivery_view(&row.id).await?;
        value["analysis_started"] = json!(true);
        value["scope_id"] = json!(core.db.review_scope(&row.id).await?);
        value["summary_job"] = json!(delivery.as_ref().map(|(id, _)| id));
        value["summary_status"] = json!(delivery.as_ref().map(|(_, status)| status));
        value["header_only"] = json!(core.db.review_limited_count(&row.id).await?);
        value["can_summarize"] = json!(core.db.review_can_summarize(&row.id).await?);
        output.push(value);
    }
    core.require_history_unlocked().await?;
    Ok(output)
}

pub async fn get_mail_review_items(
    core: App<'_>,
    id: String,
    before: Option<u32>,
    category: Option<String>,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let mut items = core.db.review_page(&id, before, category.clone()).await?;
    let missing: Vec<_> = items
        .iter()
        .take(50)
        .filter(|i| i.header.is_none() && i.body_state != "missing")
        .map(|i| i.uid)
        .collect();
    if !missing.is_empty() {
        let run = core.db.review(&id).await?;
        if let Err(error) =
            crate::app::mail_review::ensure_headers(&core, &run, missing.clone()).await
        {
            for uid in missing {
                let key = crate::domain::mail_review::identity(
                    &run.account,
                    &run.mailbox,
                    run.uid_validity,
                    uid,
                );
                core.db
                    .set_review_body(&id, &key, Err(format!("标题读取失败：{error}")))
                    .await?;
            }
        }
        items = core.db.review_page(&id, before, category).await?;
    }
    let more = items.len() > 50;
    items.truncate(50);
    let next = if more {
        items.last().map(|i| i.uid)
    } else {
        None
    };
    for item in &mut items {
        item.message = None;
    }
    core.require_history_unlocked().await?;
    Ok(json!({"items":items,"next":next}))
}

pub async fn cancel_mail_review(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.db.cancel_review(&id).await?;
    core.changed();
    Ok(())
}

pub async fn get_mail_review_body(
    core: App<'_>,
    id: String,
    uid: u32,
) -> Result<crate::domain::mail_review::ReviewItem, String> {
    crate::app::mail_review::load_body(&core, id, uid).await
}

pub async fn enqueue_mail_review_summary(core: App<'_>, id: String) -> Result<String, String> {
    core.require_history_unlocked().await?;
    if let Some(job) = core.db.review_delivery(&id).await? {
        if let Some(operation) = crate::app::context::operation_id() {
            core.db
                .link_operation(&operation, "job", &job, "result")
                .await?;
        }
        return Ok(job);
    }
    if !core.db.review_can_summarize(&id).await? {
        return Err("仍有未完成项或没有可用结果，暂不能生成汇总".into());
    }
    let run = core.db.review(&id).await?;
    let source = core
        .db
        .source(&run.source_id)
        .await
        .map_err(|_| "原邮箱来源已删除，不能补入队列")?;
    core.require_history_unlocked().await?;
    core.db.finalize_review(run, source.sensitivity).await?;
    let job = core
        .db
        .review_delivery(&id)
        .await?
        .ok_or("汇总未生成，请检查回顾状态")?;
    core.changed();
    Ok(job)
}

pub async fn replay_mail_review_summary(
    core: App<'_>,
    id: String,
    request_id: String,
) -> Result<String, String> {
    core.require_history_unlocked().await?;
    let settings = core.settings.read().await;
    if core.db.review(&id).await?.output_language != settings.output_language {
        return Err("这次回顾使用其他语言，请按当前语言重新检查日期范围".into());
    }
    if core.runtime.lock().await.presence.locked {
        return Err("请先解锁电脑".into());
    }
    let job = core.db.replay_review_summary(&id, &request_id).await?;
    let mut rt = core.runtime.lock().await;
    rt.manual_grant = Some(job.clone());
    rt.user_paused = false;
    drop(rt);
    core.changed();
    Ok(job)
}

pub async fn reuse_mail_review_results(core: App<'_>, id: String) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let run = core.db.reuse_review_results(&id).await?;
    let mut value = serde_json::to_value(run).map_err(|_| "结果暂不可读")?;
    value["analysis_started"] = json!(true);
    value["reused"] = json!(true);
    value["scope_id"] = json!(core.db.review_scope(&id).await?);
    core.changed();
    Ok(value)
}

pub async fn recheck_sms(core: App<'_>) -> Result<(), String> {
    // Metadata-only capability checks must also work before unlocking history.
    let status = tokio::task::spawn_blocking(crate::platform::sms::cached_access_status)
        .await
        .map_err(|_| "短信权限检查失败")?;
    let mut rt = core.runtime.lock().await;
    let status = crate::platform::sms::merge_probe_status(&rt.sms_access, status);
    if status["available"] != true {
        native::set_sms_codes_allowed(false);
    }
    rt.sms_access = status;
    drop(rt);
    core.changed();
    Ok(())
}

pub async fn save_sms_topics(
    core: App<'_>,
    source_id: String,
    topics: Vec<String>,
) -> Result<Source, String> {
    core.require_history_unlocked().await?;
    core.save_sms_topics(&source_id, topics).await
}

pub async fn get_mail_original(
    core: App<'_>,
    job_id: String,
    event_id: String,
) -> Result<crate::integrations::mail::MailMessage, String> {
    crate::app::mail_review::load_original(&core, job_id, event_id).await
}

pub async fn recover_mail_summary(
    core: App<'_>,
    job_id: String,
    event_id: String,
) -> Result<crate::integrations::mail::MailMessage, String> {
    crate::app::mail_review::recover_original(&core, job_id, event_id).await
}

pub async fn retry_full_translation(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.db.retry_translation(&id).await?;
    core.changed();
    Ok(())
}

pub async fn get_summary_evidence(
    core: App<'_>,
    id: String,
    event_id: String,
) -> Result<crate::domain::model::EventRecord, String> {
    core.require_history_unlocked().await?;
    let job = core.db.job(&id).await?;
    let (events, _) = core.db.summary_events(&job).await?;
    let event = events
        .into_iter()
        .find(|event| event.id == event_id)
        .ok_or("消息不属于此播报记录")?;
    core.require_history_unlocked().await?;
    Ok(event)
}

pub async fn prepare_reading_points(core: App<'_>, id: String, retry: bool) -> Result<(), String> {
    core.require_history_unlocked().await?;
    let mut job = core.db.job(&id).await?;
    let settings = core.settings.read().await.clone();
    job.content.chunk_bytes =
        crate::domain::content::model_chunk_bytes(settings.summary.context_tokens);
    let credential = secrets::get_secret("summary")?
        .map(|s| crate::storage::db::token_hash(&s))
        .unwrap_or_default();
    let key = crate::integrations::reading::key(&job, &settings, &credential);
    let Some(token) = core
        .db
        .claim_reading(&id, key.clone(), settings.output_language.clone(), retry)
        .await?
    else {
        return Ok(());
    };
    let core = core.inner().clone();
    let worker = core.clone();
    core.clone().spawn_background(async move {
        let core = worker;
        static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let work = async {
            let waiting = SLOTS.acquire();
            tokio::pin!(waiting);
            let _permit = loop {
                tokio::select! {
                    permit = &mut waiting => break permit.map_err(|_| "要点服务不可用")?,
                    _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {
                        if !core.db.touch_reading(&id, &key, &token).await? {
                            return Err("要点任务已更新".to_string());
                        }
                    }
                }
            };
            let (events, _) = core.db.summary_events(&job).await?;
            crate::integrations::reading::derive(
                &core.db,
                &job,
                &key,
                &token,
                &events,
                &settings.output_language,
                |prompt, input| {
                    let core = core.clone();
                    let saved = settings.clone();
                    let credential = credential.clone();
                    let trace = token.clone();
                    let reading_id = id.clone();
                    async move {
                        while core.db.pending_summary_work().await.unwrap_or(true) {
                            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        }
                        let active = core.settings.read().await.clone();
                        let now = secrets::get_secret("summary")?
                            .map(|s| crate::storage::db::token_hash(&s))
                            .unwrap_or_default();
                        if active.summary.base_url != saved.summary.base_url
                            || active.summary.model != saved.summary.model
                            || active.output_language != saved.output_language
                            || credential != now
                        {
                            return Err("要点设置已改变，请重新打开要点".into());
                        }
                        let current = core.db.job(&reading_id).await?;
                        if core.db.job_has_private_notifications(&current).await? {
                            return Err("此应用仅播报发件人，正文整理已停止".into());
                        }
                        crate::integrations::services::SUMMARY_ATTEMPT
                            .scope(
                                trace,
                                crate::integrations::services::CONTENT_STAGE.scope(
                                    "reading_points".into(),
                                    crate::integrations::services::content_json(
                                        &saved.summary,
                                        prompt,
                                        input,
                                    ),
                                ),
                            )
                            .await
                            .map_err(|e| e.message)
                    }
                },
            )
            .await
        };
        let result = tokio::time::timeout(std::time::Duration::from_secs(900), work)
            .await
            .unwrap_or_else(|_| Err("要点整理达到本轮时间预算，成功步骤已缓存".into()));
        let latest = core.db.job(&id).await;
        let active = core.settings.read().await.clone();
        let credential = secrets::get_secret("summary")
            .ok()
            .flatten()
            .map(|s| crate::storage::db::token_hash(&s))
            .unwrap_or_default();
        let result = if latest
            .is_ok_and(|job| crate::integrations::reading::key(&job, &active, &credential) == key)
        {
            result
        } else {
            Err("来源或设置已改变，旧要点结果已停止".into())
        };
        let _ = core.db.finish_reading(&id, &key, &token, result).await;
        core.changed();
    });
    core.changed();
    Ok(())
}
