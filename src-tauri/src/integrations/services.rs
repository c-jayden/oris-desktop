// Shared AI and speech provider contracts, output validation and request construction.
mod classification;
mod reminders;
pub(crate) use reminders::draft_reminders;
mod http;
mod speech;
#[cfg(test)]
use classification::analyze_with_fallback;
pub use classification::{
    analyze_mail_with_auth, analyze_sms_with_auth, localize_mail_with_auth, review_missing,
    MailAnalysisError,
};
use http::{client, endpoint, request_json, request_json_detailed};
#[cfg(test)]
use speech::speech_payload;
#[cfg(test)]
pub use speech::synthesize_for_settings;
pub use speech::{
    build_speech_request_auth, is_supported_provider as is_supported_speech_provider,
    speech_account_fingerprint_with, synthesize_with_auth, test_minimax_with_auth,
    test_openai_tts_with_auth, SpeechError, SpeechRequestAuth,
};

#[cfg(test)]
use crate::domain::model::{EventRecord, SpeechSettings};
#[path = "voices.rs"]
mod voices;
pub use voices::{available_voices, Voice};
// Call MiniMax for audio and the configured AI service for message summaries.
use crate::domain::model::{Settings, SummarySettings};
use crate::domain::summary_retry::{FailureKind, SummaryFailure};
#[cfg(test)]
use crate::storage::secrets::get_secret;
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::{Duration, Instant};
tokio::task_local! { pub static SUMMARY_ATTEMPT: String; pub static CONTENT_STAGE: String; }

