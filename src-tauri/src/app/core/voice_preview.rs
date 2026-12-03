// Explicit previews play one fixed greeting on the configured output and never enter the inbox.
use super::*;

impl Core {
    pub(super) async fn voice_preview(&self, id: uuid::Uuid, site: &str) -> Result<String, String> {
        if site == "stop" {
            let mut slot = self.preview.lock().await;
            if slot.as_ref().is_some_and(|(current, _)| *current == id) {
                if let Some((_, player)) = slot.take() {
                    player.stop_now();
                }
            }
            return Ok("stopped".into());
        }
        let site_owned = site.to_owned();
        let mut preview_language = String::new();
        let speech_auth = self
            .snapshot_speech_auth_with_transform(|settings| {
                preview_language = if let Some(lang) = site_owned.strip_prefix("lang_") {
                    if !matches!(lang, "zh" | "en") {
                        return Err("Unsupported preview language".into());
                    }
                    settings.speech = settings.speech.for_language(lang);
                    lang.to_owned()
                } else {
                    if site_owned != "active" {
                        settings.speech = settings.speech.for_site(&site_owned)?;
                    }
                    settings.output_language.clone()
                };
                if settings.muted || settings.speech.volume <= 0.0 {
                    return Err("请先取消静音并调高播报音量".into());
                }
                Ok(())
            })
            .await
            .map_err(|error| error.message)?;
        let player = speech::AudioPlayer::new()?;
        if let Some((_, previous)) = self.preview.lock().await.replace((id, player.clone())) {
            previous.stop_now();
        }
        let result = self
            .play_preview(id, &speech_auth, &preview_language, player)
            .await;
        let mut slot = self.preview.lock().await;
        if slot.as_ref().is_some_and(|(current, _)| *current == id) {
            slot.take();
        }
        result
    }
    async fn play_preview(
        &self,
        id: uuid::Uuid,
        speech_auth: &services::SpeechRequestAuth,
        preview_language: &str,
        player: speech::AudioPlayer,
    ) -> Result<String, String> {
        let settings = &speech_auth.settings;
        let signature = super::sources::voice_test_signature(settings);
        let greeting = if preview_language == "en" {
            "Hello, this is ORIS."
        } else {
            "你好，我是 ORIS。"
        };
        let bytes = services::synthesize_with_auth(speech_auth, preview_language, greeting)
            .await
            .map_err(|error| error.message)?;
        let device = settings.output_device.clone();
        let volume = settings.speech.volume;
        let prepared = player.clone();
        tokio::task::spawn_blocking(move || prepared.prepare(bytes, Some(device), volume))
            .await
            .map_err(|e| e.to_string())??;
        self.require_history_unlocked().await?;
        if self.is_stopping()
            || self.runtime.lock().await.muted
            || native::snapshot()["locked"].as_bool().unwrap_or(true)
        {
            return Err("当前无法播放试听".into());
        }
        {
            let slot = self.preview.lock().await;
            if slot.as_ref().is_none_or(|(current, _)| *current != id) {
                return Err("试听已停止".into());
            }
            player.resume(settings.duck_other_audio)?;
        }
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if self.is_stopping()
                || self.runtime.lock().await.muted
                || self
                    .preview
                    .lock()
                    .await
                    .as_ref()
                    .is_none_or(|(current, _)| *current != id)
            {
                player.stop_now();
                return Err("试听已停止".into());
            }
            if player.status()?.finished {
                break;
            }
        }
        self.db
            .set_meta(
                &format!("voice_site_test:{}", settings.speech.credential()),
                &signature,
            )
            .await?;
        self.db.set_meta("sample_completed", "true").await?;
        self.changed();
        Ok("completed".into())
    }
}
