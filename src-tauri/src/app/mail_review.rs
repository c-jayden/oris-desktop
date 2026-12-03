// Coordinate historical mail review, on-demand original reads and explicit summary recovery.
use crate::{
    app::core::Core,
    domain::{
        mail_review::{account, identity, ReviewRun},
        model::{now_ms, MailConfig},
    },
    integrations::{mail, services},
};
use std::sync::Arc;

#[derive(serde::Serialize)]
pub struct PlanOutcome {
    pub analysis_started: bool,
    pub scope_id: String,
    #[serde(flatten)]
    pub run: ReviewRun,
    pub reused: bool,
    pub summary_job: Option<String>,
    pub can_summarize: bool,
    pub summary_status: Option<String>,
}

pub async fn plan(
    core: &Core,
    source_id: String,
    from: String,
    through: String,
) -> Result<PlanOutcome, String> {
    core.require_history_unlocked().await?;
    let source = core.db.source(&source_id).await?;
    if source.kind != "mail" {
        return Err("请选择邮箱来源".into());
    }
    let config: MailConfig = serde_json::from_value(source.config).map_err(|_| "邮箱配置无效")?;
    let primary_mailbox = config.primary_mailbox();
    let review_cfg = config.for_mailbox(&primary_mailbox);
    let index = mail::history_index(&review_cfg, &from, &through).await?;
    let headers =
        mail::history_headers(&review_cfg, index.uid_validity, index.uids.clone()).await?;
    core.require_history_unlocked().await?;
    let run = ReviewRun {
        output_language: core.settings.read().await.output_language.clone(),
        id: uuid::Uuid::new_v4().to_string(),
        source_id,
        source_name: source.name,
        account_label: format!("{} · {}:{}", config.username, config.host, config.port),
        from,
        through,
        account: account(&review_cfg),
        mailbox: primary_mailbox,
        uid_validity: index.uid_validity,
        state: "ready".into(),
        total: index.uids.len(),
        completed: 0,
        failed: 0,
        error: None,
        created_at: now_ms(),
        updated_at: now_ms(),
        attempt: String::new(),
        model: String::new(),
    };
    let (run, reused) = core.db.prepare_review(run, index.uids.clone()).await?;
    core.db
        .cache_review_headers(run.clone(), headers, index.uids)
        .await?;
    core.changed();
    let can_summarize = core.db.review_can_summarize(&run.id).await?;
    if can_summarize {
        core.db.request_review_delivery(&run.id).await?;
        core.require_history_unlocked().await?;
        core.db
            .finalize_review(run.clone(), source.sensitivity)
            .await?;
    }
    let mut latest = core.db.review(&run.id).await?;
    let (_, done, failed) = core.db.review_counts(&run.id).await?;
    latest.completed = done;
    latest.failed = failed;
    let view = core.db.review_delivery_view(&run.id).await?;
    let (summary_job, summary_status) = view
        .map(|(id, state)| (Some(id), Some(state)))
        .unwrap_or((None, None));
    core.changed();
    Ok(PlanOutcome {
        scope_id: core.db.review_scope(&run.id).await?,
        analysis_started: core.db.review_started(&run.id).await?,
        run: latest,
        reused,
        summary_job,
        can_summarize,
        summary_status,
    })
}

