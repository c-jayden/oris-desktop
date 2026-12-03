//! Resolve uncertain live-mail decisions under the existing durable summary lease.
use super::*;
use crate::domain::summary_retry::{FailureKind, SummaryAttempt, SummaryFailure};

pub(super) async fn recover(
    core: &Arc<Core>,
    attempt: &SummaryAttempt,
    expected_auth_fp: &str,
    events: &[EventRecord],
) -> Result<bool, SummaryFailure> {
    for event in events {
        if event.source_kind != "mail" || !core.db.mail_needs_classification(event).await? {
            continue;
        }
        let current = core.db.job(&attempt.job_id).await?;
        if current.status != "pending_summary" {
            break;
        }
        let source = core.db.source(&event.source_id).await?;
        if !source.enabled || !source.summary_enabled {
            return Err(SummaryFailure::new(
                FailureKind::Configuration,
                "邮件来源或 AI 配置已改变，旧分类已停止",
            ));
        }
        let auth = core
            .snapshot_summary_auth(Some(expected_auth_fp))
            .await
            .map_err(|_| {
                SummaryFailure::new(
                    FailureKind::Configuration,
                    "邮件来源或 AI 配置已改变，旧分类已停止",
                )
            })?;
        let message = crate::domain::mail_review::event_message(event);
        // Reuse the content key so already verified summary steps remain available.
        let key = current.content.input_key;
        core.db
            .content_stage(&attempt.job_id, &attempt.token, &key, "classifying")
            .await?;
        let request = services::CONTENT_STAGE.scope(
            "classifying".into(),
            services::analyze_mail_with_auth(&auth, &auth.output_language, &message),
        );
        tokio::pin!(request);
        let analysis = loop {
            tokio::select! {
                result = &mut request => break result.map_err(|error| error.failure)?,
                _ = tokio::time::sleep(Duration::from_secs(30)) => {
                    core.db.content_stage(&attempt.job_id, &attempt.token, &key, "classifying").await?;
                }
            }
        };
        if core.summary_auth_fingerprint().await != expected_auth_fp {
            return Err(SummaryFailure::new(
                FailureKind::Configuration,
                "AI 配置已改变，旧分类结果已停止",
            ));
        }
        if core
            .db
            .save_recovered_mail_classification(attempt, event, analysis)
            .await?
        {
            core.changed();
            return Ok(true);
        }
        core.changed();
    }
    Ok(false)
}
