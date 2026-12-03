// Explicitly enabled, read-only SMS collection. No raw body fallback or code persistence.
use super::core::{Core, Runtime};
use crate::{
    domain::{
        model::{now_ms, Incoming, Settings, Source},
        sms_policy::{self, Decision},
    },
    integrations::services,
    platform::{native, sms},
    storage::db::token_hash,
};
use serde_json::json;
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

#[expect(
    clippy::large_enum_variant,
    reason = "A sequential SMS poll owns one transient classification; boxing would add an allocation to every classified message."
)]
pub enum Prepared {
    Duplicate,
    Excluded,
    Skipped,
    RetryLater,
    Failed(String),
    Classified(crate::domain::mail_review::Analysis),
}
pub enum PrepareFailure {
    RetryLater,
    Failed(String),
}
#[cfg(test)]
pub async fn prepare<F, Fut>(
    db: &crate::storage::db::Database,
    source: &Source,
    message: &sms::Message,
    analyze: F,
) -> Result<Prepared, String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Option<crate::domain::mail_review::Analysis>, String>>,
{
    prepare_with_retry(db, source, message, || async {
        analyze().await.map_err(PrepareFailure::Failed)
    })
    .await
}
pub async fn prepare_with_retry<F, Fut>(
    db: &crate::storage::db::Database,
    source: &Source,
    message: &sms::Message,
    analyze: F,
) -> Result<Prepared, String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<
        Output = Result<Option<crate::domain::mail_review::Analysis>, PrepareFailure>,
    >,
{
    if !source.enabled {
        return Ok(Prepared::Skipped);
    }
    if !db.sms_claim(&source.id, &message.guid).await? {
        return Ok(Prepared::Duplicate);
    }
    if sms_policy::excluded(source, message) {
        db.sms_finish(&message.guid, "excluded").await?;
        return Ok(Prepared::Excluded);
    }
    if !sms_policy::service_candidate(message) {
        db.sms_finish(&message.guid, "private_or_other").await?;
        return Ok(Prepared::Skipped);
    }
    match analyze().await {
        Ok(Some(analysis)) => Ok(Prepared::Classified(analysis)),
        Ok(None) => {
            db.sms_finish(&message.guid, "excluded").await?;
            Ok(Prepared::Excluded)
        }
        Err(PrepareFailure::RetryLater) => {
            // Leave `sms_claims.state = 'claimed'` untouched so the next poll cycle re-claims
            // and classifies this message under the updated provider configuration.
            Ok(Prepared::RetryLater)
        }
        Err(PrepareFailure::Failed(reason)) => {
            db.sms_finish(&message.guid, "classification_failed")
                .await?;
            Ok(Prepared::Failed(reason))
        }
    }
}
pub fn policy_still_allows(current: &Source, initial: &Source, message: &sms::Message) -> bool {
    current.enabled
        && current.config == initial.config
        && epoch(current) == epoch(initial)
        && !sms_policy::excluded(current, message)
}
pub fn code_allowed(_settings: &Settings, rt: &Runtime) -> bool {
    !rt.presence.locked
}
fn epoch(source: &Source) -> &str {
    source.config["sms_epoch"].as_str().unwrap_or("initial")
}
fn notice_input(message: &sms::Message, text: String, language: &str) -> Incoming {
    Incoming {
        title: format!("{} · 服务短信", sms_policy::source_label(message)),
        body: message.body.clone(),
        mail_notice: Some(text),
        notice_language: language.into(),
        event_id: Some(format!("sms:{}", token_hash(&message.guid))),
        ttl_seconds: Some(86400),
        ..Default::default()
    }
}
async fn status(core: &Core, source: Option<&Source>, mut value: serde_json::Value) {
    if let Some(source) = source {
        if let Ok(counts) = core.db.sms_counts(&source.id).await {
            value["counts"] = json!(counts);
        }
    }
    core.runtime.lock().await.sms_access = value;
    core.runtime_changed();
}
pub async fn run(core: Arc<Core>) {
    loop {
        let observed = core.refresh_epoch.load(Ordering::SeqCst);
        let sources = core.db.sources().await.unwrap_or_default();
        if let Some(source) = sources.into_iter().find(|s| s.kind == "sms") {
            if source.enabled {
                if tick(&core, &source).await.is_err() {
                    native::set_sms_codes_allowed(false);
                    status(&core,Some(&source),json!({"available":false,"status":"read_error","message":"短信读取或保存未完成，未按原文播报；稍后重试。"})).await;
                }
            } else {
                native::set_sms_codes_allowed(false);
                let previous = core.runtime.lock().await.sms_access.clone();
                if matches!(previous["status"].as_str(), Some("watching" | "needs_ai")) {
                    status(&core,Some(&source),json!({"available":previous["available"],"status":"disabled","message":"短信接收已关闭。"})).await;
                }
            }
            core.finish_refresh(&source.id, "短信状态已检查".into(), false, observed)
                .await;
        } else {
            native::set_sms_codes_allowed(false);
        }
        tokio::select! {_=core.refresh_changed.notified()=>{},_=tokio::time::sleep(Duration::from_secs(3))=>{}}
    }
}
pub(crate) async fn map_sms_analyze_outcome(
    core: &Core,
    batch_auth_fp: &str,
    outcome: Result<
        Result<Option<crate::domain::mail_review::Analysis>, services::MailAnalysisError>,
        tokio::time::error::Elapsed,
    >,
) -> Result<Option<crate::domain::mail_review::Analysis>, PrepareFailure> {
    match outcome {
        Ok(Ok(analysis)) => Ok(analysis),
        Ok(Err(error)) => {
            // If the user switched AI provider/key while this request was in flight, treat
            // the stale provider's failure as retryable instead of permanently dropping the SMS.
            if core.summary_auth_fingerprint().await != batch_auth_fp {
                return Err(PrepareFailure::RetryLater);
            }
            Err(PrepareFailure::Failed(if error.content {
                "短信分类结果格式或原文依据无效".to_string()
            } else {
                match error.failure.kind {
                    crate::domain::summary_retry::FailureKind::Authentication => {
                        "短信分类服务认证失败"
                    }
                    crate::domain::summary_retry::FailureKind::RateLimited => {
                        "短信分类服务额度不足或请求过频"
                    }
                    _ => "短信分类服务暂不可用，请检查配置与连接",
                }
                .to_string()
            }))
        }
        Err(_) => {
            if core.summary_auth_fingerprint().await != batch_auth_fp {
                return Err(PrepareFailure::RetryLater);
            }
            Err(PrepareFailure::Failed("短信分类超时".to_string()))
        }
    }
}

