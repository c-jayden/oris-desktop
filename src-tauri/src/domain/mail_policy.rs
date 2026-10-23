use super::mail_review::Analysis;
use crate::integrations::mail::MailMessage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Purpose {
    pub kind: String,
    pub evidence: String,
    pub substantive_notice: bool,
}

pub fn substantive_notice(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "申请通过",
        "申请已通过",
        "审核已通过",
        "申请已获批",
        "申请被拒绝",
        "申请获批",
        "申请被拒",
        "申请拒绝",
        "审核通过",
        "审核未通过",
        "账户停用",
        "账号停用",
        "账户已停用",
        "账户被停用",
        "账号被停用",
        "账号已停用",
        "账户受限",
        "账户已激活",
        "账号已激活",
        "账户验证成功",
        "邮箱验证成功",
        "验证已完成",
        "验证通过",
        "注册成功",
        "功能已停用",
        "服务已停用",
        "安全警报",
        "异常登录",
        "密码已更改",
        "即将到期",
        "续费失败",
        "付款失败",
        "支付失败",
        "application approved",
        "application rejected",
        "has been approved",
        "has been rejected",
        "account has been suspended",
        "account is suspended",
        "account has been disabled",
        "account is disabled",
        "账户已被停用",
        "申请未通过",
        "审核失败",
        "安全通知",
        "服务到期",
        "subscription will expire",
        "account suspended",
        "account disabled",
        "security alert",
        "unusual sign-in",
        "password changed",
        "payment failed",
        "subscription expires",
        "account activated",
        "verification completed",
        "email verified",
        "registration approved",
        "account approved",
        "account rejected",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}

pub fn is_promotion(analysis: &Analysis, message: Option<&MailMessage>) -> bool {
    if analysis.category != "low" || analysis.deadline.is_some() || analysis.basis == "headers" {
        return false;
    }
    let context = format!(
        "{}\n{}\n{}\n{}",
        analysis.summary,
        analysis.reason,
        message.map(|m| m.subject.as_str()).unwrap_or(""),
        message.map(|m| m.body.as_str()).unwrap_or("")
    );
    if substantive_notice(&context) {
        return false;
    }
    if let Some(purpose) = &analysis.purpose {
        return purpose.kind == "promotion"
            && !purpose.substantive_notice
            && !purpose.evidence.trim().is_empty();
    }
    // Compatibility only for explicit prior AI classifications, never a keyword
    // in the email or a low-priority label on its own.
    let reason = format!("{} {}", analysis.reason, analysis.summary).to_lowercase();
    if [
        "不是营销",
        "并非营销",
        "非营销",
        "不是推广",
        "not a marketing",
        "not marketing",
        "not promotional",
        "not a promotional",
        "非推广",
        "非促销",
        "不是促销",
    ]
    .iter()
    .any(|phrase| reason.contains(phrase))
    {
        return false;
    }
    [
        "营销邮件",
        "推广邮件",
        "促销邮件",
        "营销通知",
        "产品功能宣传与可选使用邀请",
        "marketing email",
        "promotional email",
    ]
    .iter()
    .any(|phrase| reason.contains(phrase))
}

pub fn is_verification(analysis: &Analysis) -> bool {
    analysis
        .purpose
        .as_ref()
        .is_some_and(|purpose| purpose.kind == "verification_code")
}

pub fn is_verification_mail(analysis: &Analysis, message: Option<&MailMessage>) -> bool {
    if message.is_some_and(|mail| {
        substantive_notice(&format!(
            "{} {} {} {}",
            mail.subject, mail.body, analysis.summary, analysis.reason
        ))
    }) {
        return false;
    }
    if is_verification(analysis) {
        return true;
    }
    if analysis.purpose.is_some() || analysis.category != "action" {
        return false;
    }
    let Some(message) = message.filter(|mail| !mail.body.trim().is_empty()) else {
        return false;
    };
    let context = format!(
        "{} {} {} {}",
        analysis.summary, analysis.reason, message.subject, message.body
    );
    if substantive_notice(&context) {
        return false;
    }
    let reason = format!("{} {}", analysis.summary, analysis.reason).to_ascii_lowercase();
    [
        "要求使用验证码",
        "使用提供的验证码验证",
        "验证码完成验证",
        "one-time verification code",
    ]
    .iter()
    .any(|phrase| reason.contains(phrase))
        && code_cue(&analysis.evidence).is_some()
}

