//! Settings, mute intent and persisted preference changes.
use super::*;

impl Core {
    pub async fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.update_settings(json!({"muted":muted})).await?;
        Ok(())
    }
    pub(super) async fn mute_immediately(&self) {
        let mut rt = self.runtime.lock().await;
        {
            let intent = self
                .mute_intent
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if *intent && !rt.muted {
                rt.muted = true;
                rt.generation = rt.generation.wrapping_add(1);
                rt.manual_grant = None;
                rt.manual_batch = false;
                rt.manual_batch_jobs.clear();
            }
        }
        drop(rt);
        self.changed();
    }
    pub(super) fn request_mute(&self, muted: bool) {
        let mut intent = self
            .mute_intent
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *intent = muted;
        if muted {
            self.player.set_muted(true);
        }
    }
    pub async fn toggle_muted(&self) -> Result<(), String> {
        let _control = self.settings_control.lock().await;
        let settings = self.settings.read().await.clone();
        let muted =
            self.runtime.lock().await.muted || config::temp_mute_active(&settings, now_ms());
        self.request_mute(!muted);
        if !muted {
            self.mute_immediately().await;
        }
        self.update_settings_locked(json!({"muted":!muted,"muted_until":null}), None)
            .await?;
        Ok(())
    }
    pub async fn mute_for_minutes(&self, minutes: i64) -> Result<(), String> {
        let until = now_ms() + minutes.max(1) * 60_000;
        self.player.stop_now();
        self.update_settings(json!({"muted":false,"muted_until":until}))
            .await?;
        Ok(())
    }
    pub async fn mute_until_end_of_day(&self) -> Result<(), String> {
        use chrono::{Datelike, Local, TimeZone};
        let now = Local::now();
        let tomorrow = now
            .date_naive()
            .succ_opt()
            .unwrap_or_else(|| now.date_naive());
        let midnight = tomorrow
            .and_hms_opt(0, 0, 0)
            .and_then(|dt| Local.from_local_datetime(&dt).earliest())
            .map(|dt| dt.timestamp_millis())
            .unwrap_or_else(|| now_ms() + 8 * 3_600_000);
        let until = if midnight <= now_ms() {
            now_ms() + 8 * 3_600_000
        } else {
            let _ = (now.year(), now.month());
            midnight
        };
        self.player.stop_now();
        self.update_settings(json!({"muted":false,"muted_until":until}))
            .await?;
        Ok(())
    }
    pub async fn update_settings(&self, patch: Value) -> Result<Settings, String> {
        if self.is_stopping() {
            return Err("Service is stopping".into());
        }
        let expected = crate::app::context::expected_settings_revision();
        // Versioned form writes check before any platform side effect. The
        // separate unversioned safety mute path retains its immediate barrier.
        if let Some(expected) = expected {
            let _control = self.settings_control.lock().await;
            if self.db.settings_revision().await? != expected {
                return Err(
                    "CONFIGURATION_CONFLICT: Settings changed; reload before saving".into(),
                );
            }
            let patch = config::normalize_mute_patch(patch);
            if let Some(muted) = patch.get("muted").and_then(Value::as_bool) {
                self.request_mute(muted);
                if muted {
                    self.mute_immediately().await;
                }
            }
            return self.update_settings_locked(patch, Some(expected)).await;
        }
        let patch = config::normalize_mute_patch(patch);
        if let Some(muted) = patch.get("muted").and_then(Value::as_bool) {
            self.request_mute(muted);
            if muted {
                self.mute_immediately().await;
            }
        }
        let _control = self.settings_control.lock().await;
        self.update_settings_locked(patch, None).await
    }
    async fn update_settings_locked(
        &self,
        patch: Value,
        expected: Option<u64>,
    ) -> Result<Settings, String> {
        if self.is_stopping() {
            return Err("Service is stopping".into());
        }
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let patch = config::filter_settings_patch(patch)?;
        let mut guard = self.settings.write().await;
        let old = guard.clone();
        let update_shortcuts = patch.get("shortcuts").is_some();
        let explicit_theme = patch.get("theme").is_some();
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let mut base = if self.db.files.is_some() {
            self.db.settings().await?
        } else {
            guard.clone()
        };
        #[cfg(not(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        )))]
        let mut base = guard.clone();
        base.speech.sync_from_active(&base.output_language);
        let language_changed = patch
            .get("output_language")
            .and_then(Value::as_str)
            .is_some_and(|lang| lang != base.output_language);
        let top_voice_patched = patch.pointer("/speech/voice_id").is_some();
        let top_speed_patched = patch.pointer("/speech/speed").is_some();
        let top_pitch_patched = patch.pointer("/speech/pitch").is_some();
        let patched_profile_langs: Vec<String> = patch
            .pointer("/speech/profiles")
            .and_then(Value::as_object)
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default();
        let rules_patched = patch.pointer("/speech/pronunciation_dict/rules").is_some();
        let tone_patched = patch.pointer("/speech/pronunciation_dict/tone").is_some();
        let explicit_unmute = patch.get("muted").and_then(Value::as_bool) == Some(false)
            && patch.get("muted_until").is_none();
        let mut patch = patch;
        // Private ICS URLs are managed exclusively via the `calendar_ics` credential slot.
        if let Some(obj) = patch.as_object_mut() {
            obj.remove("calendar_ics_url");
        }
        let mut value = serde_json::to_value(&base).map_err(|e| e.to_string())?;
        // Preserve an immediate mute even if an earlier persistence attempt failed.
        value["muted"] = json!(self.runtime.lock().await.muted);
        deep_merge(&mut value, patch);
        value["paused"] = json!(false);
        value["quiet"] = json!(false);
        let old_openai_origin = old.speech.openai.credential_origin.clone();
        let old_summary_origin = old.summary.credential_origin.clone();
        let old_fallback_origin = old.summary.fallback_credential_origin.clone();
        let mut persisted: Settings = serde_json::from_value(value).map_err(|e| e.to_string())?;
        // Retry legacy plaintext `calendar_ics_url` migration on settings save; only drop the
        // legacy field once secret storage is confirmed, otherwise preserve it so unrelated saves
        // (such as changing `theme`) never silently erase an upgraded user's subscription.
        if !old.calendar_ics_url.trim().is_empty() {
            persisted.calendar_ics_url = old.calendar_ics_url.clone();
            #[cfg(all(
                any(target_os = "macos", target_os = "windows"),
                feature = "isolated-release"
            ))]
            if let Some(files) = self.db.files.as_ref() {
                let (existing, origin) = files.env.entry("ORIS_CALENDAR_ICS_URL");
                let already_managed = origin == Some("process_env")
                    || existing.as_deref().is_some_and(|v| !v.trim().is_empty());
                if already_managed {
                    persisted.calendar_ics_url.clear();
                } else if let Ok(normalized) =
                    crate::integrations::calendar_ics::normalize_ics_url(&old.calendar_ics_url)
                {
                    if !normalized.is_empty()
                        && self
                            .db
                            .write_provider_with_settings(
                                "calendar_ics",
                                Some(normalized),
                                None,
                                None,
                                None,
                            )
                            .await
                            .is_ok()
                    {
                        persisted.calendar_ics_url.clear();
                    }
                }
            }
        }
        // Never allow client patches to forge credential origins; pin existing secrets to their original host on cross-origin URL changes.
        persisted.speech.openai.credential_origin = old_openai_origin;
        persisted.summary.credential_origin = old_summary_origin;
        persisted.summary.fallback_credential_origin = old_fallback_origin;
        let old_tts_url_origin = OpenAiSpeechSettings::origin_of_url(&old.speech.openai.base_url);
        let new_tts_url_origin =
            OpenAiSpeechSettings::origin_of_url(&persisted.speech.openai.base_url);
        if old_tts_url_origin != new_tts_url_origin
            && persisted.speech.openai.credential_origin.is_none()
            && secrets::get_secret("tts_openai").ok().flatten().is_some()
        {
            persisted.speech.openai.credential_origin = old_tts_url_origin;
        }
        let old_sum_url_origin = OpenAiSpeechSettings::origin_of_url(&old.summary.base_url);
        let new_sum_url_origin = OpenAiSpeechSettings::origin_of_url(&persisted.summary.base_url);
        if old_sum_url_origin != new_sum_url_origin
            && persisted.summary.credential_origin.is_none()
            && secrets::get_secret("summary").ok().flatten().is_some()
        {
            persisted.summary.credential_origin = old_sum_url_origin;
        }
        let old_fb_url_origin =
            OpenAiSpeechSettings::origin_of_url(&old.summary.effective_fallback_base_url());
        let new_fb_url_origin =
            OpenAiSpeechSettings::origin_of_url(&persisted.summary.effective_fallback_base_url());
        if old_fb_url_origin != new_fb_url_origin
            && persisted.summary.fallback_credential_origin.is_none()
            && secrets::get_secret("summary_fallback")
                .ok()
                .flatten()
                .is_some()
        {
            persisted.summary.fallback_credential_origin = old_fb_url_origin;
        }
        if explicit_unmute {
            persisted.muted_until = None;
        }
        if rules_patched && !tone_patched {
            persisted.speech.pronunciation_dict.tone.clear();
        } else if tone_patched && !rules_patched {
            persisted.speech.pronunciation_dict.rules.clear();
        }
        persisted.speech.ensure_profiles(&persisted.output_language);
        let active_lang = persisted.output_language.clone();
        let active_profile_patched = patched_profile_langs.iter().any(|l| l == &active_lang);
        if language_changed && !top_voice_patched && !top_speed_patched && !top_pitch_patched {
            persisted.speech.apply_language_profile(&active_lang);
        } else if active_profile_patched {
            let profile = persisted.speech.profile_for(&active_lang);
            if !top_voice_patched {
                persisted.speech.voice_id = profile.voice_id;
            }
            if !top_speed_patched {
                persisted.speech.speed = profile.speed;
            }
            if !top_pitch_patched {
                persisted.speech.pitch = profile.pitch;
            }
            persisted.speech.sync_from_active(&active_lang);
        } else if top_voice_patched || top_speed_patched || top_pitch_patched {
            persisted.speech.sync_from_active(&active_lang);
        }
        if persisted.calendar_ics_url != old.calendar_ics_url {
            persisted.calendar_ics_url =
                crate::integrations::calendar_ics::normalize_ics_url(&persisted.calendar_ics_url)?;
            crate::integrations::calendar_ics::clear_cache();
        }
        let calendar_changed = persisted.calendar_enabled != old.calendar_enabled
            || persisted.calendar_ics_url != old.calendar_ics_url
            || persisted.calendar_meeting_guard != old.calendar_meeting_guard
            || persisted.calendar_pre_meeting_minutes != old.calendar_pre_meeting_minutes
            || persisted.morning_briefing_enabled != old.morning_briefing_enabled;
        let mut new = persisted.clone();
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        config::apply_environment(&mut new);
        config::validate(&new)?;
        if new.speech.original_endpoint != old.speech.original_endpoint
            && (old.speech.original_endpoint.is_some()
                || new.speech.original_endpoint.as_deref() != Some(old.speech.base_url.as_str()))
        {
            return Err("Original MiniMax endpoint differs from the active configuration".into());
        }
        if new.speech.original_endpoint.is_some()
            && new.speech.base_url != old.speech.base_url
            && new.speech.credential() != "minimax_custom"
            && !self.site_verified(&new).await?
        {
            return Err("MiniMax settings changed. Test the selected site again.".into());
        }

        if update_shortcuts {
            self.host
                .replace_shortcuts(&old.shortcuts, &new.shortcuts)?;
        }
        let mute_changed = self.runtime.lock().await.muted != new.muted;
        if mute_changed && new.muted {
            self.player.set_muted(true);
            let mut rt = self.runtime.lock().await;
            rt.muted = true;
            rt.generation = rt.generation.wrapping_add(1);
            rt.manual_batch = false;
            rt.manual_batch_jobs.clear();
        }
        if new.autostart != old.autostart {
            let result = self.host.set_autostart(new.autostart);
            if let Err(error) = result {
                if update_shortcuts {
                    let _ = self.host.replace_shortcuts(&new.shortcuts, &old.shortcuts);
                }
                return Err(error.to_string());
            }
        }
        if let Err(error) = self
            .db
            .save_settings_intent(
                &persisted,
                expected,
                explicit_theme,
                !old.notifications_enabled && new.notifications_enabled,
            )
            .await
        {
            if update_shortcuts {
                let _ = self.host.replace_shortcuts(&new.shortcuts, &old.shortcuts);
            }
            self.restore_autostart(&old, &new);
            return Err(error);
        }
        *guard = new.clone();
        if old.output_language != new.output_language
            || old.summary.base_url != new.summary.base_url
            || old.summary.model != new.summary.model
            || old.summary.context_tokens != new.summary.context_tokens
        {
            self.db.invalidate_translation_tasks().await?;
        }
        if old.output_language != new.output_language {
            native::set_ui_language(&new.output_language);
        }
        if calendar_changed {
            self.refresh_changed.notify_waiters();
        }
        drop(guard);
        {
            let mut rt = self.runtime.lock().await;
            let intent = self
                .mute_intent
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            // A late unmute save cannot revoke a newer immediate mute request.
            if new.muted == *intent {
                rt.muted = new.muted;
                self.player.set_muted(new.muted);
            }
        }
        if update_shortcuts {
            self.runtime.lock().await.shortcut_error = None;
        }
        if serde_json::to_value(&old.speech).ok() != serde_json::to_value(&new.speech).ok() {
            self.runtime.lock().await.tts_billing_blocked = None;
        }
        let now = now_ms();
        let temp_mute_started =
            !config::temp_mute_active(&old, now) && config::temp_mute_active(&new, now);
        if serde_json::to_value(&old.speech).ok() != serde_json::to_value(&new.speech).ok()
            || old.output_language != new.output_language
            || (new.muted && (mute_changed || !old.muted))
            || temp_mute_started
            || old.presence_enabled != new.presence_enabled
            || old.quiet_schedule_enabled != new.quiet_schedule_enabled
            || old.quiet_start != new.quiet_start
            || old.quiet_end != new.quiet_end
            || old.camera_assist_enabled != new.camera_assist_enabled
            || old.idle_seconds != new.idle_seconds
            || old.camera_device_id != new.camera_device_id
            || old.output_device != new.output_device
            || (!old.pause_during_meetings && new.pause_during_meetings)
            || (!old.pause_during_camera && new.pause_during_camera)
            || (!old.respect_system_focus && new.respect_system_focus)
            || (!old.require_headphones && new.require_headphones)
        {
            self.player.stop_now();
            self.requeue_active("播报规则已改变，等待条件满足").await?;
            self.db.begin_backlog().await?;
        }
        if old.presence_enabled != new.presence_enabled
            || old.camera_assist_enabled != new.camera_assist_enabled
            || old.idle_seconds != new.idle_seconds
            || old.camera_device_id != new.camera_device_id
        {
            let mut rt = self.runtime.lock().await;
            invalidate(&mut rt, "unknown", "在场检测设置已更改");
            rt.camera.observation = None;
        }
        if old.camera_device_id != new.camera_device_id {
            crate::platform::camera::stop_preview(None)?;
            crate::platform::camera::reset_default_binding()?;
        }
        self.changed();
        Ok(new)
    }
    pub async fn adopt_legacy_theme(&self, theme: String) -> Result<(), String> {
        self.require_history_unlocked().await?;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        {
            let _control = self.settings_control.lock().await;
            if self.is_stopping() {
                return Err("Service is stopping".into());
            }
            let expected = crate::app::context::expected_settings_revision()
                .ok_or("CONFIGURATION_CONFLICT: Read settings before adopting a legacy theme")?;
            if let Some(mut settings) = self.db.adopt_theme_checked(theme, expected).await? {
                config::apply_environment(&mut settings);
                self.settings.write().await.theme = settings.theme;
                self.changed();
            }
        }
        #[cfg(not(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        )))]
        {
            let _ = theme;
        }
        Ok(())
    }
    pub(crate) async fn active_origin_for_secret_slot(&self, slot: &str) -> Option<String> {
        let guard = self.settings.read().await;
        match slot {
            "tts_openai" => OpenAiSpeechSettings::origin_of_url(&guard.speech.openai.base_url),
            "summary" => OpenAiSpeechSettings::origin_of_url(&guard.summary.base_url),
            "summary_fallback" => {
                OpenAiSpeechSettings::origin_of_url(&guard.summary.effective_fallback_base_url())
            }
            _ => None,
        }
    }
    /// Prepare updated persisted Settings (if origin needs to change) for atomic commit
    /// alongside a credential write. Must be called while holding `self.settings_control`.
    pub(crate) async fn prepare_provider_origin_update_locked(
        &self,
        slot: &str,
        clear: bool,
    ) -> Result<Option<(Settings, Option<String>)>, String> {
        let guard = self.settings.read().await;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let mut persisted = if self.db.files.is_some() {
            self.db.settings().await?
        } else {
            guard.clone()
        };
        #[cfg(not(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        )))]
        let mut persisted = guard.clone();
        let next_origin = if clear {
            None
        } else {
            match slot {
                "tts_openai" => OpenAiSpeechSettings::origin_of_url(&guard.speech.openai.base_url),
                "summary" => OpenAiSpeechSettings::origin_of_url(&guard.summary.base_url),
                "summary_fallback" => OpenAiSpeechSettings::origin_of_url(
                    &guard.summary.effective_fallback_base_url(),
                ),
                _ => return Ok(None),
            }
        };
        let already_matches = match slot {
            "tts_openai" => {
                persisted.speech.openai.credential_origin == next_origin
                    && guard.speech.openai.credential_origin == next_origin
            }
            "summary" => {
                persisted.summary.credential_origin == next_origin
                    && guard.summary.credential_origin == next_origin
            }
            "summary_fallback" => {
                persisted.summary.fallback_credential_origin == next_origin
                    && guard.summary.fallback_credential_origin == next_origin
            }
            _ => true,
        };
        if already_matches {
            return Ok(None);
        }
        match slot {
            "tts_openai" => persisted.speech.openai.credential_origin = next_origin.clone(),
            "summary" => persisted.summary.credential_origin = next_origin.clone(),
            "summary_fallback" => {
                persisted.summary.fallback_credential_origin = next_origin.clone()
            }
            _ => return Ok(None),
        }
        Ok(Some((persisted, next_origin)))
    }
    pub(crate) async fn apply_provider_origin_in_memory_locked(
        &self,
        slot: &str,
        next_origin: Option<String>,
    ) {
        let mut guard = self.settings.write().await;
        match slot {
            "tts_openai" => guard.speech.openai.credential_origin = next_origin,
            "summary" => guard.summary.credential_origin = next_origin,
            "summary_fallback" => guard.summary.fallback_credential_origin = next_origin,
            _ => return,
        }
        drop(guard);
        self.changed();
    }
    /// Prepare updated persisted Settings clearing any legacy plaintext `calendar_ics_url`
    /// when saving or deleting the `calendar_ics` credential slot. Must hold `settings_control`.
    pub(crate) async fn prepare_calendar_ics_legacy_clear_locked(
        &self,
    ) -> Result<Option<Settings>, String> {
        let guard = self.settings.read().await;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let mut persisted = if self.db.files.is_some() {
            self.db.settings().await?
        } else {
            guard.clone()
        };
        #[cfg(not(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        )))]
        let mut persisted = guard.clone();
        if persisted.calendar_ics_url.trim().is_empty() && guard.calendar_ics_url.trim().is_empty()
        {
            return Ok(None);
        }
        persisted.calendar_ics_url.clear();
        Ok(Some(persisted))
    }
    pub(crate) async fn clear_calendar_ics_legacy_in_memory_locked(&self) {
        let mut guard = self.settings.write().await;
        if !guard.calendar_ics_url.is_empty() {
            guard.calendar_ics_url.clear();
            drop(guard);
            self.changed();
        }
    }
    pub async fn clear_override(&self, variable: &str) -> Result<(), String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        {
            let _control = self.settings_control.lock().await;
            let expected = crate::app::context::expected_settings_revision()
                .ok_or("CONFIGURATION_CONFLICT: Read settings before changing an override")?;
            if self.db.settings_revision().await? != expected {
                return Err(
                    "CONFIGURATION_CONFLICT: Settings changed; reload before saving".into(),
                );
            }
            let undo = config::clear_file_override(variable)?;
            if let Err(error) = self.update_settings_locked(json!({}), Some(expected)).await {
                // Do not undo a committed setting just because later device/cache cleanup failed.
                if self.db.settings_revision().await.ok() == Some(expected)
                    && crate::storage::env_file::global()?.undo(undo).is_err()
                {
                    if let Some(files) = &self.db.files {
                        files.block();
                    }
                    return Err(
                        "Override rollback failed; restart and inspect configuration".into(),
                    );
                }
                return Err(error);
            }
            self.changed();
            Ok(())
        }
        #[cfg(not(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        )))]
        {
            let _ = variable;
            Err("Managed overrides unavailable on this host".into())
        }
    }
    fn restore_autostart(&self, old: &Settings, new: &Settings) {
        if old.autostart != new.autostart {
            let _ = self.host.set_autostart(old.autostart);
        }
    }
}