const MAX_AUDIO_BYTES: usize = 20 * 1024 * 1024;
const MAX_SUMMARY_RESPONSE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone)]
pub struct UsageRecord {
    pub provider: String,
    pub kind: String,
    pub input_chars: u64,
    pub output_chars: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

type UsageHook = std::sync::Arc<dyn Fn(UsageRecord) + Send + Sync>;
static USAGE_HOOK: std::sync::RwLock<Option<UsageHook>> = std::sync::RwLock::new(None);

pub fn set_usage_hook(hook: UsageHook) {
    if let Ok(mut guard) = USAGE_HOOK.write() {
        *guard = Some(hook);
    }
}

pub(crate) fn emit_usage(record: UsageRecord) {
    if let Ok(guard) = USAGE_HOOK.read() {
        if let Some(hook) = guard.as_ref() {
            hook(record);
        }
    }
}

pub const MAIL_PRESENTATION_POLICY: &str = " Translate ALL presentation prose into the target language, including subjects, sender display names, organization names, teams, products and service names in body and speech. Use natural established local names (Chinese examples: Amazon Solution Provider Services Team = 亚马逊解决方案提供商服务团队; Solution Provider Portal = 解决方案提供商平台; Identity Verification Request Update = 身份验证申请进展). Preserve personal names such as Jayden H exactly, and preserve every URL and email address byte-for-byte. Preserve readable translated link labels and link destinations. Never add destinations, execute HTML, or follow links. Preserve facts and uncertainty; do not invent details. Translation is based only on the supplied body excerpt.";

#[cfg(test)]
fn validate_presentations(
    presentations: &[crate::domain::model::MailPresentation],
    inputs: &[Value],
) -> Result<(), String> {
    if presentations.len() != inputs.len() {
        return Err("邮件译文未覆盖全部原始邮件".into());
    }
    let mut seen = HashSet::new();
    for presentation in presentations {
        let input = inputs
            .iter()
            .find(|input| input["id"].as_str() == Some(&presentation.event_id))
            .ok_or("邮件译文引用了未知原文")?;
        if !seen.insert(&presentation.event_id) {
            return Err("邮件译文重复引用原文".into());
        }
        validate_mail_presentation(
            presentation,
            input["subject"].as_str().unwrap_or(""),
            input["sender"].as_str().unwrap_or(""),
            input["body"].as_str().unwrap_or(""),
        )?;
    }
    Ok(())
}

pub fn validate_mail_presentation(
    value: &crate::domain::model::MailPresentation,
    subject: &str,
    sender: &str,
    body: &str,
) -> Result<(), String> {
    if (!subject.trim().is_empty() && value.title.trim().is_empty())
        || value.title.chars().count() > 1000
        || (!sender.trim().is_empty() && value.sender.trim().is_empty())
        || value.sender.chars().count() > 1000
        || (!body.trim().is_empty() && value.body.trim().is_empty())
        || value.body.chars().count() > 36_000
    {
        return Err("邮件译文缺少标题、发件人或正文".into());
    }
    // Destinations remain evidence, not model-authored instructions. Require all
    // supplied URLs and addresses, and reject any invented URL or address.
    let original = format!("{subject}\n{sender}\n{body}");
    let translated = format!("{}\n{}\n{}", value.title, value.sender, value.body);
    if link_tokens(&original) != link_tokens(&translated) {
        return Err("邮件译文修改了链接或邮箱地址".into());
    }
    Ok(())
}
pub(super) fn link_tokens(text: &str) -> std::collections::BTreeSet<String> {
    let mut result = std::collections::BTreeSet::new();
    let folded = text.to_ascii_lowercase();
    let mut cursor = 0;
    while cursor < text.len() {
        let tail = &folded[cursor..];
        let start = match (tail.find("https://"), tail.find("http://")) {
            (Some(a), Some(b)) => cursor + a.min(b),
            (Some(a), None) | (None, Some(a)) => cursor + a,
            _ => break,
        };
        let explicit = start > 0 && text.as_bytes()[start - 1] == b'<';
        let end = text[start..]
            .find(|ch: char| {
                ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | '，' | '。' | '；')
            })
            .map(|n| start + n)
            .unwrap_or(text.len());
        let mut value = &text[start..end];
        if !explicit {
            value = value.trim_end_matches([',', '.', ';']);
            while value.ends_with(')') && value.matches(')').count() > value.matches('(').count() {
                value = &value[..value.len() - 1];
            }
        }
        result.insert(value.to_owned());
        cursor = end.max(start + 7);
    }
    let bytes = text.as_bytes();
    for (at, _) in bytes.iter().enumerate().filter(|(_, b)| **b == b'@') {
        let mut start = at;
        while start > 0
            && (bytes[start - 1].is_ascii_alphanumeric() || b"._%+-".contains(&bytes[start - 1]))
        {
            start -= 1;
        }
        let mut end = at + 1;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || b".-".contains(&bytes[end]))
        {
            end += 1;
        }
        if start < at && end > at + 1 {
            result.insert(text[start..end].trim_end_matches('.').into());
        }
    }
    result
}

#[derive(Debug, Clone)]
pub struct SummaryResult {
    pub content: Option<crate::domain::content::ContentState>,
    pub mail_presentations: Vec<crate::domain::model::MailPresentation>,
    pub output_language: String,
    pub text: String,
    pub covered_event_ids: Vec<String>,
}

#[cfg(test)]
fn summary_inputs(events: &[EventRecord]) -> Vec<Value> {
    events
        .iter()
        .map(|event| {
            if event.source_kind == "mail" {
                let (sender, body) = crate::domain::spoken::email_parts(&event.body).unwrap_or(("", &event.body));
                let mail = super::mail::MailMessage { uid: 0, subject: event.title.clone(), from: sender.into(), date: String::new(), body: body.into() };
                let available = super::mail::body_usable(&mail);
                json!({"id":event.id,"kind":"mail","sender":sender,"subject":event.title.clone(),"body_available":available,"body":if available {body.to_owned()} else {String::new()},"created_at":event.created_at})
            } else if event.source_kind == "sms" {
                json!({"id":event.id,"kind":"sms","channel":"text_message","source_label_unverified":event.title,"signature_unverified":crate::domain::sms_policy::signature(&event.body),"body":event.body.clone(),"created_at":event.created_at})
            } else {
                json!({"id":event.id,"kind":event.source_kind,"source":event.source,"conversation_id":event.conversation_id,"title":event.title.clone(),"body":event.body.clone(),"created_at":event.created_at})
            }
        })
        .collect()
}

