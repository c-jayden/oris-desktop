//! Speech provider operations.
use super::*;

pub async fn synthesize(
    config: &SpeechSettings,
    language: &str,
    text: &str,
) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 10_000 {
        return Err("Speech text must contain between 1 and 10,000 characters".into());
    }
    if config.model.trim().is_empty() || config.voice_id.trim().is_empty() {
        return Err("MiniMax model and voice ID are required".into());
    }
    if !config.speed.is_finite()
        || !(0.5..=2.0).contains(&config.speed)
        || !(-12..=12).contains(&config.pitch)
    {
        return Err("MiniMax speed must be 0.5–2 and pitch must be -12–12".into());
    }
    let secret = get_secret(config.credential())?
        .ok_or_else(|| "MiniMax API key is not configured".to_string())?;
    let response = request_json(
        endpoint(&config.base_url, "t2a_v2")?,
        &secret,
        speech_payload(config, language, text),
        MAX_AUDIO_BYTES * 2 + 64 * 1024,
    )
    .await?;
    decode_minimax_response(&response)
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
pub(super) fn decode_minimax_response(response: &Value) -> Result<Vec<u8>, String> {
    let status = response
        .pointer("/base_resp/status_code")
        .and_then(Value::as_i64)
        .ok_or_else(|| "MiniMax response is missing its business status".to_string())?;
    if status != 0 {
        return Err(format!(
            "MiniMax synthesis failed (business status {status})"
        ));
    }
    if response.pointer("/data/status").and_then(Value::as_i64) != Some(2) {
        return Err("MiniMax did not return a completed non-streaming audio result".into());
    }
    if let Some(format) = response
        .pointer("/extra_info/audio_format")
        .and_then(Value::as_str)
    {
        if format != "mp3" {
            return Err("MiniMax returned a format other than the requested MP3".into());
        }
    }
    let encoded = response
        .pointer("/data/audio")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "MiniMax returned empty audio".to_string())?;
    if encoded.len() > MAX_AUDIO_BYTES * 2 {
        return Err("MiniMax audio exceeded 20 MB".into());
    }
    let audio = hex::decode(encoded)
        .map_err(|_| "MiniMax returned malformed audio encoding".to_string())?;
    // Validate the actual container before marking synthesis as successful.
    rodio::Decoder::new_mp3(std::io::Cursor::new(audio.clone()))
        .map_err(|_| "MiniMax returned invalid MP3 audio".to_string())?;
    Ok(audio)
}

pub async fn test_minimax(config: &SpeechSettings, language: &str) -> Result<String, String> {
    let bytes = synthesize(config, language, "ORIS connection test.").await?;
    Ok(format!(
        "MiniMax returned valid MP3 audio ({} bytes)",
        bytes.len()
    ))
}
