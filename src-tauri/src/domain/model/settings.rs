//! Application settings, summary/server/shortcut configuration, and JSON merge helpers.
use super::speech::{decimal_value, SpeechSettings};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SummarySettings {
    pub context_tokens: u32,
    pub base_url: String,
    pub model: String,
    pub style: String,
    pub fallback_enabled: bool,
    pub fallback_base_url: String,
    pub fallback_model: String,
    pub fallback_reuse_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_credential_origin: Option<String>,
}
impl Default for SummarySettings {
    fn default() -> Self {
        Self {
            context_tokens: 16384,
            base_url: "https://api.openai.com/v1".into(),
            model: String::new(),
            style: "standard".into(),
            fallback_enabled: false,
            fallback_base_url: String::new(),
            fallback_model: String::new(),
            fallback_reuse_key: true,
            credential_origin: None,
            fallback_credential_origin: None,
        }
    }
}
impl SummarySettings {
    pub fn effective_fallback_base_url(&self) -> String {
        if self.fallback_base_url.trim().is_empty() {
            self.base_url.trim().to_owned()
        } else {
            self.fallback_base_url.trim().to_owned()
        }
    }

    pub fn bound_origin_for_slot(&self, slot: &str) -> Option<&str> {
        match slot {
            "summary" => self.credential_origin.as_deref(),
            "summary_fallback" => self.fallback_credential_origin.as_deref(),
            _ => None,
        }
        .map(str::trim)
        .filter(|s| !s.is_empty())
    }

    pub fn fallback_target(&self) -> Option<(String, String, &'static str)> {
        if !self.fallback_enabled || self.fallback_model.trim().is_empty() {
            return None;
        }
        let base_url = self.effective_fallback_base_url();
        let slot = if self.fallback_reuse_key {
            "summary"
        } else {
            "summary_fallback"
        };
        Some((base_url, self.fallback_model.trim().to_owned(), slot))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
}
impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            host: "127.0.0.1".into(),
            port: crate::instance::API_PORT,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ShortcutSettings {
    pub check_and_speak: Option<String>,
    pub toggle_mute: Option<String>,
    pub toggle_pause: Option<String>,
    pub skip_current: Option<String>,
    pub replay_last: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub output_language: String,
    pub theme: String,
    pub salutation: String,
    pub show_in_dock: bool,
    pub speech: SpeechSettings,
    pub summary: SummarySettings,
    pub server: ServerSettings,
    pub notifications_enabled: bool,
    pub presence_enabled: bool,
    pub camera_assist_enabled: bool,
    pub muted: bool,
    #[serde(default)]
    pub muted_until: Option<i64>,
    pub shortcuts: ShortcutSettings,
    pub paused: bool,
    pub quiet: bool,
    pub quiet_schedule_enabled: bool,
    pub quiet_start: String,
    pub quiet_end: String,
    pub pause_during_meetings: bool,
    pub pause_during_camera: bool,
    pub respect_system_focus: bool,
    pub require_headphones: bool,
    pub calendar_enabled: bool,
    // Legacy plaintext field retained for migration read-only; active ICS URL lives in secret storage.
    // Omitted once empty (after migration); never exposed by `api_value()`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub calendar_ics_url: String,
    pub calendar_meeting_guard: bool,
    pub calendar_pre_meeting_minutes: u32,
    pub morning_briefing_enabled: bool,
    pub retention_days: u32,
    pub merge_window_seconds: u64,
    pub idle_seconds: u64,
    // Legacy serialized fields retained for upgrades; neither affects presence or speech.
    pub identity_ttl_seconds: u64,
    pub away_poll_seconds: u64,
    pub duck_other_audio: bool,
    pub caption_mode: String,
    pub output_device: String,
    pub camera_device_id: String,
    pub onboarding_completed: bool,
    pub autostart: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            output_language: "zh".into(),
            salutation: "先生".into(),
            show_in_dock: true,
            speech: Default::default(),
            summary: Default::default(),
            server: Default::default(),
            notifications_enabled: false,
            presence_enabled: true,
            camera_assist_enabled: false,
            muted: false,
            muted_until: None,
            shortcuts: ShortcutSettings::default(),
            paused: false,
            quiet: false,
            quiet_schedule_enabled: false,
            quiet_start: "23:00".into(),
            quiet_end: "08:00".into(),
            pause_during_meetings: true,
            pause_during_camera: true,
            respect_system_focus: false,
            require_headphones: false,
            calendar_enabled: false,
            calendar_ics_url: String::new(),
            calendar_meeting_guard: true,
            calendar_pre_meeting_minutes: 5,
            morning_briefing_enabled: false,
            retention_days: 7,
            merge_window_seconds: 5,
            idle_seconds: 120,
            identity_ttl_seconds: 300,
            away_poll_seconds: 60,
            duck_other_audio: false,
            caption_mode: "always".into(),
            output_device: "default".into(),
            camera_device_id: "default".into(),
            onboarding_completed: false,
            autostart: false,
        }
    }
}
impl Settings {
    pub fn persisted_value(&self) -> Value {
        let mut normalized = self.clone();
        normalized
            .speech
            .ensure_profiles(&normalized.output_language);
        let mut value = serde_json::json!(normalized);
        value["speech"]["speed"] = serde_json::json!(decimal_value(normalized.speech.speed, 2));
        value["speech"]["volume"] = serde_json::json!(decimal_value(normalized.speech.volume, 1));
        if let Some(profiles) = value["speech"]["profiles"].as_object_mut() {
            for (lang, profile) in &normalized.speech.profiles {
                if let Some(entry) = profiles.get_mut(lang).and_then(Value::as_object_mut) {
                    entry.insert(
                        "speed".into(),
                        serde_json::json!(decimal_value(profile.speed, 2)),
                    );
                }
            }
        }
        if let Some(profiles) = value["speech"]["openai"]["profiles"].as_object_mut() {
            for (lang, profile) in &normalized.speech.openai.profiles {
                if let Some(entry) = profiles.get_mut(lang).and_then(Value::as_object_mut) {
                    entry.insert(
                        "speed".into(),
                        serde_json::json!(decimal_value(profile.speed, 2)),
                    );
                }
            }
        }
        value
    }
    pub fn api_value(&self) -> Value {
        let mut value = self.persisted_value();
        if let Some(object) = value.as_object_mut() {
            object.remove("calendar_ics_url");
        }
        value
    }
}

// Apply only supplied settings fields and keep the other saved values.
pub fn deep_merge(target: &mut Value, patch: Value) {
    match (target, patch) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                deep_merge(a.entry(k).or_insert(Value::Null), v);
            }
        }
        (a, b) => *a = b,
    }
}
