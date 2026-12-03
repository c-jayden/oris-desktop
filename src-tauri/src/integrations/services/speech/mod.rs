//! Pluggable TTS subsystem facade.
mod minimax;
mod openai;
mod provider;
mod registry;

#[cfg(test)]
pub(super) use minimax::speech_payload;
#[allow(unused_imports)]
pub use provider::{SpeechError, SpeechErrorKind, TtsProvider};
#[allow(unused_imports)]
pub use registry::{global_registry, TtsRegistry};

use crate::domain::model::Settings;

#[derive(Clone)]
pub struct SpeechRequestAuth {
    pub settings: Settings,
    pub secret: String,
    pub account_fingerprint: String,
}

fn speech_credential_slot(settings: &Settings) -> Option<&'static str> {
    let speech = &settings.speech;
    let slot = speech.active_credential();
    // Unmapped providers inherit the MiniMax slot for legacy callers; keep it private to MiniMax.
    (speech.provider == "minimax" || slot != speech.credential()).then_some(slot)
}

fn account_fingerprint(provider: &str, endpoint: &str, secret: Option<&str>) -> String {
    let key_hash = secret
        .filter(|value| !value.trim().is_empty())
        .map(crate::storage::db::token_hash)
        .unwrap_or_default();
    crate::storage::db::token_hash(&format!("{provider}:{endpoint}:{key_hash}"))
}

pub fn speech_account_fingerprint_with<F>(settings: &Settings, read_secret: F) -> String
where
    F: FnOnce(&str) -> Result<Option<String>, String>,
{
    let endpoint = if settings.speech.provider == "openai" {
        if settings.speech.openai.reuse_summary_credentials {
            settings.summary.base_url.trim()
        } else {
            settings.speech.openai.base_url.trim()
        }
    } else {
        settings.speech.base_url.trim()
    };
    let secret = speech_credential_slot(settings).and_then(|slot| read_secret(slot).ok().flatten());
    account_fingerprint(&settings.speech.provider, endpoint, secret.as_deref())
}

/// Capture an indivisible same-version `(settings, secret, account_fingerprint)` snapshot after
/// verifying provider registration, endpoint, and bound credential origin.
pub fn build_speech_request_auth<F>(
    settings: &Settings,
    read_secret: F,
) -> Result<SpeechRequestAuth, SpeechError>
where
    F: FnOnce(&str) -> Result<Option<String>, String>,
{
    build_speech_request_auth_for_registry(global_registry(), settings, read_secret)
}

pub fn build_speech_request_auth_for_registry<F>(
    registry: &TtsRegistry,
    settings: &Settings,
    read_secret: F,
) -> Result<SpeechRequestAuth, SpeechError>
where
    F: FnOnce(&str) -> Result<Option<String>, String>,
{
    if !registry.is_supported(&settings.speech.provider) {
        return Err(SpeechError::config(format!(
            "Unsupported speech provider: {}",
            settings.speech.provider
        )));
    }
    let (endpoint_key, secret) = if settings.speech.provider == "openai" {
        let (_, slot) = openai::resolve_openai_target(settings)?;
        let msg = if settings.speech.openai.reuse_summary_credentials {
            "AI 摘要 API Key 尚未配置，无法复用给 OpenAI TTS"
        } else {
            "OpenAI TTS API Key 尚未配置"
        };
        let secret = read_secret(slot)
            .map_err(SpeechError::config)?
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| SpeechError::config(msg))?;
        let ep = if settings.speech.openai.reuse_summary_credentials {
            settings.summary.base_url.trim().to_owned()
        } else {
            settings.speech.openai.base_url.trim().to_owned()
        };
        (ep, secret)
    } else if settings.speech.provider == "minimax" {
        let secret = read_secret(settings.speech.credential())
            .map_err(SpeechError::config)?
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| SpeechError::config("请先为当前 MiniMax 服务地址保存 API Key"))?;
        (settings.speech.base_url.trim().to_owned(), secret)
    } else {
        // Custom registered TtsProvider: freeze any optional credential managed under its slot
        // and delegate actual synthesis/auth handling to the registered provider implementation.
        let secret = match speech_credential_slot(settings) {
            Some(slot) => read_secret(slot)
                .map_err(SpeechError::config)?
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_default(),
            None => String::new(),
        };
        (settings.speech.base_url.trim().to_owned(), secret)
    };
    let account_fingerprint =
        account_fingerprint(&settings.speech.provider, &endpoint_key, Some(&secret));
    Ok(SpeechRequestAuth {
        settings: settings.clone(),
        secret,
        account_fingerprint,
    })
}

pub async fn synthesize_with_auth(
    auth: &SpeechRequestAuth,
    language: &str,
    text: &str,
) -> Result<Vec<u8>, SpeechError> {
    global_registry()
        .synthesize_with_auth(auth, language, text)
        .await
}