pub fn show_in_main(analysis: Option<&Analysis>, message: Option<&MailMessage>) -> bool {
    !analysis.is_some_and(|analysis| is_promotion(analysis, message))
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeCandidate {
    pub code: String,
    pub evidence: String,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub valid_for_seconds: Option<u64>,
    #[serde(default)]
    pub expiry_evidence: Option<String>,
    #[serde(default)]
    pub expired: bool,
}
impl std::fmt::Debug for CodeCandidate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CodeCandidate([redacted])")
    }
}
#[derive(Clone)]
pub struct VerifiedCode {
    pub code: String,
    pub expires_at: i64,
}

const CODE_CUES: &[&str] = &[
    "验证码",
    "校验码",
    "验证代码",
    "登录代码",
    "登入代码",
    "驗證碼",
    "动态密码",
    "一次性密码",
    "verification code",
    "security code",
    "login code",
    "sign-in code",
    "sign in code",
    "authentication code",
    "auth code",
    "one-time code",
    "one time code",
    "one-time password",
    "one time password",
    " otp ",
];
pub fn code_cue(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    CODE_CUES.iter().find_map(|cue| {
        lower
            .find(cue)
            .map(|at| text[at..at + cue.len()].to_owned())
    })
}
pub fn potential_code(message: &MailMessage) -> bool {
    code_cue(&format!("{}\n{}", message.subject, message.body)).is_some()
}

