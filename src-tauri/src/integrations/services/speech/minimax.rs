//! Built-in MiniMax TTS provider (`t2a_v2`).
use super::provider::{SpeechError, SpeechFuture, TtsProvider};
use crate::domain::model::{Settings, SpeechSettings};
use crate::domain::summary_retry::FailureKind;
use crate::integrations::services::{
    emit_usage,
    http::{client, endpoint, request_json_detailed},
    UsageRecord, MAX_AUDIO_BYTES,
};
use crate::storage::secrets;
use serde_json::{json, Value};

pub struct MiniMaxProvider;

impl TtsProvider for MiniMaxProvider {
    fn id(&self) -> &'static str {
        "minimax"
    }

    fn display_name(&self) -> &'static str {
        "MiniMax"
    }

    fn synthesize<'a>(
        &'a self,
        settings: &'a Settings,
        language: &'a str,
        text: &'a str,
    ) -> SpeechFuture<'a> {
        Box::pin(async move { synthesize_minimax(&settings.speech, language, text).await })
    }

    fn synthesize_with_secret<'a>(
        &'a self,
        settings: &'a Settings,
        secret: &'a str,
        language: &'a str,
        text: &'a str,
    ) -> SpeechFuture<'a> {
        Box::pin(async move {
            synthesize_minimax_with_secret(&settings.speech, secret, language, text).await
        })
    }
}

pub(crate) async fn synthesize_minimax(
    config: &SpeechSettings,
    language: &str,
    text: &str,
) -> Result<Vec<u8>, SpeechError> {
    let slot = secrets::minimax_origin_slot(&config.base_url).map_err(SpeechError::config)?;
    let secret = secrets::get_secret(&slot)
        .map_err(SpeechError::config)?
        .ok_or_else(|| SpeechError::config("MiniMax API key is not configured"))?;
    synthesize_minimax_with_secret(config, &secret, language, text).await
}

pub(crate) async fn synthesize_minimax_with_secret(
    config: &SpeechSettings,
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
    let url = endpoint(&config.base_url, "t2a_v2").map_err(SpeechError::config)?;
    let http_client = client().map_err(SpeechError::transient)?;
    let response = request_json_detailed(
        http_client,
        url,
        secret,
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
    emit_usage(UsageRecord {
        provider: "minimax".into(),
        kind: "tts".into(),
        input_chars: text.chars().count() as u64,
        output_chars: 0,
        tokens_in: 0,
        tokens_out: 0,
    });
    Ok(audio)
}

// Keep pronunciation rules separate from the saved original message text.
pub(crate) fn speech_payload(config: &SpeechSettings, language: &str, text: &str) -> Value {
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
pub(crate) fn decode_minimax_response(response: &Value) -> Result<Vec<u8>, SpeechError> {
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
