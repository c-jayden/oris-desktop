//! Pluggable TTS provider contract (Strategy pattern).
//!
//! # Adding a custom TTS provider (for open-source contributors)
//! 1. Create `<provider>.rs` in `src-tauri/src/integrations/services/speech/` and implement `TtsProvider`.
//! 2. Register it inside `TtsRegistry::with_builtin_providers()` in `registry.rs`.
//! 3. Add its frontend descriptor entry in `src/components/oris/tts-providers/registry.ts`.
use crate::domain::model::Settings;
use std::{future::Future, pin::Pin};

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

pub type SpeechFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<u8>, SpeechError>> + Send + 'a>>;
pub type TestFuture<'a> = Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;

pub trait TtsProvider: Send + Sync {
    /// Stable identifier persisted in `settings.speech.provider` (e.g. `"minimax"`, `"openai"`).
    fn id(&self) -> &'static str;

    /// Human-readable name used in diagnostics and test messages.
    fn display_name(&self) -> &'static str;

    /// Synthesize MP3 audio bytes for `text` in the requested `language`.
    fn synthesize<'a>(
        &'a self,
        settings: &'a Settings,
        language: &'a str,
        text: &'a str,
    ) -> SpeechFuture<'a>;

    /// Synthesize using a pre-validated, frozen `(settings, secret)` credential snapshot.
    /// Built-in providers override this to avoid re-reading global secrets; custom third-party
    /// providers automatically work through the default fallback to `synthesize`.
    fn synthesize_with_secret<'a>(
        &'a self,
        settings: &'a Settings,
        secret: &'a str,
        language: &'a str,
        text: &'a str,
    ) -> SpeechFuture<'a> {
        let _ = secret;
        self.synthesize(settings, language, text)
    }

    /// Verify connectivity & audio validity with a pre-validated credential snapshot.
    fn test_connection_with_secret<'a>(
        &'a self,
        settings: &'a Settings,
        secret: &'a str,
        language: &'a str,
    ) -> TestFuture<'a> {
        let name = self.display_name();
        Box::pin(async move {
            let bytes = self
                .synthesize_with_secret(settings, secret, language, "ORIS connection test.")
                .await
                .map_err(|error| error.message)?;
            Ok(format!(
                "{name} returned valid MP3 audio ({} bytes)",
                bytes.len()
            ))
        })
    }

    /// Verify connectivity & audio validity with a short probe utterance.
    #[cfg(test)]
    fn test_connection<'a>(&'a self, settings: &'a Settings, language: &'a str) -> TestFuture<'a> {
        let name = self.display_name();
        Box::pin(async move {
            let bytes = self
                .synthesize(settings, language, "ORIS connection test.")
                .await
                .map_err(|error| error.message)?;
            Ok(format!(
                "{name} returned valid MP3 audio ({} bytes)",
                bytes.len()
            ))
        })
    }
}
