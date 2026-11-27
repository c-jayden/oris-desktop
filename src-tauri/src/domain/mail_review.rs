// Represent review results and validate classification against the supplied original mail.
fn default_language() -> String {
    "zh".into()
}
use crate::{domain::model::MailConfig, integrations::mail::MailMessage, storage::db::token_hash};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewRun {
    #[serde(default = "default_language")]
    pub output_language: String,
    #[serde(default)]
    pub attempt: String,
    #[serde(default)]
    pub model: String,
    pub id: String,
    pub source_id: String,
    pub source_name: String,
    #[serde(default)]
    pub account_label: String,
    pub from: String,
    pub through: String,
    pub account: String,
    pub mailbox: String,
    pub uid_validity: u32,
    pub state: String,
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analysis {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presentation: Option<super::model::MailPresentation>,
    #[serde(default = "default_language")]
    pub output_language: String,
    #[serde(default)]
    pub purpose: Option<super::mail_policy::Purpose>,
    #[serde(default, skip_serializing)]
    pub verification: Option<super::mail_policy::CodeCandidate>,
    #[serde(default)]
    pub basis: String,
    #[serde(default)]
    pub fallback_reason: Option<String>,
    pub category: String,
    pub summary: String,
    pub reason: String,
    pub evidence: String,
    pub deadline: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewItem {
    pub key: String,
    pub uid: u32,
    pub state: String,
    pub message: Option<MailMessage>,
    pub header: Option<MailMessage>,
    pub body_state: String,
    pub body_error: Option<String>,
    pub analysis: Option<Analysis>,
    pub error: Option<String>,
    pub summary_owner: Option<String>,
    pub notification_job: Option<String>,
    pub reminded_at: Option<i64>,
}
pub fn account(config: &MailConfig) -> String {
    token_hash(
        &serde_json::to_string(&(
            config.host.to_ascii_lowercase(),
            config.port,
            &config.username,
        ))
        .unwrap_or_default(),
    )
}
pub fn identity(account: &str, mailbox: &str, validity: u32, uid: u32) -> String {
    let mailbox = if mailbox.eq_ignore_ascii_case("INBOX") {
        "INBOX"
    } else {
        mailbox
    };
    token_hash(&serde_json::to_string(&(account, mailbox, validity, uid)).unwrap_or_default())
}
// Classification needs the complete original sender, not the shortened spoken name.
pub fn event_message(event: &crate::domain::model::EventRecord) -> MailMessage {
    let (sender, body) = event
        .body
        .strip_prefix("发件人：")
        .and_then(|text| text.split_once('\n'))
        .unwrap_or((&event.source, &event.body));
    MailMessage {
        uid: 0,
        subject: event.title.clone(),
        from: sender.into(),
        date: event.mail_date.clone().unwrap_or_default(),
        body: body.into(),
    }
}
pub fn text(message: &MailMessage) -> String {
    format!(
        "{}\n{}\n{}\n{}",
        message.subject, message.from, message.date, message.body
    )
}
pub fn parse_analysis(content: &str, message: &MailMessage) -> Result<Analysis, String> {
    let mut result: Analysis = serde_json::from_str(super::content::model_json_text(content))
        .map_err(|_| "AI结果格式无效，可重试")?;
    let input = text(message);
    // Some providers repeat the explicit purpose in the priority field. Normalize
    // only an independently evidenced, non-substantive promotion with no deadline.
    if result.category == "promotion"
        && result.deadline.is_none()
        && !super::mail_policy::substantive_notice(&input)
        && result
            .purpose
            .as_ref()
            .is_some_and(|purpose| purpose.kind == "promotion" && !purpose.substantive_notice)
    {
        result.category = "low".into();
    }

    let pure_verified_code = result.purpose.as_ref().is_some_and(|purpose| {
        purpose.kind == "verification_code"
            && !purpose.substantive_notice
            && !super::mail_policy::substantive_notice(&input)
    }) && result
        .verification
        .as_ref()
        .is_some_and(|code| super::mail_policy::valid_code_identity(message, code));

    let matched_evidence =
        super::mail_policy::match_source_quote(&input, &result.evidence).map(str::to_owned);
    if !["action", "important", "low"].contains(&result.category.as_str())
        || result.summary.trim().is_empty()
        || result.summary.chars().count() > 800
        || result.reason.trim().is_empty()
        || result.reason.chars().count() > 800
        || (!pure_verified_code
            && (result.evidence.trim().is_empty()
                || result.evidence.chars().count() > 600
                || matched_evidence.is_none()))
    {
        return Err("AI结果缺少可核验的原文依据，可重试".into());
    }
    if let Some(exact) = matched_evidence {
        result.evidence = exact;
    }
    if let Some(d) = result.deadline.clone() {
        let subject_body = format!("{}\n{}", message.subject, message.body);
        let matched = super::mail_policy::match_source_quote(&subject_body, &d);
        if d.trim().is_empty() || d.chars().count() > 120 || matched.is_none() {
            return Err("AI截止时间没有原文依据，可重试".into());
        }
        if let Some(exact) = matched {
            result.deadline = Some(exact.to_owned());
        }
    }
    if let Some(purpose) = &mut result.purpose {
        let matched_purpose_evidence =
            super::mail_policy::match_source_quote(&input, &purpose.evidence).map(str::to_owned);
        if ![
            "account",
            "business",
            "promotion",
            "verification_code",
            "other",
            "uncertain",
        ]
        .contains(&purpose.kind.as_str())
            || (!pure_verified_code
                && (purpose.evidence.trim().is_empty() || matched_purpose_evidence.is_none()))
        {
            return Err("AI邮件类型缺少原文依据，可重试".into());
        }
        if let Some(exact) = matched_purpose_evidence {
            purpose.evidence = exact;
        }
    }
    if let Some(purpose) = &mut result.purpose {
        if purpose.kind == "verification_code"
            && (purpose.substantive_notice || super::mail_policy::substantive_notice(&input))
        {
            purpose.kind = "account".into();
            purpose.substantive_notice = true;
        }
    }
    if result
        .verification
        .as_ref()
        .is_some_and(|code| !super::mail_policy::valid_code_identity(message, code))
    {
        result.verification = None;
    }
    if result
        .purpose
        .as_ref()
        .is_some_and(|p| p.kind == "verification_code")
    {
        if let Some(purpose) = &mut result.purpose {
            if purpose.kind == "verification_code"
                && (purpose.substantive_notice || super::mail_policy::substantive_notice(&input))
            {
                purpose.kind = "account".into();
                purpose.substantive_notice = true;
            }
        }
        if result
            .verification
            .as_ref()
            .is_some_and(|code| super::mail_policy::valid_code_identity(message, code))
        {
            let evidence =
                super::mail_policy::code_cue(&input).unwrap_or_else(|| message.subject.clone());
            result.category = "low".into();
            result.summary = "验证码通知，不作为普通待办事项。".into();
            result.reason = "一次性验证信息，仅新收到且有效的验证码会单独提醒。".into();
            result.evidence = evidence.clone();
            result.deadline = None;
            if let Some(purpose) = &mut result.purpose {
                purpose.evidence = evidence;
            }
        } else {
            if let Some(purpose) = &mut result.purpose {
                purpose.kind = "uncertain".into();
                purpose.substantive_notice = true;
            }
            result.verification = None;
        }
    } else if let Some(candidate) = &result.verification {
        result.summary = result.summary.replace(&candidate.code, "验证码");
        result.reason = result.reason.replace(&candidate.code, "验证码");
        if result.evidence.contains(&candidate.code) {
            result.evidence =
                super::mail_policy::code_cue(&input).unwrap_or_else(|| message.subject.clone());
        }
        if let Some(purpose) = &mut result.purpose {
            if purpose.evidence.contains(&candidate.code) {
                purpose.evidence = result.evidence.clone();
            }
        }
    }
    result.basis = "body".into();
    result.fallback_reason = None;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_standard_inbox_name_is_case_insensitive() {
        assert_eq!(
            identity("account", "inbox", 1, 7),
            identity("account", "INBOX", 1, 7)
        );
        assert_ne!(
            identity("account", "Archive", 1, 7),
            identity("account", "archive", 1, 7)
        );
    }
    #[test]
    fn ai_evidence_and_deadlines_must_exist_in_the_supplied_mail() {
        let mail = MailMessage {
            uid: 1,
            subject: "请回复".into(),
            from: "fixture".into(),
            date: "2026-10-01".into(),
            body: "请于2026-10-10前回复。".into(),
        };
        let valid = r#"{"category":"action","summary":"请回复","reason":"原文有要求","evidence":"请于2026-10-10前回复。","deadline":"2026-10-10"}"#;
        assert!(parse_analysis(valid, &mail).is_ok());
        assert!(parse_analysis(&valid.replace("2026-10-10", "2026-11-10"), &mail).is_err());
        assert!(parse_analysis(
            &valid.replace("\"deadline\":\"2026-10-10\"", "\"deadline\":\"2026-10-01\""),
            &mail
        )
        .is_err());
        assert!(
            parse_analysis(&valid.replace("\"action\"", "\"execute_command\""), &mail).is_err()
        );
    }
    #[test]
    fn promotion_priority_alias_requires_a_matching_non_substantive_purpose() {
        let mail = MailMessage {
            uid: 1,
            subject: "Optional features".into(),
            from: "Team".into(),
            date: String::new(),
            body: "Explore optional features.".into(),
        };
        let value = serde_json::json!({"category":"promotion","summary":"可选功能推广。","reason":"自愿使用邀请。","evidence":"Explore optional features.","deadline":null,"purpose":{"kind":"promotion","evidence":"Explore optional features.","substantive_notice":false}});
        assert_eq!(
            parse_analysis(&value.to_string(), &mail).unwrap().category,
            "low"
        );
        let mut mismatched = value.clone();
        mismatched["purpose"]["kind"] = "business".into();
        assert!(parse_analysis(&mismatched.to_string(), &mail).is_err());
        let mut critical = mail.clone();
        critical.body.push_str(" Your account has been suspended.");
        assert!(parse_analysis(&value.to_string(), &critical).is_err());
        let mut false_evidence = value;
        false_evidence["purpose"]["evidence"] = "Invented".into();
        assert!(parse_analysis(&false_evidence.to_string(), &mail).is_err());
    }
    #[test]
    fn verification_code_tolerates_cjk_spacing_and_omitted_presentation_body() {
        let mail = MailMessage {
            uid: 112,
            subject: "UCloud账户更换绑定邮箱".into(),
            from: "UCloud云计算团队 <system@notification.ucloud.cn>".into(),
            date: "Fri, 27 Nov 2026 18:00:11 +0800".into(),
            body: "user@example.com： 您好，您正在更换绑定邮箱！新邮箱验证码： 263369 如有问题请联系 usupport@ucloud.cn。".into(),
        };
        let reply = serde_json::json!({
            "category": "action",
            "summary": "正在更换绑定邮箱，需要验证码。",
            "reason": "一次性邮箱验证码。",
            "evidence": "新邮箱验证码：***",
            "deadline": null,
            "purpose": {
                "kind": "verification_code",
                "evidence": "更换绑定邮箱验证码",
                "substantive_notice": false
            },
            "verification": {
                "code": "263369",
                "evidence": "新邮箱验证码：263369",
                "expires_at": null,
                "valid_for_seconds": null,
                "expiry_evidence": null,
                "expired": false
            },
            "presentation": {
                "title": "UCloud账户更换绑定邮箱",
                "sender": "UCloud云计算团队 <system@notification.ucloud.cn>"
            }
        });
        let parsed = parse_analysis(&reply.to_string(), &mail).expect("valid verification code");
        assert_eq!(parsed.category, "low");
        assert_eq!(
            parsed.purpose.as_ref().map(|p| p.kind.as_str()),
            Some("verification_code")
        );
        assert_eq!(
            parsed.verification.as_ref().map(|v| v.code.as_str()),
            Some("263369")
        );
        assert_eq!(
            parsed.presentation.as_ref().map(|p| p.body.as_str()),
            Some("")
        );
        // A fabricated code must still be rejected even with normalized whitespace.
        let mut fake = reply;
        fake["verification"]["code"] = "999999".into();
        fake["verification"]["evidence"] = "新邮箱验证码：999999".into();
        assert!(parse_analysis(&fake.to_string(), &mail).is_err());
    }
}
