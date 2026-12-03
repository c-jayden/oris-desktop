//! Speech provider operations (MiniMax & OpenAI-compatible TTS) with billing classification.
use super::*;
use crate::domain::model::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechErrorKind {
    BillingOrQuota,
    Transient,
    Configuration,
}

#[derive(Debug, Clone)]
pub struct SpeechError {
    pub kind: SpeechErrorKind,
    pub message: String,
}

impl SpeechError {
    pub fn billing(message: impl Into<String>) -> Self {
        Self {
            kind: SpeechErrorKind::BillingOrQuota,
            message: message.into(),
        }
    }
    pub fn transient(message: impl Into<String>) -> Self {
        Self {
            kind: SpeechErrorKind::Transient,
            message: message.into(),
        }
    }
    pub fn config(message: impl Into<String>) -> Self {
        Self {
            kind: SpeechErrorKind::Configuration,
            message: message.into(),
        }
    }
    pub fn is_billing(&self) -> bool {
        self.kind == SpeechErrorKind::BillingOrQuota
    }
}

impl std::fmt::Display for SpeechError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub async fn synthesize_for_settings(
    settings: &Settings,
    language: &str,
    text: &str,
) -> Result<Vec<u8>, SpeechError> {
    if settings.speech.provider == "openai" {
        synthesize_openai(settings, language, text).await
    } else {
        synthesize_minimax(&settings.speech, language, text).await
    }
}

async fn synthesize_minimax(
    config: &SpeechSettings,
    language: &str,
    text: &str,
) -> Result<Vec<u8>, SpeechError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 10_000 {
        return Err(SpeechError::config(
            "Speech text must contain between 1 and 10,000 characters",
        ));
    }
    if config.model.trim().is_empty() || config.voice_id.trim().is_empty() {
        return Err(SpeechError::config(
            "MiniMax model and voice ID are required",
        ));
    }
    if !config.speed.is_finite()
        || !(0.5..=2.0).contains(&config.speed)
        || !(-12..=12).contains(&config.pitch)
    {
        return Err(SpeechError::config(
            "MiniMax speed must be 0.5–2 and pitch must be -12–12",
        ));
    }
    let secret = get_secret(config.credential())
        .map_err(SpeechError::config)?
        .ok_or_else(|| SpeechError::config("MiniMax API key is not configured"))?;
    let url = endpoint(&config.base_url, "t2a_v2").map_err(SpeechError::config)?;
    let http_client = client().map_err(SpeechError::transient)?;
    let response = request_json_detailed(
        http_client,
        url,
        &secret,
        speech_payload(config, language, text),
        MAX_AUDIO_BYTES * 2 + 64 * 1024,
    )
    .await
    .map_err(|failure| {
        if failure.message.contains("HTTP 402") {
            SpeechError::billing("MiniMax 语音余额或额度不足（HTTP 402）")
        } else if matches!(
            failure.kind,
            FailureKind::Timeout
                | FailureKind::Connection
                | FailureKind::RateLimited
                | FailureKind::Unavailable
        ) {
            SpeechError::transient(failure.message)
        } else {
            SpeechError::config(failure.message)
        }
    })?;
    let audio = decode_minimax_response(&response)?;
    super::emit_usage(super::UsageRecord {
        provider: "minimax".into(),
        kind: "tts".into(),
        input_chars: text.chars().count() as u64,
        output_chars: 0,
        tokens_in: 0,
        tokens_out: 0,
    });
    Ok(audio)
}