// Send message text as data and request a small structured summary.
#[cfg(test)]
async fn request_summary(
    config: &SummarySettings,
    language: &str,
    inputs: Vec<Value>,
    require_all: bool,
) -> Result<SummaryResult, SummaryFailure> {
    let input_count = inputs.len();
    let code_sources: Vec<_> = inputs
        .iter()
        .filter(|input| matches!(input["kind"].as_str(), Some("mail" | "sms")))
        .map(|input| super::mail::MailMessage {
            uid: 0,
            subject: input["subject"].as_str().unwrap_or("").into(),
            from: String::new(),
            date: String::new(),
            body: input["body"].as_str().unwrap_or("").into(),
        })
        .collect();
    let allowed_ids: HashSet<String> = inputs
        .iter()
        .filter_map(|event| event["id"].as_str().map(str::to_string))
        .collect();
    if allowed_ids.len() != inputs.len() {
        return Err("Summary source event IDs must be present and unique".into());
    }
    let mut instructions = crate::domain::spoken::policy(
        inputs
            .iter()
            .map(|input| input["kind"].as_str().unwrap_or("")),
        require_all,
    );
    instructions.push_str(crate::domain::spoken::language_policy(language));
    instructions.push_str(crate::domain::spoken::style_policy(&config.style));
    let content = content_json(config, instructions, json!({"events": inputs})).await?;
    let mut result = parse_summary(content, &allowed_ids, require_all)?;
    crate::domain::spoken::validate_length(&result.text, language, input_count)?;
    for mail in code_sources {
        crate::domain::mail_policy::reject_spoken_codes(&mail, &result.text)?;
    }

    result.output_language = language.into();
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SummaryResponse {
    #[serde(default)]
    mail_presentations: Vec<crate::domain::model::MailPresentation>,
    summary: String,
    source_ids: Vec<String>,
}

// Accept only message IDs that were actually included in this summary request.
fn parse_summary(
    content: Value,
    allowed_ids: &HashSet<String>,
    require_all: bool,
) -> Result<SummaryResult, String> {
    let parsed: SummaryResponse = serde_json::from_value(content).map_err(|_| {
        "Summary response did not contain the required summary and source IDs".to_string()
    })?;
    let cleaned = crate::domain::spoken::clean_summary(&parsed.summary);
    let summary = cleaned.as_str();
    if summary.is_empty() || summary.chars().count() > 1_200 {
        return Err("Summary was empty or exceeded 1,200 characters".into());
    }
    if parsed.source_ids.is_empty() || parsed.source_ids.iter().any(|id| !allowed_ids.contains(id))
    {
        return Err("Summary referenced missing or unknown source event IDs".into());
    }
    let covered: HashSet<String> = parsed.source_ids.iter().cloned().collect();
    if covered.len() != parsed.source_ids.len() || (require_all && covered != *allowed_ids) {
        return Err("Summary did not cover each required source event exactly once".into());
    }
    Ok(SummaryResult {
        content: None,
        mail_presentations: parsed.mail_presentations,
        output_language: "zh".into(),
        text: summary.to_string(),
        covered_event_ids: parsed.source_ids,
    })
}

pub async fn test_summary_with_auth(
    auth: &SummaryRequestAuth,
    language: &str,
) -> Result<String, String> {
    let inputs = vec![json!({
        "id": "oris-connection-test", "source": "ORIS local test",
        "title": "Connection test", "body": "This is a test record. No user data is included."
    })];
    let allowed_ids: HashSet<String> = ["oris-connection-test".to_string()].into_iter().collect();
    let mut instructions = crate::domain::spoken::policy([""], true);
    instructions.push_str(crate::domain::spoken::language_policy(language));
    instructions.push_str(crate::domain::spoken::style_policy(&auth.summary.style));
    let content = content_json_with_auth(auth, instructions, json!({"events": inputs}))
        .await
        .map_err(|failure| failure.message)?;
    let result = parse_summary(content, &allowed_ids, true)?;
    crate::domain::spoken::validate_length(&result.text, language, 1)?;
    log::info!("SUMMARY_TEST_OK valid_summary_with_source_id");
    Ok("Summary provider returned a valid summary with its source ID".into())
}

#[cfg(test)]
pub async fn test_summary(config: &SummarySettings, language: &str) -> Result<String, String> {
    request_summary(
        config,
        language,
        vec![json!({
            "id": "oris-connection-test", "source": "ORIS local test",
            "title": "Connection test", "body": "This is a test record. No user data is included."
        })],
        true,
    )
    .await
    .map_err(|failure| failure.message)?;
    log::info!("SUMMARY_TEST_OK valid_summary_with_source_id");
    Ok("Summary provider returned a valid summary with its source ID".into())
}

pub(super) fn check_summary_origin(
    bound_origin: Option<&str>,
    raw_url: &str,
    label: &str,
) -> Result<(), SummaryFailure> {
    let Some(bound) = bound_origin.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let target =
        crate::domain::model::OpenAiSpeechSettings::origin_of_url(raw_url).ok_or_else(|| {
            SummaryFailure::new(FailureKind::Configuration, format!("{label}服务地址无效"))
        })?;
    if bound != target {
        return Err(SummaryFailure::new(
            FailureKind::Configuration,
            format!("{label}服务地址已更换，请重新保存新地址对应的 API Key"),
        ));
    }
    Ok(())
}

pub(crate) fn snapshot_fallback_credentials_with<F>(
    config: &SummarySettings,
    read_secret: F,
) -> Option<(SummarySettings, String)>
where
    F: FnOnce(&str) -> Result<Option<String>, String>,
{
    let (fb_url, fb_model, fb_slot) = config.fallback_target()?;
    let bound = if fb_slot == "summary" {
        config
            .bound_origin_for_slot("summary")
            .map(str::to_owned)
            .or_else(|| crate::domain::model::OpenAiSpeechSettings::origin_of_url(&config.base_url))
    } else {
        config.bound_origin_for_slot(fb_slot).map(str::to_owned)
    };
    if check_summary_origin(bound.as_deref(), &fb_url, "回退模型").is_err() {
        return None;
    }
    let fb_secret = read_secret(fb_slot).ok().flatten()?;
    let mut fallback = config.clone();
    fallback.base_url = fb_url;
    fallback.model = fb_model;
    fallback.fallback_enabled = false;
    Some((fallback, fb_secret))
}

pub fn build_summary_fallback_test_auth<F>(
    config: &SummarySettings,
    read_secret: F,
) -> Result<(SummarySettings, String), String>
where
    F: FnOnce(&str) -> Result<Option<String>, String>,
{
    let Some((base_url, model, slot)) = config.fallback_target() else {
        return Err("请先开启回退模型并填写模型标识".into());
    };
    let bound = if slot == "summary" {
        config
            .bound_origin_for_slot("summary")
            .map(str::to_owned)
            .or_else(|| crate::domain::model::OpenAiSpeechSettings::origin_of_url(&config.base_url))
    } else {
        config.bound_origin_for_slot(slot).map(str::to_owned)
    };
    check_summary_origin(bound.as_deref(), &base_url, "回退模型").map_err(|e| e.message)?;
    let secret = read_secret(slot)?
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| {
            if config.fallback_reuse_key {
                "主 AI 摘要 API Key 尚未配置，无法复用给回退模型".to_string()
            } else {
                "回退模型 API Key 尚未配置".to_string()
            }
        })?;
    let mut temp = config.clone();
    temp.base_url = base_url;
    temp.model = model;
    temp.fallback_enabled = false;
    Ok((temp, secret))
}

