// Decide which mail may be spoken, filtered or treated as a verification-code notification.
use super::mail_review::Analysis;
use crate::integrations::mail::MailMessage;
use serde::{Deserialize, Serialize};

fn null_as_false<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<bool>::deserialize(deserializer)?.unwrap_or(false))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Purpose {
    pub kind: String,
    pub evidence: String,
    #[serde(default, deserialize_with = "null_as_false")]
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
    #[serde(default, deserialize_with = "null_as_false")]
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
            .rfind(|(_, token)| code_shaped(token));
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
pub(crate) fn match_source_quote<'a>(source: &'a str, quote: &str) -> Option<&'a str> {
    let trimmed = quote.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(start) = source.find(quote) {
        return source.get(start..start + quote.len());
    }
    if let Some(start) = source.find(trimmed) {
        return source.get(start..start + trimmed.len());
    }
    fn cjk_punct(ch: char) -> bool {
        matches!(
            ch,
            '：' | '，' | '。' | '；' | '！' | '？' | '（' | '）' | '【' | '】' | '、'
        )
    }
    fn normalized(text: &str) -> (String, Vec<usize>) {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut output = String::new();
        let mut offsets = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            let (start, ch) = chars[index];
            if ch.is_whitespace() {
                let prev_cjk = output.chars().last().is_some_and(cjk_punct);
                let mut next = index + 1;
                while next < chars.len() && chars[next].1.is_whitespace() {
                    next += 1;
                }
                let next_cjk = chars.get(next).is_some_and(|(_, c)| cjk_punct(*c));
                if !output.is_empty() && next < chars.len() && !prev_cjk && !next_cjk {
                    output.push(' ');
                    offsets.push(start);
                }
                index = next;
            } else {
                output.push(ch);
                offsets.extend((0..ch.len_utf8()).map(|i| start + i));
                index += 1;
            }
        }
        offsets.push(text.len());
        (output, offsets)
    }
    let (haystack, offsets) = normalized(source);
    let (needle, _) = normalized(trimmed);
    if needle.is_empty() {
        return None;
    }
    let start = haystack.find(&needle)?;
    source.get(offsets[start]..offsets[start + needle.len()])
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
    if evidence.is_empty() || evidence.chars().count() > 400 {
        return false;
    }
    let Some(matched_evidence) = match_source_quote(&text, evidence) else {
        return false;
    };
    if !ascii_tokens(matched_evidence)
        .iter()
        .any(|(at, token)| *token == code && semantic_code_at(matched_evidence, *at, code.len()))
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
fn chinese_number(text: &str) -> Option<u64> {
    let trimmed = text.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    let digits: String = trimmed
        .chars()
        .rev()
        .take_while(|c| "零〇一二两三四五六七八九十".contains(*c))
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if digits.is_empty() {
        return None;
    }
    let digit = |c: char| match c {
        '零' | '〇' => Some(0_u64),
        '一' => Some(1),
        '二' | '两' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    };
    let chars: Vec<char> = digits.chars().collect();
    match chars.as_slice() {
        ['十'] => Some(10),
        ['十', b] => digit(*b).map(|v| 10 + v),
        [a, '十'] => digit(*a).map(|v| v * 10),
        [a, '十', b] => Some(digit(*a)? * 10 + digit(*b)?),
        [a] => digit(*a),
        _ => None,
    }
}

fn all_duration_seconds(evidence: &str) -> Vec<u64> {
    let lower = evidence.to_lowercase();
    let mut found = Vec::new();
    for (unit, multiplier) in [
        ("分钟", 60_u64),
        ("minutes", 60),
        ("minute", 60),
        ("mins", 60),
        ("min", 60),
        ("seconds", 1),
        ("second", 1),
        ("secs", 1),
        ("sec", 1),
        ("秒", 1),
        ("小时", 3_600),
        ("hours", 3_600),
        ("hour", 3_600),
        ("hrs", 3_600),
        ("hr", 3_600),
        ("天", 86_400),
        ("days", 86_400),
        ("day", 86_400),
    ] {
        let ascii_unit = unit.is_ascii();
        for (at, _) in lower.match_indices(unit) {
            let after = &lower[at + unit.len()..];
            if ascii_unit && after.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let raw_prefix = lower[..at].trim_end();
            if unit == "小时" && raw_prefix.ends_with('半') {
                found.push(1_800);
                continue;
            }
            let prefix = if unit == "小时" {
                raw_prefix.trim_end_matches('个').trim_end()
            } else {
                raw_prefix
            };
            let digits: String = prefix
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            let parsed = if !digits.is_empty() {
                let before_digits = &prefix[..prefix.len() - digits.len()];
                if ascii_unit && before_digits.ends_with(|c: char| c.is_ascii_alphabetic()) {
                    None
                } else {
                    digits.parse::<u64>().ok()
                }
            } else {
                chinese_number(prefix)
            };
            if let Some(value) = parsed {
                if value > 0 && value <= 3600 {
                    if let Some(secs) = value.checked_mul(multiplier) {
                        found.push(secs);
                    }
                }
            }
        }
    }
    found
}

fn duration_seconds(evidence: &str) -> Option<u64> {
    all_duration_seconds(evidence).into_iter().next()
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
        if match_source_quote(&raw, value).is_none() {
            return None;
        }
        expires = expires.min(
            chrono::DateTime::parse_from_rfc3339(value.trim())
                .ok()?
                .timestamp_millis(),
        );
    }
    if let Some(seconds) = candidate.valid_for_seconds {
        let evidence = candidate.expiry_evidence.as_ref()?;
        let matched = match_source_quote(&raw, evidence)?;
        if !all_duration_seconds(matched).contains(&seconds) {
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

pub const CLASSIFICATION: &str = "The category field is priority only: action, important or low. Put promotion in purpose.kind, never in category; an exclusively promotional email has category low. Also return purpose as {kind: 'account'|'business'|'promotion'|'verification_code'|'other'|'uncertain', evidence: exact source quote, substantive_notice: boolean}. Promotion means exclusively advertising, marketing, discounts or optional product invitations. Testimonials and illustrative customer stories in a product campaign are not real action requests or account changes for the recipient. If it contains a real account/application approval or rejection, suspension, security problem, expiry, payment failure or genuine business action, classify that substantive notice instead, even when mixed with advertising. Do not classify all low-priority mail as promotion. Uncertain cases remain visible. A substantive account/business notice may also contain a code: keep its substantive purpose and extract the code separately. For one-time verification codes only, return verification as {code: exact 4-10 ASCII alphanumeric token, evidence: exact nearby quote explicitly identifying it as a verification code, expires_at: exact RFC3339 expiry string from the email or null, valid_for_seconds: expiry duration or null, expiry_evidence: exact duration quote or null, expired: boolean}; otherwise verification MUST be null. Never use an order/invoice/tracking number as a code. Extract only a code explicitly present; never infer, repair or invent characters. A verification link without a code is an account action, not verification_code. Do not echo the code in summary/reason/evidence/purpose fields; quote the code only inside verification. Historical code extraction never authorizes a popup or clipboard action.";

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

#[cfg(test)]
#[path = "mail_policy/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mail_policy/spoken_code_tests.rs"]
mod spoken_code_tests;
