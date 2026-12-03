//! Built-in OpenAI-compatible TTS provider (`/v1/audio/speech`).
use super::provider::{SpeechError, SpeechFuture, TtsProvider};
use crate::domain::model::Settings;
use crate::integrations::services::{emit_usage, http::client, UsageRecord, MAX_AUDIO_BYTES};
use crate::storage::secrets::get_secret;
use reqwest::Url;
use serde_json::{json, Value};

pub struct OpenAiCompatibleProvider;

impl TtsProvider for OpenAiCompatibleProvider {
    fn id(&self) -> &'static str {
        "openai"
    }

    fn display_name(&self) -> &'static str {
        "OpenAI TTS"
    }

    fn synthesize<'a>(
        &'a self,
        settings: &'a Settings,
        language: &'a str,
        text: &'a str,
    ) -> SpeechFuture<'a> {
        Box::pin(async move { synthesize_openai(settings, language, text).await })
    }

    fn synthesize_with_secret<'a>(
        &'a self,
        settings: &'a Settings,
        secret: &'a str,
        language: &'a str,
        text: &'a str,
    ) -> SpeechFuture<'a> {
        Box::pin(
            async move { synthesize_openai_with_secret(settings, secret, language, text).await },
        )
    }
}

pub(crate) fn openai_speech_endpoint(base: &str) -> Result<Url, String> {
    let mut url = Url::parse(base.trim()).map_err(|_| "OpenAI TTS URL is invalid".to_string())?;
    let loopback = matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    );
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err("OpenAI TTS URL requires HTTPS, except for a local server".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("OpenAI TTS URL cannot contain credentials or a fragment".into());
    }
    let stripped = {
        let trimmed = url.path().trim_end_matches('/');
        trimmed
            .strip_suffix("/chat/completions")
            .unwrap_or(trimmed)
            .to_owned()
    };
    if !stripped.ends_with("/audio/speech") {
        let prefix = if stripped.is_empty() {
            "/v1"
        } else {
            stripped.as_str()
        };
        url.set_path(&format!("{prefix}/audio/speech"));
    } else {
        url.set_path(&stripped);
    }
    Ok(url)
}

pub(crate) fn openai_speech_payload(settings: &Settings, language: &str, text: &str) -> Value {
    let openai = &settings.speech.openai;
    let profile = openai.profile_for(language);
    let mut payload = json!({
        "model": openai.model.trim(),
        "input": text,
        "voice": profile.voice_id.trim(),
        "speed": crate::domain::model::decimal_value(profile.speed, 2),
        "response_format": "mp3"
    });
    let instructions = openai.instructions.trim();
    if !instructions.is_empty() && openai.model.contains("4o-mini-tts") {
        payload["instructions"] = json!(instructions);
    }
    payload
}

pub(crate) fn classify_openai_error(status: u16, body: &[u8]) -> SpeechError {
    if status == 402 {
        return SpeechError::billing("OpenAI TTS 余额或额度不足（HTTP 402）");
    }
    if let Ok(parsed) = serde_json::from_slice::<Value>(body) {
        let code = parsed
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let err_type = parsed
            .pointer("/error/type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(
            code.as_str(),
            "insufficient_quota" | "billing_hard_limit_reached" | "billing_not_active"
        ) || matches!(
            err_type.as_str(),
            "insufficient_quota" | "billing_hard_limit_reached"
        ) {
            return SpeechError::billing("OpenAI TTS 额度不足或账户余额已耗尽");
        }
    }
    match status {
        401 | 403 => SpeechError::config(format!("OpenAI TTS 认证失败（HTTP {status}）")),
        400 | 404 | 413 | 422 => {
            SpeechError::config(format!("OpenAI TTS 请求参数或模型无效（HTTP {status}）"))
        }
        408 | 429 | 500..=599 => {
            SpeechError::transient(format!("OpenAI TTS 暂不可用或请求受限（HTTP {status}）"))
        }
        _ => SpeechError::config(format!("OpenAI TTS 返回错误（HTTP {status}）")),
    }
}