pub async fn execute(core: Arc<Core>, id: String) {
    let Ok(_permit) = core.review_slots.clone().acquire_owned().await else {
        return;
    };
    let Ok(mut run) = core.db.review(&id).await else {
        return;
    };
    if run.state != "queued" {
        return;
    }
    let settings = core.settings.read().await.summary.clone();
    run.model = settings.model.clone();
    run.state = "running".into();
    let result = work(&core, &mut run, &settings).await;
    if let Err(error) = result {
        run.state = "failed".into();
        run.error = Some(error);
    }
    let sensitivity = match core.db.source(&run.source_id).await {
        Ok(source) => source.sensitivity,
        Err(_) => {
            run.state = "cancelled".into();
            run.error = Some("邮箱来源已删除，未生成汇总".into());
            "normal".into()
        }
    };
    if let Err(error) = core.db.finalize_review(run.clone(), sensitivity).await {
        run.state = "failed".into();
        run.error = Some(format!("回顾汇总保存失败：{error}"));
        let _ = core.db.update_review(run).await;
    }
    core.changed();
}
fn summary_provider_changed(
    initial: &crate::domain::model::SummarySettings,
    live: &crate::domain::model::SummarySettings,
) -> bool {
    initial.base_url != live.base_url
        || initial.credential_origin != live.credential_origin
        || initial.model != live.model
        || initial.fallback_base_url != live.fallback_base_url
        || initial.fallback_credential_origin != live.fallback_credential_origin
        || initial.fallback_reuse_key != live.fallback_reuse_key
}

async fn work(
    core: &Core,
    run: &mut ReviewRun,
    initial_settings: &crate::domain::model::SummarySettings,
) -> Result<(), String> {
    core.db.update_review(run.clone()).await?;
    core.changed();
    let queue = core.db.review_queue(&run.id).await?;
    let mut consecutive_failures = 0;
    for batch in queue.chunks(5) {
        let current = core.db.review(&run.id).await?;
        if current.attempt != run.attempt || current.state == "cancelled" {
            run.state = "cancelled".into();
            return Ok(());
        }
        let source = core
            .db
            .source(&run.source_id)
            .await
            .map_err(|_| "来源已删除，回顾停止；已完成结果保留")?;
        let config: MailConfig =
            serde_json::from_value(source.config).map_err(|_| "邮箱配置无效")?;
        let folder_config = resolve_review_mailbox_config(&config, run)
            .map_err(|_| "邮箱账号或文件夹已改变，请重新检查日期范围".to_string())?;
        let missing: Vec<_> = batch
            .iter()
            .filter(|(_, _, state, cached)| {
                !cached && !matches!(state.as_str(), "done" | "expired")
            })
            .map(|(_, uid, _, _)| *uid)
            .collect();
        if !missing.is_empty() {
            match mail::history_messages(&folder_config, run.uid_validity, missing.clone()).await {
                Ok(messages) => {
                    let current = core.db.review(&run.id).await?;
                    if current.attempt != run.attempt || current.state == "cancelled" {
                        run.state = "cancelled".into();
                        return Ok(());
                    }
                    for message in messages {
                        core.db
                            .cache_mail(&run.account, &run.mailbox, run.uid_validity, message)
                            .await?;
                    }
                }
                Err(error) => {
                    if error.contains("邮箱版本已改变") {
                        return Err(error);
                    }
                    // Preserve the read failure, but an already bounded header can still support limited analysis.
                    for (key, uid, _, _) in batch {
                        if missing.contains(uid) {
                            core.db
                                .set_review_body(&run.id, key, Err(error.clone()))
                                .await?;
                        }
                    }
                }
            }
        }
        for (key, _, _, _) in batch {
            let current = core.db.review(&run.id).await?;
            if current.attempt != run.attempt || current.state == "cancelled" {
                run.state = "cancelled".into();
                return Ok(());
            }
            let item = core.db.localized_review_item(key, &run.id).await?;
            if matches!(item.state.as_str(), "done" | "expired") {
                continue;
            }
            let Some(message) = item.message.or(item.header) else {
                core.db
                    .fail_unread_mail(key, "邮件已移除或暂时无法读取，可重试")
                    .await?;
                continue;
            };
            let mut service_failure = None;
            let live_settings = core.settings.read().await.summary.clone();
            if summary_provider_changed(initial_settings, &live_settings) {
                return Err(
                    "AI 摘要配置已变更，已停止本次回顾；已完成结果保留，请重新启动整理".into(),
                );
            }
            let canonical = core.db.review_item(key).await?;
            if canonical.state == "done" {
                if let Some(canonical) = core.db.canonical_mail_analysis(key).await? {
                    let localized = services::localize_mail(
                        &live_settings,
                        &run.output_language,
                        &message,
                        &canonical,
                    )
                    .await
                    .map_err(|error| error.message)?;
                    if !core
                        .db
                        .cache_localized_analysis(key, &canonical, &message, localized)
                        .await?
                    {
                        return Err("邮件内容已更新，请重试整理".into());
                    }
                }
            } else if core.db.claim_mail(key, &run.id).await? {
                let analysis =
                    services::analyze_mail(&live_settings, &run.output_language, &message).await;
                if analysis.is_err() {
                    consecutive_failures += 1;
                } else {
                    consecutive_failures = 0;
                }
                service_failure = analysis
                    .as_ref()
                    .err()
                    .filter(|e| !e.content)
                    .map(|e| e.message.clone());
                core.db
                    .finish_mail(key, &run.id, analysis.map_err(|e| e.message))
                    .await?;
            }
            let (_, completed, failed) = core.db.review_counts(&run.id).await?;
            run.completed = completed;
            run.failed = failed;
            core.db.update_review(run.clone()).await?;
            core.changed();
            if let Some(reason) = service_failure {
                return Err(format!("{reason}；已停止后续AI调用，请修复后重试"));
            }
            if consecutive_failures >= 3 {
                return Err(
                    "连续3次AI分析失败，已停止后续调用；请检查摘要服务后重试未完成项".into(),
                );
            }
        }
    }
    let (_, completed, failed) = core.db.review_counts(&run.id).await?;
    run.completed = completed;
    run.failed = failed;
    run.state = if failed > 0 { "partial" } else { "completed" }.into();
    if failed == 0 {
        run.error = None;
    }
    Ok(())
}