async fn tick(core: &Arc<Core>, source: &Source) -> Result<(), String> {
    let Some(path) = sms::database_path() else {
        status(core, Some(source), sms::access_status()).await;
        return Ok(());
    };
    let check = tokio::task::spawn_blocking(sms::cached_access_status)
        .await
        .map_err(|_| "短信权限检查失败")?;
    if check["available"] != true {
        native::set_sms_codes_allowed(false);
        status(core, Some(source), check).await;
        return Ok(());
    }
    let previous = core.db.sms_watermark(&source.id, epoch(source)).await?;
    let settings = core.settings.read().await.clone();
    let has_ai = services::review_missing(
        &settings.summary,
        crate::storage::secrets::get_secret("summary")
            .ok()
            .flatten()
            .is_some(),
    )
    .is_empty();
    if !has_ai && previous.is_some() {
        native::set_sms_codes_allowed(false);
        status(core,Some(source),json!({"available":true,"status":"needs_ai","message":"读取可用，尚未配置分类 AI；开启之后的新短信等待配置，不按原文播报。"})).await;
        return Ok(());
    }
    if !code_allowed(&settings, &*core.runtime.lock().await) {
        native::set_sms_codes_allowed(false);
    }
    let batch_auth_fp = core.summary_auth_fingerprint().await;
    let batch = tokio::task::spawn_blocking(move || sms::read_batch(&path, previous, now_ms()))
        .await
        .map_err(|_| "短信读取未完成")??;
    let mut counts = core.db.sms_counts(&source.id).await?;
    counts.unsupported += batch.unsupported as u64;
    counts.skipped += batch.skipped as u64;
    for message in batch.messages {
        let current = core.db.source(&source.id).await?;
        if !current.enabled || current.config != source.config {
            native::set_sms_codes_allowed(false);
            return Ok(());
        }
        // Re-check provider version before every message in the batch so switching AI providers
        // mid-batch stops cleanly instead of sending a new key to the old endpoint.
        if core
            .snapshot_summary_auth(Some(&batch_auth_fp))
            .await
            .is_err()
        {
            return Ok(());
        }
        let topics = sms_policy::ignored_topics(&current);
        let analysis = match prepare_with_retry(&core.db, &current, &message, || async {
            let auth = core
                .snapshot_summary_auth(Some(&batch_auth_fp))
                .await
                .map_err(|_| PrepareFailure::RetryLater)?;
            let outcome = tokio::time::timeout(
                Duration::from_secs(20),
                services::analyze_sms_with_auth(&auth, &auth.output_language, &message, &topics),
            )
            .await;
            map_sms_analyze_outcome(core, &batch_auth_fp, outcome).await
        })
        .await?
        {
            Prepared::Duplicate => continue,
            Prepared::RetryLater => return Ok(()),
            Prepared::Excluded => {
                counts.excluded += 1;
                continue;
            }
            Prepared::Skipped => {
                counts.skipped += 1;
                continue;
            }
            Prepared::Failed(reason) => {
                counts.failed += 1;
                log::warn!(
                    "SMS_CLASSIFICATION_FAILED category={}",
                    crate::app::diagnostics::category(&reason)
                );
                counts.last_failure = Some(reason);
                continue;
            }
            Prepared::Classified(analysis) => analysis,
        };
        // Serialize the final effect with source changes; a late AI response cannot
        // re-enable a closed panel or enqueue speech after a disable/filter save.
        let _policy_guard = core.sms_policy.lock().await;
        let access = tokio::task::spawn_blocking(sms::access_status)
            .await
            .map_err(|_| "权限复查失败")?;
        if access["available"] != true {
            native::set_sms_codes_allowed(false);
            core.db
                .sms_finish(&message.guid, "permission_changed")
                .await?;
            status(core, Some(source), access).await;
            return Ok(());
        }
        let current = core.db.source(&source.id).await?;
        if !policy_still_allows(&current, source, &message) {
            core.db.sms_finish(&message.guid, "policy_changed").await?;
            continue;
        }
        counts.classified += 1;
        match sms_policy::decide(&message, &analysis, now_ms()) {
            Decision::Code(code) => {
                core.db.sms_finish(&message.guid, "code").await?;
                let settings = core.settings.read().await.clone();
                let allowed = code_allowed(&settings, &*core.runtime.lock().await);
                native::set_sms_codes_allowed(allowed);
                if allowed {
                    #[cfg(target_os = "macos")]
                    {
                        crate::app::live_mail::dispatch_code_alert(
                            core,
                            "LIVE_SMS",
                            format!("sms:{}:{}", source.id, token_hash(&message.guid)),
                            sms_policy::source_label(&message),
                            "登录或身份验证".into(),
                            code.code,
                            code.expires_at,
                        );
                    }
                }
            }
            Decision::Notice(text) => {
                // Preserve useful service evidence under normal retention; only its summary is spoken.
                // All code-bearing/uncertain-code messages took the non-speech branch above.
                core.ingest(
                    current,
                    notice_input(&message, text, &settings.output_language),
                    "event",
                    None,
                )
                .await?;
                core.db.sms_finish(&message.guid, "notice").await?;
            }
            Decision::Ignore => {
                counts.skipped += 1;
                core.db.sms_finish(&message.guid, "ignored").await?;
            }
        }
    }
    core.db
        .sms_checkpoint(&source.id, epoch(source), &batch.watermark)
        .await?;
    core.db.save_sms_counts(&source.id, &counts).await?;
    status(core,Some(source),json!({"available":true,"status":if has_ai{"watching"}else{"needs_ai"},"message":if !has_ai{"已开始等待新短信，请配置分类 AI。"}else if batch.initialized{"已开始等待新收到的服务短信；历史记录不会处理。"}else{"正在只读等待新短信；不支持的格式会跳过并计数，实际转发仍需用户验收。"}})).await;
    Ok(())
}

#[cfg(test)]
#[path = "live_sms/tests.rs"]
mod tests;