const IDENTIFIERS: &[&str] = &[
    "订单号",
    "订单编号",
    "订单",
    "发票号",
    "运单号",
    "order number",
    "order id",
    "order #",
    "invoice number",
    "invoice id",
    "invoice:",
    "tracking number",
    "receipt number",
    "reference number",
];
fn ascii_tokens(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if ch.is_ascii_alphanumeric() {
            if start.is_none() {
                start = Some(at);
            }
        } else if let Some(begin) = start.take() {
            let token = &text[begin..at];
            if (4..=10).contains(&token.len()) {
                out.push((begin, token));
            }
        }
    }
    out
}
fn code_shaped(value: &str) -> bool {
    value.bytes().any(|ch| ch.is_ascii_digit()) || value.bytes().all(|ch| ch.is_ascii_uppercase())
}
fn reverse_link(prefix: &str) -> bool {
    let prefix =
        prefix.trim_matches(|ch: char| ch.is_whitespace() || "，,：:()（）[]【】-=–".contains(ch));
    [
        "",
        "is your",
        "is the",
        "is a",
        "是",
        "是您的",
        "是你的",
        "为",
        "您的",
        "你的",
        "就是您的",
    ]
    .contains(&prefix)
}
fn semantic_code_at(text: &str, at: usize, length: usize) -> bool {
    let before_all = &text[..at];
    let after_all = &text[at + length..];
    let begin = before_all
        .char_indices()
        .rev()
        .nth(89)
        .map(|(at, _)| at)
        .unwrap_or(0);
    let before = &before_all[begin..];
    let end = after_all
        .char_indices()
        .nth(90)
        .map(|(at, _)| at)
        .unwrap_or(after_all.len());
    let after = &after_all[..end];
    let left = before.to_ascii_lowercase();
    let right = after.to_ascii_lowercase();
    let cue = CODE_CUES
        .iter()
        .filter_map(|cue| left.rfind(cue).map(|at| (at, at + cue.len())))
        .max_by_key(|(at, _)| *at);
    let other = IDENTIFIERS
        .iter()
        .filter_map(|label| left.rfind(label).map(|at| (at, at + label.len())))
        .max_by_key(|(at, _)| *at);
    if other.is_some_and(|(other, end)| {
        cue.is_none_or(|(cue, _)| other > cue)
            && !ascii_tokens(&before[end..])
                .iter()
                .any(|(_, token)| code_shaped(token))
    }) {
        return false;
    }
    if IDENTIFIERS
        .iter()
        .filter_map(|cue| right.find(cue))
        .any(|position| reverse_link(&right[..position]))
    {
        return false;
    }
    if let Some((_, end)) = cue {
        let previous = ascii_tokens(&before[end..])
            .into_iter()
            .filter(|(_, token)| code_shaped(token))
            .last();
        if let Some((position, token)) = previous {
            let tail = before[end + position + token.len()..]
                .trim()
                .trim_matches(['，', ',', '、']);
            if ["", "或", "或者", "或是", "or", "and", "和", "/"].contains(&tail) {
                return true;
            }
        } else {
            return true;
        }
    }
    CODE_CUES
        .iter()
        .filter_map(|cue| right.find(cue))
        .any(|position| reverse_link(&right[..position]))
}
pub fn valid_code_identity(message: &MailMessage, candidate: &CodeCandidate) -> bool {
    let code = &candidate.code;
    if !(4..=10).contains(&code.len())
        || !code.bytes().all(|ch| ch.is_ascii_alphanumeric())
        || [
            "code", "your", "login", "this", "please", "verify", "valid", "email",
        ]
        .contains(&code.to_ascii_lowercase().as_str())
    {
        return false;
    }
    let text = format!("{}\n{}", message.subject, message.body);
    let evidence = &candidate.evidence;
    if evidence.is_empty() || evidence.chars().count() > 400 || !text.contains(evidence) {
        return false;
    }
    if !ascii_tokens(evidence)
        .iter()
        .any(|(at, token)| *token == code && semantic_code_at(evidence, *at, code.len()))
    {
        return false;
    }
    let tokens = ascii_tokens(&text);
    if !tokens
        .iter()
        .any(|(at, token)| *token == code && semantic_code_at(&text, *at, code.len()))
    {
        return false;
    }
    // Distinct code-shaped values with their own verification context are
    // ambiguous. Repeated copies of the same exact code are not.
    !tokens.iter().any(|(at, token)| {
        *token != code && code_shaped(token) && semantic_code_at(&text, *at, token.len())
    })
}
fn duration_seconds(evidence: &str) -> Option<u64> {
    let lower = evidence.to_lowercase();
    for (unit, multiplier) in [
        ("分钟", 60),
        ("minutes", 60),
        ("minute", 60),
        ("mins", 60),
        ("seconds", 1),
        ("second", 1),
        ("秒", 1),
    ] {
        if let Some(at) = lower.find(unit) {
            let digits = lower[..at]
                .trim_end()
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>();
            if let Ok(value) = digits.parse::<u64>() {
                if value > 0 && value <= 3600 {
                    return value.checked_mul(multiplier);
                }
            }
        }
    }
    None
}
pub fn fresh_code(
    message: &MailMessage,
    candidate: &CodeCandidate,
    now: i64,
) -> Option<VerifiedCode> {
    if candidate.expired || !valid_code_identity(message, candidate) {
        return None;
    }
    let subject = message.subject.trim().to_ascii_lowercase();
    if ["fwd:", "fw:", "re:", "转发:", "转发：", "回复:", "回复："]
        .iter()
        .any(|prefix| subject.starts_with(prefix))
        || message
            .body
            .to_ascii_lowercase()
            .contains("forwarded message")
    {
        return None;
    }
    let sent = chrono::DateTime::parse_from_rfc2822(message.date.trim())
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(message.date.trim()))
        .ok()?
        .timestamp_millis();
    if sent > now + 60_000 || now.saturating_sub(sent) > 300_000 {
        return None;
    }
    let raw = format!("{}\n{}", message.subject, message.body);
    let mut expires = sent + 300_000;
    for line in raw.lines() {
        let lower = line.to_ascii_lowercase();
        let conditional = ["如果", "若", "if ", "when "]
            .iter()
            .any(|cue| lower.contains(cue));
        if !conditional
            && [
                "验证码已过期",
                "验证码已失效",
                "code has expired",
                "code is expired",
            ]
            .iter()
            .any(|cue| lower.contains(cue))
        {
            return None;
        }
        if ["有效", "valid for", "expires in", "expires at"]
            .iter()
            .any(|cue| lower.contains(cue))
        {
            if let Some(seconds) = duration_seconds(line) {
                expires = expires.min(sent.saturating_add((seconds as i64).saturating_mul(1000)));
            } else if ["分钟", "秒", "minute", "second"]
                .iter()
                .any(|unit| lower.contains(unit))
            {
                return None;
            }
            for token in line.split_whitespace() {
                if let Ok(at) = chrono::DateTime::parse_from_rfc3339(
                    token.trim_matches(['，', '。', ',', ';', '"']),
                ) {
                    expires = expires.min(at.timestamp_millis());
                }
            }
        }
    }
    if let Some(value) = &candidate.expires_at {
        if !raw.contains(value) {
            return None;
        }
        expires = expires.min(
            chrono::DateTime::parse_from_rfc3339(value)
                .ok()?
                .timestamp_millis(),
        );
    }
    if let Some(seconds) = candidate.valid_for_seconds {
        let evidence = candidate.expiry_evidence.as_ref()?;
        if !raw.contains(evidence) || duration_seconds(evidence) != Some(seconds) {
            return None;
        }
        expires = expires.min(sent.checked_add(i64::try_from(seconds).ok()?.checked_mul(1000)?)?);
    }
    if expires <= now {
        return None;
    }
    Some(VerifiedCode {
        code: candidate.code.clone(),
        expires_at: expires,
    })
}