pub async fn test_summary_fallback_with_auth(
    temp: &SummarySettings,
    secret: &str,
    language: &str,
) -> Result<String, String> {
    let prompt = format!(
        "{}{}{}",
        crate::domain::spoken::policy(["webhook"], true),
        crate::domain::spoken::language_policy(language),
        crate::domain::spoken::style_policy(&temp.style),
    );
    let input = json!({"events": [{
        "id": "oris-connection-test", "source": "ORIS local test",
        "title": "Connection test", "body": "This is a test record. No user data is included."
    }]});
    let content = content_json_attempt(temp, secret, prompt, &input, 512, "summary_fallback")
        .await
        .map_err(|failure| failure.message)?;
    let mut allowed = HashSet::new();
    allowed.insert("oris-connection-test".to_string());
    parse_summary(content, &allowed, true)?;
    Ok("Fallback summary provider returned a valid summary with its source ID".into())
}

#[cfg(test)]
pub async fn test_summary_fallback(
    config: &SummarySettings,
    language: &str,
) -> Result<String, String> {
    let (temp, secret) = build_summary_fallback_test_auth(config, get_secret)?;
    test_summary_fallback_with_auth(&temp, &secret, language).await
}

fn content_payload(
    config: &SummarySettings,
    prompt: String,
    input: &Value,
    token_limit: u32,
) -> Value {
    let mut payload = json!({
        "model": config.model,
        "stream": false,
        "messages": [
            {"role": "system", "content": prompt},
            {"role": "user", "content": input.to_string()}
        ]
    });
    let model = config.model.to_ascii_lowercase();
    let name = model.rsplit('/').next().unwrap_or(&model);
    let mut parts = name.split(['-', '.']);
    let uses_completion_limit = match parts.next() {
        Some("gpt") => parts
            .next()
            .and_then(|major| major.parse::<u32>().ok())
            .is_some_and(|major| major >= 5),
        Some("o1" | "o3" | "o4") => true,
        _ => false,
    };
    let limit_key = if uses_completion_limit {
        "max_completion_tokens"
    } else {
        "max_tokens"
    };
    payload[limit_key] = json!(token_limit);
    if model.starts_with("qwen3.8-max") || model.starts_with("qwen3.8-flash") {
        payload["enable_thinking"] = json!(false);
    }
    payload
}
#[derive(Clone)]
pub struct SummaryRequestAuth {
    pub summary: SummarySettings,
    pub output_language: String,
    pub primary_secret: String,
    pub fallback: Option<(SummarySettings, String)>,
    pub fingerprint: String,
}

