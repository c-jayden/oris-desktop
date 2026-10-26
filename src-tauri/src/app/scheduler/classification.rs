//! Resolve uncertain live-mail decisions under the existing durable summary lease.
use super::*;
use crate::domain::summary_retry::{FailureKind, SummaryAttempt, SummaryFailure};

pub(super) async fn recover(
    core: &Arc<Core>,
    attempt: &SummaryAttempt,
    settings: &Settings,
    credential: Option<String>,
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
        if !source.enabled
            || !source.summary_enabled
            || !summary_configuration_matches(core, settings, &credential).await
        {
            return Err(SummaryFailure::new(
                FailureKind::Configuration,
                "邮件来源或 AI 配置已改变，旧分类已停止",
            ));
        }
        let (sender, body) =
            crate::domain::spoken::email_parts(&event.body).unwrap_or(("", &event.body));
        let message = mail::MailMessage {
            uid: 0,
            subject: event.title.clone(),
            from: sender.into(),
            date: event.mail_date.clone().unwrap_or_default(),
            body: body.into(),
        };
        // Reuse the content key so already verified summary steps remain available.
        let key = current.content.input_key;
        core.db
            .content_stage(&attempt.job_id, &attempt.token, &key, "classifying")
            .await?;
        let request = services::CONTENT_STAGE.scope(
            "classifying".into(),
            services::analyze_mail(&settings.summary, &settings.output_language, &message),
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
        if !summary_configuration_matches(core, settings, &credential).await {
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