pub async fn ensure_headers(core: &Core, run: &ReviewRun, uids: Vec<u32>) -> Result<(), String> {
    if uids.is_empty() {
        return Ok(());
    }
    let config = review_config(core, run).await?;
    let headers = mail::history_headers(&config, run.uid_validity, uids.clone()).await?;
    core.db
        .cache_review_headers(run.clone(), headers, uids)
        .await
}
fn resolve_review_mailbox_config(
    config: &MailConfig,
    run: &ReviewRun,
) -> Result<MailConfig, String> {
    if account(config) != run.account
        || !config
            .mailboxes()
            .iter()
            .any(|folder| MailConfig::same_mailbox(folder, &run.mailbox))
    {
        return Err("邮箱账号或文件夹已改变，请重新检查范围".into());
    }
    Ok(config.for_mailbox(&run.mailbox))
}
async fn review_config(core: &Core, run: &ReviewRun) -> Result<MailConfig, String> {
    let source = core
        .db
        .source(&run.source_id)
        .await
        .map_err(|_| "原邮箱来源已删除，无法从服务器重新读取")?;
    let config: MailConfig = serde_json::from_value(source.config).map_err(|_| "邮箱配置无效")?;
    resolve_review_mailbox_config(&config, run)
}
pub async fn load_body(
    core: &Core,
    id: String,
    uid: u32,
) -> Result<crate::domain::mail_review::ReviewItem, String> {
    core.require_history_unlocked().await?;
    let run = core.db.review(&id).await?;
    let key =
        crate::domain::mail_review::identity(&run.account, &run.mailbox, run.uid_validity, uid);
    if !core.db.review_contains(&id, &key).await? {
        return Err("邮件不在本次回顾范围中".into());
    }
    let item = core.db.localized_review_item(&key, &id).await?;
    if matches!(
        item.body_state.as_str(),
        "loaded" | "no_text" | "unreadable"
    ) && item
        .message
        .as_ref()
        .is_some_and(|m| !mail::suspect_encoded_body(&m.body))
    {
        core.require_history_unlocked().await?;
        return Ok(item);
    }
    let result = match review_config(core, &run).await {
        Ok(config) => mail::history_messages(&config, run.uid_validity, vec![uid])
            .await
            .map(|mut rows| rows.pop()),
        Err(error) => Err(error),
    };
    if item
        .message
        .as_ref()
        .is_some_and(|m| mail::suspect_encoded_body(&m.body))
    {
        if let Err(error) = &result {
            return Err(format!("旧正文编码不可读，重新读取失败：{error}"));
        }
    }
    core.db.set_review_body(&id, &key, result).await?;
    core.require_history_unlocked().await?;
    core.db.localized_review_item(&key, &id).await
}

