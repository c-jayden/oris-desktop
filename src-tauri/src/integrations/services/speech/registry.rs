//! Registry of pluggable TTS providers (Registry pattern).
use super::{
    minimax::MiniMaxProvider,
    openai::OpenAiCompatibleProvider,
    provider::{SpeechError, TtsProvider},
    SpeechRequestAuth,
};
#[cfg(test)]
use crate::domain::model::Settings;
use std::sync::OnceLock;

pub struct TtsRegistry {
    providers: Vec<Box<dyn TtsProvider>>,
}

impl TtsRegistry {
    pub fn empty() -> Self {
        Self {
            providers: Vec::new(),
        }
    }

    /// Built-in provider set. Contributors adding a new TTS provider only need
    /// to implement `TtsProvider` and add one `.register(Box::new(...))` line here.
    pub fn with_builtin_providers() -> Self {
        let mut registry = Self::empty();
        registry.register(Box::new(MiniMaxProvider));
        registry.register(Box::new(OpenAiCompatibleProvider));
        registry
    }

    pub fn register(&mut self, provider: Box<dyn TtsProvider>) -> &mut Self {
        self.providers
            .retain(|existing| existing.id() != provider.id());
        self.providers.push(provider);
        self
    }

    pub fn resolve(&self, id: &str) -> Option<&dyn TtsProvider> {
        self.providers
            .iter()
            .find(|provider| provider.id() == id)
            .map(Box::as_ref)
    }

    pub fn is_supported(&self, id: &str) -> bool {
        self.resolve(id).is_some()
    }

    pub async fn synthesize_with_auth(
        &self,
        auth: &SpeechRequestAuth,
        language: &str,
        text: &str,
    ) -> Result<Vec<u8>, SpeechError> {
        let provider = self
            .resolve(&auth.settings.speech.provider)
            .ok_or_else(|| {
                SpeechError::config(format!(
                    "Unsupported TTS provider: {}",
                    auth.settings.speech.provider
                ))
            })?;
        provider
            .synthesize_with_secret(&auth.settings, &auth.secret, language, text)
            .await
    }

    #[cfg(test)]
    pub async fn synthesize(
        &self,
        settings: &Settings,
        language: &str,
        text: &str,
    ) -> Result<Vec<u8>, SpeechError> {
        let provider = self.resolve(&settings.speech.provider).ok_or_else(|| {
            SpeechError::config(format!(
                "Unsupported TTS provider: {}",
                settings.speech.provider
            ))
        })?;
        provider.synthesize(settings, language, text).await
    }
}

static GLOBAL_REGISTRY: OnceLock<TtsRegistry> = OnceLock::new();

pub fn global_registry() -> &'static TtsRegistry {
    GLOBAL_REGISTRY.get_or_init(TtsRegistry::with_builtin_providers)
}
