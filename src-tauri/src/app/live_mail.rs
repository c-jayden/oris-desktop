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

#[cfg(any(target_os = "macos", target_os = "windows"))]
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
    let sender_haystack = format!("{} {}", message.subject, message.from).to_lowercase();
    let words = |name: &str| {
        source
            .config
            .get(name)
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|word| !word.is_empty())
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let include = words("include_keywords");
    if words("muted_senders")
        .iter()
        .any(|word| sender_haystack.contains(word))
        || words("exclude_keywords")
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
    let result = match core.snapshot_summary_auth(None).await {
        Ok(auth) => {
            tokio::time::timeout(
                std::time::Duration::from_secs(20),
                services::analyze_mail_with_auth(&auth, &auth.output_language, &analysis_message),
            )
            .await
        }
        Err(failure) => Ok(Err(crate::integrations::services::MailAnalysisError {
            message: failure.message.clone(),
            content: false,
            failure,
        })),
    };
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
    if !current.enabled || !current_config.contains_folder_config(config) {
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
                #[cfg(any(target_os = "macos", target_os = "windows"))]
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
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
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

    #[test]
    fn multi_folder_config_matches_member_folder_and_rejects_removed_folder() {
        let multi = MailConfig {
            host: "imap.example.com".into(),
            port: 993,
            username: "user@example.com".into(),
            mailbox: "INBOX, Work".into(),
            ..Default::default()
        };
        let inbox = multi.for_mailbox("INBOX");
        let work = multi.for_mailbox("Work");
        let archived = multi.for_mailbox("Archive");
        assert!(multi.contains_folder_config(&inbox));
        assert!(multi.contains_folder_config(&work));
        assert!(!multi.contains_folder_config(&archived));
    }

    #[tokio::test]
    async fn muted_sender_skips_live_mail_ai_and_mail_toggle_preserves_sender_rules() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::new_for_test(dir.path()).await;
        let mail_source = Source {
            revision: 0,
            id: "mail-1".into(),
            name: "Work Mail".into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: true,
            token_hint: None,
            config: serde_json::json!({
                "id": "mail-1",
                "host": "imap.example.com",
                "port": 993,
                "username": "me@example.com",
                "mailbox": "INBOX, Work",
                "vip_senders": ["ceo@example.com"],
                "muted_senders": ["noreply@noisy.test"],
                "vip_bypass_quiet": true
            }),
            created_at: now_ms(),
        };
        let saved = core.db.save_source(&mail_source, None).await.unwrap();

        // Muted sender must return Ordinary immediately without claiming live_mail or invoking remote AI.
        let msg = MailMessage {
            uid: 42,
            subject: "482916 verification code".into(),
            from: "Noisy Bot <noreply@noisy.test>".into(),
            date: String::new(),
            body: "Your verification code is 482916".into(),
        };
        let folder_cfg = serde_json::from_value::<MailConfig>(saved.config.clone())
            .unwrap()
            .for_mailbox("Work");
        let ledger_key = core
            .db
            .cache_mail(
                &crate::domain::mail_review::account(&folder_cfg),
                &folder_cfg.mailbox,
                77,
                msg.clone(),
            )
            .await
            .unwrap();
        let delivery = classify(&core, &saved, &folder_cfg, &ledger_key, &msg)
            .await
            .unwrap();
        assert!(matches!(delivery, Delivery::Ordinary));
        // Confirm no live_mail claim was created (proving classification stopped locally before AI).
        let (fresh_after, _) = core.db.claim_live_mail(&ledger_key).await.unwrap();
        assert!(fresh_after);

        // Disable then re-enable mail source via Core::save_source: VIP/muted/bypass rules must survive.
        let mut disabled = saved.clone();
        disabled.enabled = false;
        let after_disable = core.save_source(disabled).await.unwrap();
        let mut reenabled = after_disable.clone();
        reenabled.enabled = true;
        let after_enable = core.save_source(reenabled).await.unwrap();
        assert_eq!(
            after_enable.config["vip_senders"],
            serde_json::json!(["ceo@example.com"])
        );
        assert_eq!(
            after_enable.config["muted_senders"],
            serde_json::json!(["noreply@noisy.test"])
        );
        assert_eq!(
            after_enable.config["vip_bypass_quiet"],
            serde_json::json!(true)
        );
    }
}
