// Classify newly polled mail before deciding whether to enqueue speech or a safe notice.
use super::core::Core;
use crate::{
    domain::{
        mail_policy,
        model::{now_ms, MailConfig, Source},
    },
    integrations::{mail::MailMessage, services},
};
use std::sync::Arc;

#[cfg(target_os = "macos")]
pub(crate) fn dispatch_code_alert(
    core: &Arc<Core>,
    tag: &'static str,
    id: String,
    sender: String,
    subject: String,
    code: String,
    expires_at: i64,
) {
    if let Err(error) = core.host.dispatch(Box::new(move || {
        if let Err(err) =
            crate::platform::native::show_code_alert(&id, &sender, &subject, &code, expires_at)
        {
            log::warn!("{tag}_CODE_ALERT_FAILED reason={err}");
        }
    })) {
        log::warn!("{tag}_CODE_ALERT_DISPATCH_FAILED reason={error}");
    }
}

pub enum Delivery {
    Ordinary,
    Notice(String, String),
    Consumed,
}
fn notice(message: &MailMessage, text: &str) -> Delivery {
    Delivery::Notice(
        format!(
            "收到{}发来的邮件。{text}",
            crate::domain::spoken::sender_name(&message.from)
        ),
        "zh".into(),
    )
}
// Only the live polling path calls this workflow. Historical review never does.
pub async fn classify(
    core: &Arc<Core>,
    source: &Source,
    config: &MailConfig,
    key: &str,
    message: &MailMessage,
) -> Result<Delivery, String> {
    let language = core.settings.read().await.output_language.clone();
    let notice = |message: &MailMessage, text: &str| {
        if language == "en" {
            Delivery::Notice(
                crate::domain::spoken::mail_notice_in(
                    "en",
                    &message.from,
                    "Automatic analysis is unavailable. Check the original email for details.",
                ),
                "en".into(),
            )
        } else {
            notice(message, text)
        }
    };
    let haystack = format!("{} {}", message.subject, message.body).to_lowercase();
    let words = |name: &str| {
        source
            .config
            .get(name)
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .filter(|word| !word.trim().is_empty())
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let include = words("include_keywords");
    if words("exclude_keywords")
        .iter()
        .any(|word| haystack.contains(word))
        || (!include.is_empty() && !include.iter().any(|word| haystack.contains(word)))
    {
        return Ok(Delivery::Ordinary);
    }
    let (fresh, state) = core.db.claim_live_mail(key).await?;
    if !fresh {
        return Ok(match state.as_str() {
            "verification" | "promotion" | "discarded" => Delivery::Consumed,
            "processing" if mail_policy::potential_code(message) => {
                notice(message, "新邮件分类尚未完成，请查看原文。")
            }
            "ordinary_code" => notice(message, "收到需要核对的账户或业务邮件，请查看原文。"),
            "uncertain" if mail_policy::potential_code(message) => notice(
                message,
                "收到一封可能包含验证码的新邮件，自动识别未完成，请查看原文或邮箱。",
            ),
            _ => Delivery::Ordinary,
        });
    }
    let analysis_message = if message.body.len() > 12_000 {
        let mut end = 12_000;
        while end > 0 && !message.body.is_char_boundary(end) {
            end -= 1;
        }
        let mut bounded = message.clone();
        bounded.body = message.body[..end].to_owned();
        std::borrow::Cow::Owned(bounded)
    } else {
        std::borrow::Cow::Borrowed(message)
    };
    let settings = core.settings.read().await.clone();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        services::analyze_mail(
            &settings.summary,
            &settings.output_language,
            &analysis_message,
        ),
    )
    .await;
    let analysis = match result {
        Ok(Ok(analysis)) => Some(analysis),
        Ok(Err(error)) => {
            log::warn!(
                "LIVE_MAIL_CLASSIFICATION_FAILED category={} content={} reason={}",
                crate::app::diagnostics::category(&error.message),
                error.content,
                error.message
            );
            None
        }
        Err(_) => {
            log::warn!("LIVE_MAIL_CLASSIFICATION_FAILED category=timeout content=false");
            None
        }
    };
    let current = core.db.source(&source.id).await?;
    let current_config: MailConfig =
        serde_json::from_value(current.config.clone()).map_err(|_| "邮箱配置已改变")?;
    if !current.enabled
        || crate::storage::config::mail_fingerprint(config)
            != crate::storage::config::mail_fingerprint(&current_config)
    {
        core.db.finish_live_mail(key, "discarded", None).await?;
        return Ok(Delivery::Consumed);
    }
    if let Some(analysis) = analysis {
        if mail_policy::is_promotion(&analysis, Some(message)) {
            core.db
                .finish_live_mail(key, "promotion", Some(analysis))
                .await?;
            return Ok(Delivery::Consumed);
        }
        if mail_policy::is_verification(&analysis) || analysis.verification.is_some() {
            let pure_code = mail_policy::is_verification(&analysis);
            let speech = crate::domain::spoken::mail_notice_in(
                &analysis.output_language,
                analysis
                    .presentation
                    .as_ref()
                    .map(|p| p.sender.as_str())
                    .unwrap_or(&message.from),
                &analysis.summary,
            );
            let code = analysis
                .verification
                .as_ref()
                .and_then(|candidate| mail_policy::fresh_code(message, candidate, now_ms()));
            // Claim before any UI/clipboard side effect; a crash must not replay it.
            core.db
                .finish_live_mail(
                    key,
                    if pure_code {
                        "verification"
                    } else {
                        "ordinary_code"
                    },
                    Some(analysis),
                )
                .await?;
            if let Some(code) = code {
                #[cfg(target_os = "macos")]
                {
                    dispatch_code_alert(
                        core,
                        "LIVE_MAIL",
                        key.to_owned(),
                        message.from.chars().take(160).collect(),
                        message.subject.chars().take(160).collect(),
                        code.code,
                        code.expires_at,
                    );
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = code;
                    return Ok(notice(message, "收到验证码邮件，请在邮箱中查看。"));
                }
            }
            return Ok(if pure_code {
                Delivery::Consumed
            } else {
                Delivery::Notice(speech, settings.output_language.clone())
            });
        }
        core.db
            .finish_live_mail(key, "ordinary", Some(analysis))
            .await?;
        Ok(Delivery::Ordinary)
    } else {
        core.db.finish_live_mail(key, "uncertain", None).await?;
        Ok(if mail_policy::potential_code(message) {
            notice(
                message,
                "收到一封可能包含验证码的新邮件，自动识别未完成，请查看原文或邮箱。",
            )
        } else {
            Delivery::Ordinary
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn code_bearing_subjects_never_leak_back_into_safe_notices() {
        let message = MailMessage {
            uid: 1,
            subject: "482916 is your verification code".into(),
            from: "Example <sender@example.test>".into(),
            date: String::new(),
            body: "Business request and verification code 482916".into(),
        };
        for text in [
            "新邮件分类尚未完成，请查看原文。",
            "收到验证码邮件，请在邮箱中查看。",
        ] {
            let Delivery::Notice(speech, _) = notice(&message, text) else {
                panic!("notice expected")
            };
            assert!(!speech.contains("482916"));
            assert!(speech.contains("Example"));
            assert!(speech.contains("邮件"));
        }
        let speech = crate::domain::spoken::mail_notice(&message.from, "", "希望确认账户设置");
        assert!(!speech.contains("482916"));
        assert!(speech.contains("邮件里说"));
    }
}