/// Compute a version fingerprint covering BOTH primary and fallback summary endpoints, models,
/// bound origins, language, style, context budget, and both primary + fallback key hashes.
pub fn summary_auth_fingerprint_with<F>(settings: &Settings, mut read_secret: F) -> String
where
    F: FnMut(&str) -> Result<Option<String>, String>,
{
    let primary_hash = read_secret("summary")
        .ok()
        .flatten()
        .filter(|v| !v.trim().is_empty())
        .map(|s| crate::storage::db::token_hash(&s))
        .unwrap_or_default();
    let fallback_hash = read_secret("summary_fallback")
        .ok()
        .flatten()
        .filter(|v| !v.trim().is_empty())
        .map(|s| crate::storage::db::token_hash(&s))
        .unwrap_or_default();
    let s = &settings.summary;
    crate::storage::db::token_hash(&format!(
        "{}|{}|{}|{}|{}|{:?}|{}|{}|{}|{}|{:?}|{}|{}",
        settings.output_language,
        s.base_url.trim(),
        s.model.trim(),
        s.style,
        s.context_tokens,
        s.credential_origin,
        s.fallback_enabled,
        s.fallback_base_url.trim(),
        s.fallback_model.trim(),
        s.fallback_reuse_key,
        s.fallback_credential_origin,
        primary_hash,
        fallback_hash,
    ))
}