// Reload only the selected original. This never changes cursors, receipts,
// immutable events, classification, or the playback queue.
pub async fn load_original(
    core: &Core,
    job_id: String,
    event_id: String,
) -> Result<mail::MailMessage, String> {
    core.require_history_unlocked().await?;
    let job = core.db.job(&job_id).await?;
    let event = core
        .db
        .job_events(&job)
        .await?
        .into_iter()
        .find(|event| event.id == event_id)
        .ok_or("消息不属于此播报记录")?;
    if event.source_kind != "mail" {
        return Err("此消息不是邮件".into());
    }
    let key = event
        .mail_identity
        .ok_or("旧邮件缺少服务器定位信息，请在邮箱中查看")?;
    let source = core.db.source(&event.source_id).await?;
    if source.kind != "mail" {
        return Err("原邮箱来源已改变".into());
    }
    let config: MailConfig = serde_json::from_value(source.config).map_err(|_| "邮箱配置无效")?;
    let location = core.db.mail_location(&key).await?;
    validate_original_location(&config, &key, &location)?;
    let permit = std::sync::Arc::new(
        core.mail_original_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| "已有邮件原文读取正在进行，请稍后重试")?,
    );
    let folder_config = config.for_mailbox(&location.1);
    let message =
        mail::history_original(&folder_config, location.2, location.3, permit.clone()).await?;
    core.require_history_unlocked().await?;
    let current = core.db.source(&event.source_id).await?;
    if current.kind != "mail" {
        return Err("原邮箱来源已改变".into());
    }
    let current: MailConfig = serde_json::from_value(current.config).map_err(|_| "邮箱配置无效")?;
    validate_original_location(&current, &key, &location)?;
    Ok(message)
}
fn validate_original_location(
    config: &MailConfig,
    key: &str,
    location: &(String, String, u32, u32),
) -> Result<(), String> {
    if account(config) != location.0
        || !config
            .mailboxes()
            .iter()
            .any(|folder| MailConfig::same_mailbox(folder, &location.1))
        || identity(&location.0, &location.1, location.2, location.3) != key
    {
        return Err("邮箱账号或文件夹已改变，请重新检查范围".into());
    }
    Ok(())
}

// The combined action is explicit. Plain original preview never calls this path.
pub async fn recover_original(
    core: &Core,
    job_id: String,
    event_id: String,
) -> Result<mail::MailMessage, String> {
    core.require_history_unlocked().await?;
    let result = recover_with_reader(&core.db, &job_id, &event_id, || {
        core.changed();
        load_original(core, job_id.clone(), event_id.clone())
    })
    .await;
    core.changed();
    core.require_history_unlocked().await?;
    result
}
pub(crate) async fn recover_with_reader<F, Fut>(
    db: &crate::storage::db::Database,
    job_id: &str,
    event_id: &str,
    read: F,
) -> Result<mail::MailMessage, String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<mail::MailMessage, String>>,
{
    let claim = db.begin_mail_recovery(job_id, event_id, now_ms()).await?;
    let result = match read().await {
        Ok(message) => match db
            .finish_mail_recovery(&claim, message.clone(), now_ms())
            .await
        {
            Ok(true) => Ok(message),
            Ok(false) => Err("记录状态已改变，未重新安排整理".into()),
            Err(error) => Err(error),
        },
        Err(error) => Err(error),
    };
    if let Err(error) = &result {
        db.fail_mail_recovery(&claim, error.clone(), now_ms())
            .await?;
    }
    result
}

#[cfg(test)]
#[path = "mail_review/original_location_tests.rs"]
mod original_location_tests;

#[cfg(test)]
#[path = "mail_review/recovery_pipeline_tests.rs"]
mod recovery_pipeline_tests;