pub const CLASSIFICATION: &str = "Also return purpose as {kind: 'account'|'business'|'promotion'|'verification_code'|'other'|'uncertain', evidence: exact source quote, substantive_notice: boolean}. Promotion means exclusively advertising, marketing, discounts or optional product invitations. If it contains a real account/application approval or rejection, suspension, security problem, expiry, payment failure or genuine business action, classify that substantive notice instead, even when mixed with advertising. Do not classify all low-priority mail as promotion. Uncertain cases remain visible. A substantive account/business notice may also contain a code: keep its substantive purpose and extract the code separately. For one-time verification codes only, return verification as {code: exact 4-10 ASCII alphanumeric token, evidence: exact nearby quote explicitly identifying it as a verification code, expires_at: exact RFC3339 expiry string from the email or null, valid_for_seconds: expiry duration or null, expiry_evidence: exact duration quote or null, expired: boolean}; otherwise verification MUST be null. Never use an order/invoice/tracking number as a code. Extract only a code explicitly present; never infer, repair or invent characters. A verification link without a code is an account action, not verification_code. Do not echo the code in summary/reason/evidence/purpose fields; quote the code only inside verification. Historical code extraction never authorizes a popup or clipboard action.";

#[cfg(test)]
mod tests {
    use super::*;
    fn message(body: &str) -> MailMessage {
        MailMessage {
            uid: 1,
            subject: "登录验证".into(),
            from: "Example <security@example.test>".into(),
            date: "2026-10-16T04:00:00Z".into(),
            body: body.into(),
        }
    }
    fn analysis(reason: &str) -> Analysis {
        Analysis {
            presentation: None,
            output_language: "zh".into(),
            purpose: None,
            verification: None,
            basis: "body".into(),
            fallback_reason: None,
            category: "low".into(),
            summary: "功能介绍".into(),
            reason: reason.into(),
            evidence: "功能".into(),
            deadline: None,
        }
    }
    fn candidate(code: &str, evidence: &str) -> CodeCandidate {
        CodeCandidate {
            code: code.into(),
            evidence: evidence.into(),
            expires_at: None,
            valid_for_seconds: None,
            expiry_evidence: None,
            expired: false,
        }
    }
    fn now() -> i64 {
        chrono::DateTime::parse_from_rfc3339("2026-10-16T04:01:00Z")
            .unwrap()
            .timestamp_millis()
    }
    #[test]
    fn marketing_requires_explicit_classification_and_protects_real_account_notices() {
        let low = analysis("一般信息，无需操作");
        assert!(!is_promotion(&low, Some(&message("新功能"))));
        let promo = analysis("这是一封产品功能营销邮件");
        assert!(is_promotion(&promo, Some(&message("欢迎体验新功能"))));
        for body in [
            "优惠活动。您的账户已停用，请申诉。",
            "营销内容。您的账户申请已通过，请继续设置。",
            "Product promotion. Your application has been approved.",
            "营销邮件，但支付失败，请更新付款方式",
        ] {
            assert!(!is_promotion(&promo, Some(&message(body))));
        }
        assert!(!is_promotion(
            &analysis("This is not a promotional email"),
            Some(&message("Update"))
        ));
        let mut typed = promo.clone();
        typed.purpose = Some(Purpose {
            kind: "uncertain".into(),
            evidence: "功能".into(),
            substantive_notice: false,
        });
        assert!(!is_promotion(&typed, None));
        typed.purpose = Some(Purpose {
            kind: "promotion".into(),
            evidence: "功能".into(),
            substantive_notice: true,
        });
        assert!(!is_promotion(&typed, None));
    }
    #[test]
    fn code_must_be_exact_and_near_its_own_verification_label_not_an_order_number() {
        let mail = message("您的验证码：482916。订单号：739104。");
        assert!(valid_code_identity(&mail, &candidate("482916", &mail.body)));
        assert!(!valid_code_identity(
            &mail,
            &candidate("739104", &mail.body)
        ));
        assert!(!valid_code_identity(
            &mail,
            &candidate("482917", &mail.body)
        ));
        assert!(!valid_code_identity(&mail, &candidate("8291", &mail.body)));
        assert!(!valid_code_identity(
            &mail,
            &candidate("482916", "验证码482916但这段话不在原文")
        ));
    }
    #[test]
    fn common_login_labels_and_code_first_layouts_are_supported_but_ambiguity_is_not() {
        for body in [
            "123456 is your verification code.",
            "Your login code: 123456",
            "Sign-in code: 123456",
            "Authentication code: 123456",
            "123456 是您的登录代码。",
            "登录代码：123456。订单号：998877。",
            "Order number: 998877. Your verification code is 123456.",
            "Order number: 998877. 123456 is your login code.",
        ] {
            let mail = message(body);
            assert!(
                valid_code_identity(&mail, &candidate("123456", body)),
                "{body}"
            );
        }
        for body in [
            "Order number: 123456. Your verification code is 998877.",
            "123456 is your order number. Your login code is 998877.",
            "验证码：123456。备用验证码：998877。",
            "登录代码：123456 或 998877。",
        ] {
            let mail = message(body);
            assert!(
                !valid_code_identity(&mail, &candidate("123456", body)),
                "{body}"
            );
        }
        let mail = message("Your verification code is 123456. Again: 123456.");
        assert!(valid_code_identity(&mail, &candidate("123456", &mail.body)));
    }
    #[test]
    fn freshness_expiry_forwarding_and_missing_dates_fail_closed() {
        let mut mail = message("Your verification code is 482916. Valid for 5 minutes.");
        let mut code = candidate("482916", &mail.body);
        assert!(fresh_code(&mail, &code, now()).is_some());
        assert!(fresh_code(&mail, &code, now() + 300_000).is_none());
        mail.date.clear();
        assert!(fresh_code(&mail, &code, now()).is_none());
        mail = message("您的验证码：482916。有效期30秒。");
        code = candidate("482916", &mail.body);
        assert!(fresh_code(&mail, &code, now()).is_none());
        mail = message("验证码：482916。验证码已过期。");
        code = candidate("482916", &mail.body);
        assert!(fresh_code(&mail, &code, now()).is_none());
        mail = message("Your verification code is 482916. Valid for thirty seconds.");
        code = candidate("482916", &mail.body);
        assert!(fresh_code(&mail, &code, now()).is_none());
        mail = message("验证码：482916");
        mail.subject = "Fwd: code".into();
        code = candidate("482916", &mail.body);
        assert!(fresh_code(&mail, &code, now()).is_none());
        mail.subject = "Code".into();
        code.valid_for_seconds = Some(600);
        code.expiry_evidence = Some("valid for 10 minutes".into());
        assert!(fresh_code(&mail, &code, now()).is_none());
        mail = message("验证码：482916。有效期至 2026-10-16T04:00:30Z。");
        code = candidate("482916", &mail.body);
        code.expires_at = Some("2026-10-16T04:00:30Z".into());
        assert!(fresh_code(&mail, &code, now()).is_none());
        mail = message("验证码：482916。");
        mail.date = "2026-10-16T04:05:00Z".into();
        code = candidate("482916", &mail.body);
        assert!(fresh_code(&mail, &code, now()).is_none());
    }
}