/// Capture an indivisible same-version `(summary settings, primary key, fallback pair, fingerprint)`
/// snapshot after validating model presence and bound origins.
pub fn build_summary_request_auth<F>(
    settings: &Settings,
    mut read_secret: F,
) -> Result<SummaryRequestAuth, SummaryFailure>
where
    F: FnMut(&str) -> Result<Option<String>, String>,
{
    let config = &settings.summary;
    if config.model.trim().is_empty() {
        return Err("Summary model is required".into());
    }
    check_summary_origin(
        config.bound_origin_for_slot("summary"),
        &config.base_url,
        "AI 摘要",
    )?;
    let primary_secret = read_secret("summary")?
        .filter(|v| !v.trim().is_empty())
        .ok_or("Summary API key is not configured")?;
    let fallback_raw = read_secret("summary_fallback")
        .ok()
        .flatten()
        .filter(|v| !v.trim().is_empty());
    let fallback = snapshot_fallback_credentials_with(config, |slot| {
        if slot == "summary" {
            Ok(Some(primary_secret.clone()))
        } else {
            Ok(fallback_raw.clone())
        }
    });
    let primary_hash = crate::storage::db::token_hash(&primary_secret);
    let fallback_hash = fallback_raw
        .as_deref()
        .map(crate::storage::db::token_hash)
        .unwrap_or_default();
    let fingerprint = crate::storage::db::token_hash(&format!(
        "{}|{}|{}|{}|{}|{:?}|{}|{}|{}|{}|{:?}|{}|{}",
        settings.output_language,
        config.base_url.trim(),
        config.model.trim(),
        config.style,
        config.context_tokens,
        config.credential_origin,
        config.fallback_enabled,
        config.fallback_base_url.trim(),
        config.fallback_model.trim(),
        config.fallback_reuse_key,
        config.fallback_credential_origin,
        primary_hash,
        fallback_hash,
    ));
    Ok(SummaryRequestAuth {
        summary: config.clone(),
        output_language: settings.output_language.clone(),
        primary_secret,
        fallback,
        fingerprint,
    })
}

#[cfg(test)]
pub(crate) async fn content_json(
    config: &SummarySettings,
    prompt: String,
    input: Value,
) -> Result<Value, SummaryFailure> {
    let settings = Settings {
        summary: config.clone(),
        ..Default::default()
    };
    let auth = build_summary_request_auth(&settings, get_secret)?;
    content_json_with_auth(&auth, prompt, input).await
}

pub(crate) async fn content_json_with_auth(
    auth: &SummaryRequestAuth,
    prompt: String,
    input: Value,
) -> Result<Value, SummaryFailure> {
    let config = &auth.summary;
    let secret = auth.primary_secret.as_str();
    let fallback_snapshot = auth.fallback.as_ref();
    static CONTENT_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let queued = Instant::now();
    static BACKGROUND_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _background = if input.get("core").is_some() || input.get("reading_points").is_some() {
        Some(
            BACKGROUND_SLOTS
                .acquire()
                .await
                .map_err(|_| "内容服务繁忙")?,
        )
    } else {
        None
    };
    let _permit = CONTENT_SLOTS.acquire().await.map_err(|_| "内容服务繁忙")?;
    log::info!(
        "CONTENT_ADMITTED stage={} queue_ms={} attempt={}",
        CONTENT_STAGE
            .try_with(Clone::clone)
            .unwrap_or_else(|_| "translation".into()),
        queued.elapsed().as_millis(),
        SUMMARY_ATTEMPT
            .try_with(Clone::clone)
            .unwrap_or_else(|_| "translation".into())
    );
    let context = config.context_tokens;
    let token_limit = if input.get("reminder_description").is_some() {
        (context / 2).clamp(1024, 8192)
    } else if input.get("reading_points").is_some() {
        2048.min(context / 2)
    } else if input.get("draft").is_some() {
        1024.min(context / 2)
    } else if input.get("core").is_some() {
        (context / 2).clamp(512, 8192)
    } else if input.get("body").is_some() {
        (context / 3).clamp(512, 1536)
    } else {
        (context / 3).clamp(512, 1024)
    };
    let primary = content_json_attempt(
        config,
        secret,
        prompt.clone(),
        &input,
        token_limit,
        "summary",
    )
    .await;
    match primary {
        Ok(value) => Ok(value),
        Err(err)
            if matches!(
                err.kind,
                FailureKind::Timeout
                    | FailureKind::Connection
                    | FailureKind::RateLimited
                    | FailureKind::Unavailable
                    | FailureKind::InvalidResponse
            ) =>
        {
            if let Some((fallback, fb_secret)) = fallback_snapshot {
                log::warn!("CONTENT_FALLBACK_TRIGGERED primary_kind={:?}", err.kind);
                return content_json_attempt(
                    fallback,
                    fb_secret,
                    prompt,
                    &input,
                    token_limit,
                    "summary_fallback",
                )
                .await;
            }
            Err(err)
        }
        Err(err) => Err(err),
    }
}