pub async fn test_minimax_with_auth(
    auth: &SpeechRequestAuth,
    language: &str,
) -> Result<String, String> {
    let provider = global_registry()
        .resolve("minimax")
        .ok_or_else(|| "MiniMax TTS provider is not registered".to_string())?;
    provider
        .test_connection_with_secret(&auth.settings, &auth.secret, language)
        .await
}

pub async fn test_openai_tts_with_auth(
    auth: &SpeechRequestAuth,
    language: &str,
) -> Result<String, String> {
    let provider = global_registry()
        .resolve("openai")
        .ok_or_else(|| "OpenAI TTS provider is not registered".to_string())?;
    provider
        .test_connection_with_secret(&auth.settings, &auth.secret, language)
        .await
}

pub fn is_supported_provider(id: &str) -> bool {
    global_registry().is_supported(id)
}

#[cfg(test)]
pub async fn synthesize_for_settings(
    settings: &Settings,
    language: &str,
    text: &str,
) -> Result<Vec<u8>, SpeechError> {
    global_registry().synthesize(settings, language, text).await
}

#[cfg(test)]
mod tests {
    use super::{
        build_speech_request_auth_for_registry, minimax::*, openai::*, provider::*, registry::*,
    };
    use crate::domain::model::Settings;
    use serde_json::json;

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

    struct CustomMockTts;
    impl TtsProvider for CustomMockTts {
        fn id(&self) -> &'static str {
            "custom_mock"
        }
        fn display_name(&self) -> &'static str {
            "Custom Mock TTS"
        }
        fn synthesize<'a>(
            &'a self,
            _settings: &'a Settings,
            language: &'a str,
            text: &'a str,
        ) -> SpeechFuture<'a> {
            let payload = format!("{language}:{text}").into_bytes();
            Box::pin(async move { Ok(payload) })
        }
    }

    #[tokio::test]
    async fn custom_tts_provider_plugs_into_registry_without_modifying_dispatch() {
        let mut registry = TtsRegistry::with_builtin_providers();
        assert!(registry.is_supported("minimax"));
        assert!(registry.is_supported("openai"));
        assert!(!registry.is_supported("custom_mock"));

        registry.register(Box::new(CustomMockTts));
        assert!(registry.is_supported("custom_mock"));

        let mut settings = Settings::default();
        settings.speech.provider = "custom_mock".into();
        let audio = registry.synthesize(&settings, "en", "hello").await.unwrap();
        assert_eq!(audio, b"en:hello");
        let probe = registry
            .resolve("custom_mock")
            .unwrap()
            .test_connection(&settings, "zh")
            .await
            .unwrap();
        assert!(probe.contains("Custom Mock TTS"));
    }

    #[tokio::test]
    async fn openai_tts_blocks_cross_origin_key_leak_until_rebound() {
        let mut settings = Settings::default();
        settings.speech.provider = "openai".into();
        settings.speech.openai.reuse_summary_credentials = false;
        settings.speech.openai.base_url = "https://third-party.example/v1".into();
        settings.speech.openai.credential_origin = Some("https://api.openai.com".into());

        let err = synthesize_openai(&settings, "en", "Hello world")
            .await
            .unwrap_err();
        assert_eq!(err.kind, SpeechErrorKind::Configuration);
        assert!(err.message.contains("服务地址已更换"));
    }

    #[tokio::test]
    async fn custom_tts_provider_works_through_production_auth_snapshot_and_dispatch() {
        let mut registry = TtsRegistry::with_builtin_providers();
        registry.register(Box::new(CustomMockTts));

        let mut settings = Settings::default();
        settings.speech.provider = "custom_mock".into();
        let auth = build_speech_request_auth_for_registry(&registry, &settings, |slot| {
            panic!("unmapped provider requested credential {slot}")
        })
        .expect("registered custom TTS provider must build SpeechRequestAuth");
        assert!(auth.secret.is_empty());
        assert_eq!(
            auth.account_fingerprint,
            super::speech_account_fingerprint_with(&settings, |slot| {
                panic!("unmapped provider fingerprint requested credential {slot}")
            })
        );
        let audio = registry
            .synthesize_with_auth(&auth, "en", "hello")
            .await
            .expect("registered custom TTS provider must synthesize via synthesize_with_auth");
        assert_eq!(audio, b"en:hello");

        let mut unknown = Settings::default();
        unknown.speech.provider = "not_registered".into();
        let err = match build_speech_request_auth_for_registry(&registry, &unknown, |_| Ok(None)) {
            Ok(_) => panic!("unregistered provider must fail cleanly"),
            Err(err) => err,
        };
        assert_eq!(err.kind, SpeechErrorKind::Configuration);
    }
}