// Unlike alert extraction, speech suppression also covers multiple possible codes.
// Context distinguishes verification values from order/invoice identifiers.
pub fn spoken_codes(message: &MailMessage) -> Vec<String> {
    let input = format!("{}\n{}", message.subject, message.body);
    ascii_tokens(&input)
        .into_iter()
        .filter(|(at, token)| {
            (code_shaped(token) || explicit_code_token(&input, *at, token.len()))
                && semantic_code_at(&input, *at, token.len())
        })
        .map(|(_, token)| token.to_owned())
        .collect()
}
pub fn reject_spoken_codes(message: &MailMessage, text: &str) -> Result<(), String> {
    if spoken_codes(message).iter().any(|code| text.contains(code)) {
        Err("摘要包含验证码，未播报；请重试整理".into())
    } else {
        Ok(())
    }
}
#[cfg(test)]
mod spoken_code_tests {
    use super::*;
    #[test]
    fn mixed_business_localization_cannot_repeat_codes_but_keeps_order_numbers() {
        let mail = MailMessage {
            uid: 1,
            subject: "Account update".into(),
            from: "Fixture".into(),
            date: String::new(),
            body: "Your account settings changed. Verification code: 482916. Order number: 773311."
                .into(),
        };
        assert!(reject_spoken_codes(
            &mail,
            "The email says account settings changed. Use 482916."
        )
        .is_err());
        assert!(reject_spoken_codes(&mail, "邮件提到账户设置更新，验证码为482916。").is_err());
        assert!(reject_spoken_codes(
            &mail,
            "The email reports an account update for order 773311."
        )
        .is_ok());
        for code in ["aBcDef", "abcdef"] {
            let mut mail = mail.clone();
            mail.body = format!("Account update. Verification code: {code}. Order number: 773311.");
            assert!(reject_spoken_codes(&mail, &format!("Use {code}.")).is_err());
            assert!(reject_spoken_codes(&mail, "Account update for order 773311.").is_ok());
        }
    }
}

fn explicit_code_token(text: &str, at: usize, length: usize) -> bool {
    let left = text[..at].to_ascii_lowercase();
    let right = text[at + length..].to_ascii_lowercase();
    CODE_CUES.iter().any(|cue| {
        left.rfind(cue).is_some_and(|end| {
            let gap = left[end + cue.len()..]
                .trim_matches(|c: char| c.is_whitespace() || "：:=\"'，,".contains(c));
            ["", "is", "为", "是"].contains(&gap)
        }) || right
            .find(cue)
            .is_some_and(|end| reverse_link(&right[..end]))
    })
}