async fn content_json_attempt(
    config: &SummarySettings,
    secret: &str,
    prompt: String,
    input: &Value,
    token_limit: u32,
    usage_kind: &str,
) -> Result<Value, SummaryFailure> {
    #[cfg(test)]
    let started = std::time::Instant::now();
    #[cfg(test)]
    let phase = if input.get("core").is_some() {
        "translation"
    } else if input.get("reading_points").is_some() {
        "reading_points"
    } else if input.get("draft").is_some() {
        "compression"
    } else if input.get("body").is_some() {
        "extraction"
    } else {
        "merge"
    };
    let input_chars = prompt.chars().count() as u64 + input.to_string().chars().count() as u64;
    let payload = content_payload(config, prompt, input, token_limit);
    let response = request_json_detailed(
        client()?,
        endpoint(&config.base_url, "chat/completions")?,
        secret,
        payload,
        MAX_SUMMARY_RESPONSE_BYTES,
    )
    .await?;
    #[cfg(test)]
    if std::env::var("ORIS_REAL_SYNTHETIC").ok().as_deref() == Some("1") {
        REAL_CALL_METRICS.get_or_init(Default::default).lock().unwrap().push(json!({"phase":phase,"elapsed_ms":started.elapsed().as_millis(),"prompt_tokens":response.pointer("/usage/prompt_tokens").and_then(Value::as_u64),"completion_tokens":response.pointer("/usage/completion_tokens").and_then(Value::as_u64),"reasoning_tokens":response.pointer("/usage/completion_tokens_details/reasoning_tokens").and_then(Value::as_u64)}));
    }
    let choice = response.pointer("/choices/0").ok_or("AI 未返回完整结果")?;
    if choice["finish_reason"].as_str() == Some("content_filter")
        || choice
            .pointer("/message/refusal")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
    {
        return Err(SummaryFailure::new(
            FailureKind::Rejected,
            "内容服务拒绝处理，原文与成功步骤已保留",
        ));
    }
    if matches!(
        choice["finish_reason"].as_str(),
        Some("length" | "tool_calls")
    ) {
        return Err("AI 响应未完整结束，已保留已完成步骤".into());
    }
    let text = choice
        .pointer("/message/content")
        .and_then(Value::as_str)
        .ok_or("AI 未返回文本")?;
    let parsed =
        serde_json::from_str(crate::domain::content::model_json_text(text)).map_err(|_| {
            SummaryFailure::new(
                FailureKind::InvalidResponse,
                "AI 返回的步骤格式无效，已保留已完成步骤",
            )
        })?;
    emit_usage(UsageRecord {
        provider: config.model.trim().to_owned(),
        kind: usage_kind.to_owned(),
        input_chars,
        output_chars: text.chars().count() as u64,
        tokens_in: response
            .pointer("/usage/prompt_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        tokens_out: response
            .pointer("/usage/completion_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    });
    Ok(parsed)
}

#[cfg(test)]
pub static REAL_CALL_METRICS: std::sync::OnceLock<std::sync::Mutex<Vec<Value>>> =
    std::sync::OnceLock::new();

#[cfg(test)]
#[path = "services/pronunciation_tests.rs"]
mod pronunciation_tests;

#[cfg(test)]
#[path = "services/review_readiness_tests.rs"]
mod review_readiness_tests;

#[cfg(test)]
#[path = "services/mail_fallback_tests.rs"]
mod mail_fallback_tests;

#[cfg(test)]
#[path = "services/localized_mail_tests.rs"]
mod localized_mail_tests;

#[cfg(test)]
#[path = "services/request_diagnostics_tests.rs"]
mod request_diagnostics_tests;

#[cfg(test)]
#[path = "services/content_request_tests.rs"]
mod content_request_tests;