pub(super) fn resolve_openai_target(
    settings: &Settings,
) -> Result<(Url, &'static str), SpeechError> {
    let openai = &settings.speech.openai;
    let (raw_url, secret_slot, bound_origin, mismatch_msg) = if openai.reuse_summary_credentials {
        (
            settings.summary.base_url.as_str(),
            "summary",
            settings.summary.bound_origin_for_slot("summary"),
            "AI 摘要服务地址已更换，请先在 AI 摘要中重新保存对应的 API Key",
        )
    } else {
        (
            openai.base_url.as_str(),
            "tts_openai",
            openai
                .credential_origin
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            "OpenAI TTS 服务地址已更换，请为新地址重新保存对应的 API Key",
        )
    };
    let url = openai_speech_endpoint(raw_url).map_err(SpeechError::config)?;
    if let Some(bound_origin) = bound_origin {
        let target_origin = url.origin().ascii_serialization();
        if bound_origin != target_origin {
            return Err(SpeechError::config(mismatch_msg));
        }
    }
    Ok((url, secret_slot))
}

pub(crate) async fn synthesize_openai(
    settings: &Settings,
    language: &str,
    text: &str,
) -> Result<Vec<u8>, SpeechError> {
    let (_, secret_slot) = resolve_openai_target(settings)?;
    let secret = get_secret(secret_slot)
        .map_err(SpeechError::config)?
        .ok_or_else(|| {
            SpeechError::config(if settings.speech.openai.reuse_summary_credentials {
                "AI 摘要 API Key 尚未配置，无法复用给 OpenAI TTS"
            } else {
                "OpenAI TTS API Key 尚未配置"
            })
        })?;
    synthesize_openai_with_secret(settings, &secret, language, text).await
}

pub(crate) async fn synthesize_openai_with_secret(
    settings: &Settings,
    secret: &str,
    language: &str,
    text: &str,
) -> Result<Vec<u8>, SpeechError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 10_000 {
        return Err(SpeechError::config(
            "Speech text must contain between 1 and 10,000 characters",
        ));
    }
    let openai = &settings.speech.openai;
    let profile = openai.profile_for(language);
    if openai.model.trim().is_empty() || profile.voice_id.trim().is_empty() {
        return Err(SpeechError::config(
            "OpenAI TTS model and voice are required",
        ));
    }
    if !profile.speed.is_finite() || !(0.25..=4.0).contains(&profile.speed) {
        return Err(SpeechError::config(
            "OpenAI TTS speed must be between 0.25 and 4.0",
        ));
    }
    let (url, _) = resolve_openai_target(settings)?;
    let payload = openai_speech_payload(settings, language, text);
    let body_bytes = serde_json::to_vec(&payload)
        .map_err(|_| SpeechError::config("Could not encode TTS request"))?;
    let mut response = client()
        .map_err(SpeechError::transient)?
        .post(url)
        .bearer_auth(secret)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body_bytes)
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                SpeechError::transient("OpenAI TTS request timed out")
            } else {
                SpeechError::transient(
                    "Could not connect to OpenAI TTS; check its URL and network connection",
                )
            }
        })?;
    let status = response.status().as_u16();
    if !response.status().is_success() {
        let mut err_body = Vec::new();
        while let Ok(Some(chunk)) = response.chunk().await {
            let remaining = 8192usize.saturating_sub(err_body.len());
            if remaining == 0 {
                break;
            }
            err_body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        }
        return Err(classify_openai_error(status, &err_body));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_AUDIO_BYTES as u64)
    {
        return Err(SpeechError::transient("OpenAI TTS audio exceeded 20 MB"));
    }
    let mut audio = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| SpeechError::transient("Could not read OpenAI TTS audio stream"))?
    {
        if audio.len() + chunk.len() > MAX_AUDIO_BYTES {
            return Err(SpeechError::transient("OpenAI TTS audio exceeded 20 MB"));
        }
        audio.extend_from_slice(&chunk);
    }
    if audio.is_empty() {
        return Err(SpeechError::transient("OpenAI TTS returned empty audio"));
    }
    rodio::Decoder::new_mp3(std::io::Cursor::new(audio.clone()))
        .map_err(|_| SpeechError::config("OpenAI TTS returned invalid MP3 audio"))?;
    emit_usage(UsageRecord {
        provider: "openai".into(),
        kind: "tts".into(),
        input_chars: text.chars().count() as u64,
        output_chars: 0,
        tokens_in: 0,
        tokens_out: 0,
    });
    Ok(audio)
}