pub(super) fn openai_speech_endpoint(base: &str) -> Result<Url, String> {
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

pub(super) fn openai_speech_payload(settings: &Settings, language: &str, text: &str) -> Value {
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

pub(super) fn classify_openai_error(status: u16, body: &[u8]) -> SpeechError {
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

async fn synthesize_openai(
    settings: &Settings,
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
    let (raw_url, secret_slot) = if openai.reuse_summary_credentials {
        (settings.summary.base_url.as_str(), "summary")
    } else {
        (openai.base_url.as_str(), "tts_openai")
    };
    let secret = get_secret(secret_slot)
        .map_err(SpeechError::config)?
        .ok_or_else(|| {
            SpeechError::config(if openai.reuse_summary_credentials {
                "AI 摘要 API Key 尚未配置，无法复用给 OpenAI TTS"
            } else {
                "OpenAI TTS API Key 尚未配置"
            })
        })?;
    let url = openai_speech_endpoint(raw_url).map_err(SpeechError::config)?;
    let payload = openai_speech_payload(settings, language, text);
    let body_bytes = serde_json::to_vec(&payload)
        .map_err(|_| SpeechError::config("Could not encode TTS request"))?;
    let mut response = client()
        .map_err(SpeechError::transient)?
        .post(url)
        .bearer_auth(&secret)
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
    super::emit_usage(super::UsageRecord {
        provider: "openai".into(),
        kind: "tts".into(),
        input_chars: text.chars().count() as u64,
        output_chars: 0,
        tokens_in: 0,
        tokens_out: 0,
    });
    Ok(audio)
}

// Keep pronunciation rules separate from the saved original message text.
pub(super) fn speech_payload(config: &SpeechSettings, language: &str, text: &str) -> Value {
    let mut payload = json!({
        "model": config.model,
        "text": text,
        "stream": false,
        "output_format": "hex",
        "language_boost": "auto",
        "voice_setting": {"voice_id": config.voice_id, "speed": crate::domain::model::decimal_value(config.speed, 2), "vol": 1, "pitch": config.pitch},
        "audio_setting": {"sample_rate": 32000, "bitrate": 128000, "format": "mp3", "channel": 1}
    });
    let tones = config.pronunciation_dict.tone_for_language(language);
    if !tones.is_empty() {
        payload["pronunciation_dict"] = json!({"tone": tones});
    }
    payload
}

// Check the provider result and decode its audio data before sending it to the player.
pub(super) fn decode_minimax_response(response: &Value) -> Result<Vec<u8>, SpeechError> {
    let status = response
        .pointer("/base_resp/status_code")
        .and_then(Value::as_i64)
        .ok_or_else(|| SpeechError::transient("MiniMax response is missing its business status"))?;
    if status != 0 {
        let msg = response
            .pointer("/base_resp/status_msg")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_billing = matches!(status, 1008 | 2056)
            || msg.contains("insufficient balance")
            || msg.contains("insufficient_balance")
            || msg.contains("arrears")
            || msg.contains("balance")
            || msg.contains("quota");
        if is_billing {
            return Err(SpeechError::billing(format!(
                "MiniMax 语音余额或额度不足（状态码 {status}）"
            )));
        }
        return Err(SpeechError::transient(format!(
            "MiniMax synthesis failed (business status {status})"
        )));
    }
    if response.pointer("/data/status").and_then(Value::as_i64) != Some(2) {
        return Err(SpeechError::transient(
            "MiniMax did not return a completed non-streaming audio result",
        ));
    }
    if let Some(format) = response
        .pointer("/extra_info/audio_format")
        .and_then(Value::as_str)
    {
        if format != "mp3" {
            return Err(SpeechError::config(
                "MiniMax returned a format other than the requested MP3",
            ));
        }
    }
    let encoded = response
        .pointer("/data/audio")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| SpeechError::transient("MiniMax returned empty audio"))?;
    if encoded.len() > MAX_AUDIO_BYTES * 2 {
        return Err(SpeechError::transient("MiniMax audio exceeded 20 MB"));
    }
    let audio = hex::decode(encoded)
        .map_err(|_| SpeechError::transient("MiniMax returned malformed audio encoding"))?;
    // Validate the actual container before marking synthesis as successful.
    rodio::Decoder::new_mp3(std::io::Cursor::new(audio.clone()))
        .map_err(|_| SpeechError::transient("MiniMax returned invalid MP3 audio"))?;
    Ok(audio)
}

pub async fn test_minimax(config: &SpeechSettings, language: &str) -> Result<String, String> {
    let bytes = synthesize_minimax(config, language, "ORIS connection test.")
        .await
        .map_err(|error| error.message)?;
    Ok(format!(
        "MiniMax returned valid MP3 audio ({} bytes)",
        bytes.len()
    ))
}

pub async fn test_openai_tts(settings: &Settings, language: &str) -> Result<String, String> {
    let bytes = synthesize_openai(settings, language, "ORIS connection test.")
        .await
        .map_err(|error| error.message)?;
    Ok(format!(
        "OpenAI TTS returned valid MP3 audio ({} bytes)",
        bytes.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_endpoint_strips_chat_completions_and_appends_audio_speech() {
        assert_eq!(
            openai_speech_endpoint("https://api.openai.com/v1")
                .unwrap()
                .as_str(),
            "https://api.openai.com/v1/audio/speech"
        );
        assert_eq!(
            openai_speech_endpoint("https://api.openai.com/v1/chat/completions")
                .unwrap()
                .as_str(),
            "https://api.openai.com/v1/audio/speech"
        );
        assert_eq!(
            openai_speech_endpoint("http://127.0.0.1:8880/v1")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:8880/v1/audio/speech"
        );
        assert!(openai_speech_endpoint("http://example.com/v1").is_err());
    }

    #[test]
    fn billing_errors_are_classified_distinctly_from_transient_errors() {
        let minimax_billing = decode_minimax_response(&json!({
            "base_resp": { "status_code": 1008, "status_msg": "insufficient balance" }
        }))
        .unwrap_err();
        assert_eq!(minimax_billing.kind, SpeechErrorKind::BillingOrQuota);

        let minimax_transient = decode_minimax_response(&json!({
            "base_resp": { "status_code": 1002, "status_msg": "rate limit" }
        }))
        .unwrap_err();
        assert_eq!(minimax_transient.kind, SpeechErrorKind::Transient);

        let openai_quota = classify_openai_error(
            429,
            br#"{"error":{"code":"insufficient_quota","type":"insufficient_quota"}}"#,
        );
        assert_eq!(openai_quota.kind, SpeechErrorKind::BillingOrQuota);

        let openai_rate = classify_openai_error(
            429,
            br#"{"error":{"code":"rate_limit_exceeded","type":"requests"}}"#,
        );
        assert_eq!(openai_rate.kind, SpeechErrorKind::Transient);
    }

    #[test]
    fn openai_payload_uses_language_profile_and_optional_instructions() {
        let mut settings = Settings::default();
        settings.speech.provider = "openai".into();
        settings.speech.openai.instructions = "Speak calmly.".into();
        let en = openai_speech_payload(&settings, "en", "Hello");
        assert_eq!(en["voice"], "onyx");
        assert_eq!(en["speed"], json!(1.0));
        assert_eq!(en["instructions"], "Speak calmly.");
        let zh = openai_speech_payload(&settings, "zh", "你好");
        assert_eq!(zh["voice"], "coral");
        assert_eq!(zh["speed"], json!(1.1));
    }
}
