// Shared data shapes for settings, messages, jobs, and current device state.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PronunciationRule {
    pub word: String,
    pub pronunciation: String,
    /// Scope of the rule: "all" (default), "zh", or "en".
    pub scope: String,
}
impl Default for PronunciationRule {
    fn default() -> Self {
        Self {
            word: String::new(),
            pronunciation: String::new(),
            scope: "all".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PronunciationDictionary {
    pub tone: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<PronunciationRule>,
}
impl PronunciationDictionary {
    pub fn effective_rules(&self) -> Vec<PronunciationRule> {
        if !self.rules.is_empty() {
            return self.rules.clone();
        }
        self.tone
            .iter()
            .filter_map(|entry| {
                let (word, pronunciation) = entry.split_once('/')?;
                Some(PronunciationRule {
                    word: word.to_owned(),
                    pronunciation: pronunciation.to_owned(),
                    scope: "all".into(),
                })
            })
            .collect()
    }

    pub fn tone_for_language(&self, language: &str) -> Vec<String> {
        let rules = self.effective_rules();
        let specific_words: std::collections::HashSet<&str> = rules
            .iter()
            .filter(|rule| rule.scope == language)
            .map(|rule| rule.word.trim())
            .collect();
        rules
            .iter()
            .filter(|rule| {
                rule.scope == language
                    || (rule.scope == "all" && !specific_words.contains(rule.word.trim()))
            })
            .map(|rule| format!("{}/{}", rule.word, rule.pronunciation))
            .collect()
    }
}
impl Default for PronunciationDictionary {
    fn default() -> Self {
        Self {
            tone: vec!["ORIS/Oris".into()],
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SpeechProfile {
    pub voice_id: String,
    pub speed: f32,
    pub pitch: i32,
}
impl SpeechProfile {
    pub fn default_for(language: &str) -> Self {
        if language == "en" {
            Self {
                voice_id: "English_Trustworthy_Man".into(),
                speed: 1.0,
                pitch: -2,
            }
        } else {
            Self {
                voice_id: "Chinese (Mandarin)_Gentleman".into(),
                speed: 1.1,
                pitch: 0,
            }
        }
    }
}
impl Default for SpeechProfile {
    fn default() -> Self {
        Self::default_for("zh")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OpenAiVoiceProfile {
    pub voice_id: String,
    pub speed: f32,
}
impl OpenAiVoiceProfile {
    pub fn default_for(language: &str) -> Self {
        if language == "en" {
            Self {
                voice_id: "onyx".into(),
                speed: 1.0,
            }
        } else {
            Self {
                voice_id: "coral".into(),
                speed: 1.1,
            }
        }
    }
}
impl Default for OpenAiVoiceProfile {
    fn default() -> Self {
        Self::default_for("zh")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OpenAiSpeechSettings {
    pub base_url: String,
    pub model: String,
    pub reuse_summary_credentials: bool,
    pub instructions: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub profiles: std::collections::BTreeMap<String, OpenAiVoiceProfile>,
}
impl OpenAiSpeechSettings {
    pub fn profile_for(&self, language: &str) -> OpenAiVoiceProfile {
        let lang = if language == "en" { "en" } else { "zh" };
        self.profiles
            .get(lang)
            .cloned()
            .unwrap_or_else(|| OpenAiVoiceProfile::default_for(lang))
    }

    pub fn ensure_profiles(&mut self) {
        self.profiles
            .entry("zh".into())
            .or_insert_with(|| OpenAiVoiceProfile::default_for("zh"));
        self.profiles
            .entry("en".into())
            .or_insert_with(|| OpenAiVoiceProfile::default_for("en"));
    }
}
impl Default for OpenAiSpeechSettings {
    fn default() -> Self {
        let mut profiles = std::collections::BTreeMap::new();
        profiles.insert("zh".into(), OpenAiVoiceProfile::default_for("zh"));
        profiles.insert("en".into(), OpenAiVoiceProfile::default_for("en"));
        Self {
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini-tts".into(),
            reuse_summary_credentials: false,
            instructions: String::new(),
            profiles,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechSettings {
    pub provider: String,
    // Existing keys remain bound to the original endpoint when a site is selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_endpoint: Option<String>,
    pub base_url: String,
    pub model: String,
    pub voice_id: String,
    pub speed: f32,
    pub pitch: i32,
    pub volume: f32,
    pub pronunciation_dict: PronunciationDictionary,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub profiles: std::collections::BTreeMap<String, SpeechProfile>,
    #[serde(default)]
    pub openai: OpenAiSpeechSettings,
}
impl SpeechSettings {
    pub fn profile_for(&self, language: &str) -> SpeechProfile {
        self.profiles
            .get(language)
            .cloned()
            .unwrap_or_else(|| SpeechProfile::default_for(language))
    }

    pub fn ensure_profiles(&mut self, active_language: &str) {
        let active = if active_language == "en" { "en" } else { "zh" };
        let other = if active == "en" { "zh" } else { "en" };
        self.profiles
            .entry(active.into())
            .or_insert_with(|| SpeechProfile {
                voice_id: self.voice_id.clone(),
                speed: self.speed,
                pitch: self.pitch,
            });
        self.profiles
            .entry(other.into())
            .or_insert_with(|| SpeechProfile::default_for(other));
        self.openai.ensure_profiles();
    }

    pub fn sync_from_active(&mut self, active_language: &str) {
        let active = if active_language == "en" { "en" } else { "zh" };
        self.ensure_profiles(active);
        self.profiles.insert(
            active.into(),
            SpeechProfile {
                voice_id: self.voice_id.clone(),
                speed: self.speed,
                pitch: self.pitch,
            },
        );
    }

    pub fn apply_language_profile(&mut self, language: &str) {
        let lang = if language == "en" { "en" } else { "zh" };
        let profile = self.profile_for(lang);
        self.voice_id = profile.voice_id;
        self.speed = profile.speed;
        self.pitch = profile.pitch;
    }

    pub fn for_language(&self, language: &str) -> Self {
        let mut next = self.clone();
        next.apply_language_profile(language);
        next
    }

    pub fn for_site(&self, site: &str) -> Result<Self, String> {
        let mut next = self.clone();
        let original = self.original_endpoint.as_ref().unwrap_or(&self.base_url);
        next.base_url = match site {
            "original" => original.clone(),
            "cn" => "https://api.minimaxi.com/v1/t2a_v2".into(),
            "global" => "https://api.minimax.io/v1/t2a_v2".into(),
            _ => return Err("Unknown MiniMax site".into()),
        };
        next.original_endpoint = Some(original.clone());
        Ok(next)
    }

    pub fn active_credential(&self) -> &'static str {
        if self.provider == "openai" {
            if self.openai.reuse_summary_credentials {
                "summary"
            } else {
                "tts_openai"
            }
        } else {
            self.credential()
        }
    }

    pub fn credential(&self) -> &'static str {
        match self.original_endpoint.as_deref() {
            None => "minimax",
            Some(original) if original == self.base_url => "minimax",
            Some(_) if self.base_url == "https://api.minimax.io/v1/t2a_v2" => "minimax_global",
            Some(_) if self.base_url == "https://api.minimaxi.com/v1/t2a_v2" => "minimax_cn",
            Some(_) => "minimax_custom",
        }
    }
}
impl Default for SpeechSettings {
    fn default() -> Self {
        let zh = SpeechProfile::default_for("zh");
        let en = SpeechProfile::default_for("en");
        let mut profiles = std::collections::BTreeMap::new();
        profiles.insert("zh".into(), zh.clone());
        profiles.insert("en".into(), en);
        Self {
            provider: "minimax".into(),
            original_endpoint: None,
            base_url: "https://api.minimaxi.com/v1/t2a_v2".into(),
            model: "speech-2.8-hd".into(),
            voice_id: zh.voice_id,
            speed: zh.speed,
            pitch: zh.pitch,
            volume: 1.0,
            pronunciation_dict: Default::default(),
            profiles,
            openai: OpenAiSpeechSettings::default(),
        }
    }
}
// f32 is used by the audio engine. Round only at JSON/UI boundaries, not in fingerprints.
pub fn decimal_value(value: f32, places: i32) -> f64 {
    let scale = 10_f64.powi(places);
    (f64::from(value) * scale).round() / scale
}
impl Settings {
    pub fn api_value(&self) -> Value {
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
}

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
        }
    }
}
impl SummarySettings {
    pub fn fallback_target(&self) -> Option<(String, String, &'static str)> {
        if !self.fallback_enabled || self.fallback_model.trim().is_empty() {
            return None;
        }
        let base_url = if self.fallback_base_url.trim().is_empty() {
            self.base_url.trim().to_owned()
        } else {
            self.fallback_base_url.trim().to_owned()
        };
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
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    #[serde(default)]
    pub revision: u64,
    pub id: String,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub sensitivity: String,
    pub summary_enabled: bool,
    pub token_hint: Option<String>,
    pub config: Value,
    pub created_at: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
// The original message. Keep it even when a job uses a shorter summary.
pub struct EventRecord {
    #[serde(default)]
    pub mail_date: Option<String>,
    #[serde(default)]
    pub mail_identity: Option<String>,
    #[serde(default)]
    pub source_kind: String,
    pub id: String,
    pub source_id: String,
    pub source: String,
    pub title: String,
    pub body: String,
    pub conversation_id: String,
    pub priority: String,
    pub sensitivity: String,
    pub created_at: i64,
    pub handled: bool,
}
// Localized presentation is separate from immutable email evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailPresentation {
    #[serde(default)]
    pub event_id: String,
    pub title: String,
    pub sender: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
// One unit of queued speech. It may refer to several original messages.
pub struct Job {
    #[serde(default)]
    pub replay_of: Option<String>,
    #[serde(default)]
    pub playback_run_id: String,
    #[serde(default)]
    pub playback_history: PlaybackHistory,
    #[serde(default)]
    pub content: super::content::ContentState,
    #[serde(default)]
    pub speech: super::content::SpeechProgress,
    #[serde(default)]
    pub summary_retry: super::summary_retry::SummaryRetry,
    #[serde(default)]
    pub mail_presentations: Vec<MailPresentation>,
    #[serde(default)]
    pub output_language: String,
    #[serde(default)]
    pub summary_event_ids: Vec<String>,
    #[serde(default)]
    pub summary_mode: Option<String>,
    #[serde(default)]
    pub delivery_mode: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub deleted: bool,
    pub id: String,
    pub source_id: String,
    pub source_name: String,
    pub kind: String,
    pub title: String,
    pub text: String,
    pub original_text: String,
    // Keep links to every original message included in this job.
    pub event_ids: Vec<String>,
    pub status: String,
    pub wait_reason: Option<String>,
    pub error: Option<String>,
    pub priority: String,
    pub sensitivity: String,
    pub created_at: i64,
    pub updated_at: i64,
    // Earliest time the scheduler may process this job, in milliseconds.
    pub ready_at: i64,
    #[serde(default)]
    // Fixed end of the short message batch; new messages do not move it.
    pub merge_until: i64,
    pub expires_at: Option<i64>,
    pub handled: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackHistory {
    pub successes: u64,
    pub earlier_unknown: bool,
    pub last_success: Option<i64>,
    pub completed_times: Vec<i64>,
    pub active_state: Option<String>,
    pub active_error: Option<String>,
}
// Replaying a replay keeps one marker instead of growing the title each time.
#[cfg(test)]
pub fn replay_title(title: &str) -> String {
    format!("重播 · {}", title.trim_start_matches("重播 · "))
}
impl Job {
    pub fn requires_output_language(&self) -> bool {
        !matches!(self.kind.as_str(), "speak" | "reminder") || !self.output_language.is_empty()
    }
    pub fn terminal(&self) -> bool {
        matches!(
            self.status.as_str(),
            "completed" | "skipped" | "expired" | "cancelled"
        )
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MailConfig {
    pub id: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub mailbox: String,
    pub secret_env: String,
    pub credential_mode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub credential_id: String,
}
impl Default for MailConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            host: String::new(),
            port: 993,
            username: String::new(),
            mailbox: "INBOX".into(),
            secret_env: "ORIS_IMAP_PASSWORD".into(),
            credential_mode: "managed".into(),
            credential_id: String::new(),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationRule {
    #[serde(default)]
    pub revision: u64,
    pub id: String,
    pub name: String,
    pub trigger: String,
    pub source_id: Option<String>,
    pub enabled: bool,
    pub executable: String,
    pub args: Vec<String>,
    pub timeout_seconds: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationRun {
    pub id: String,
    #[serde(default)]
    pub operation_id: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub event_id: Option<String>,
    #[serde(default)]
    pub rule_version: Option<String>,
    pub rule_id: String,
    pub rule_name: String,
    pub event: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub success: bool,
    pub output: String,
    pub error: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
// What the app currently knows about the user, identity, and device permissions.
pub struct Presence {
    pub state: String,
    pub identity_valid: bool,
    pub identity_expires_at: Option<i64>,
    pub last_verified_at: Option<i64>,
    pub last_verification_ms: Option<u64>,
    pub reason: String,
    pub locked: bool,
    pub idle_seconds: f64,
    pub camera_permission: String,
    pub camera_busy: bool,
    #[serde(default)]
    pub output_muted: bool,
    #[serde(default)]
    pub output_builtin_speaker: bool,
    #[serde(default = "default_true")]
    pub output_device_available: bool,
    #[serde(default)]
    pub focus_active: bool,
    #[serde(default)]
    pub focus_status: String,
    pub microphone_busy: bool,
    pub microphone_status: String,
    pub accessibility: bool,
    pub input_monitoring: bool,
    pub enrolled: bool,
    pub identity_samples: usize,
    #[serde(default)]
    pub identity_storage_error: Option<String>,
}
impl Default for Presence {
    fn default() -> Self {
        Self {
            state: "unknown".into(),
            identity_valid: false,
            identity_expires_at: None,
            last_verified_at: None,
            last_verification_ms: None,
            reason: "等待身份核验".into(),
            locked: false,
            idle_seconds: 0.0,
            camera_permission: "unknown".into(),
            camera_busy: false,
            output_muted: false,
            output_builtin_speaker: false,
            output_device_available: true,
            focus_active: false,
            focus_status: "unsupported".into(),
            microphone_busy: false,
            microphone_status: "unknown".into(),
            accessibility: false,
            input_monitoring: false,
            enrolled: false,
            identity_samples: 0,
            identity_storage_error: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playback {
    pub job_id: Option<String>,
    pub status: String,
    pub elapsed_ms: u64,
    pub duration_ms: Option<u64>,
}
impl Default for Playback {
    fn default() -> Self {
        Self {
            job_id: None,
            status: "idle".into(),
            elapsed_ms: 0,
            duration_ms: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
// Input from an external caller. Validate it and apply source rules before saving.
pub struct Incoming {
    #[serde(skip)]
    pub reminder_at: Option<i64>,
    #[serde(skip)]
    pub notification_time: Option<i64>,
    #[serde(skip)]
    pub mail_date: Option<String>,
    #[serde(skip)]
    pub mail_notice: Option<String>,
    #[serde(skip)]
    pub notice_language: String,
    pub text: String,
    pub title: String,
    pub body: String,
    pub conversation_id: String,
    pub priority: String,
    pub sensitivity: String,
    pub event_id: Option<String>,
    pub ttl_seconds: Option<u64>,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub mail_identity: Option<String>,
}
impl Default for Incoming {
    fn default() -> Self {
        Self {
            reminder_at: None,
            notification_time: None,
            mail_date: None,
            text: String::new(),
            title: String::new(),
            body: String::new(),
            conversation_id: String::new(),
            priority: "normal".into(),
            sensitivity: "normal".into(),
            event_id: None,
            ttl_seconds: Some(86400),
            mail_identity: None,
            mail_notice: None,
            notice_language: String::new(),
        }
    }
}
// Legacy callers may still send this field. It no longer changes delivery.
#[cfg(test)]
pub fn effective_sensitivity(_source: &str, _requested: &str) -> String {
    "normal".into()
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn salutation_defaults_and_empty_values_are_backward_compatible() {
        let old: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(old.salutation, "先生");
        assert!(old.show_in_dock);
        let hidden: Settings =
            serde_json::from_value(serde_json::json!({"show_in_dock":false})).unwrap();
        assert_eq!(hidden.api_value()["show_in_dock"], false);
        let empty: Settings = serde_json::from_value(serde_json::json!({"salutation":""})).unwrap();
        assert_eq!(empty.salutation, "");
        assert_eq!(empty.api_value()["salutation"], "");
    }
    #[test]
    fn settings_json_uses_control_precision_without_changing_voice_fingerprints() {
        let mut settings = Settings::default();
        settings.speech.volume = 0.7;
        let value = settings.api_value();
        assert_eq!(value["speech"]["speed"], serde_json::json!(1.1));
        assert_eq!(value["speech"]["pitch"], serde_json::json!(0));
        assert_eq!(
            value["speech"]["profiles"]["zh"]["speed"],
            serde_json::json!(1.1)
        );
        assert_eq!(
            value["speech"]["profiles"]["zh"]["pitch"],
            serde_json::json!(0)
        );
        assert_eq!(
            value["speech"]["profiles"]["en"]["speed"],
            serde_json::json!(1.0)
        );
        assert_eq!(
            value["speech"]["profiles"]["en"]["pitch"],
            serde_json::json!(-2)
        );
        assert_eq!(value["speech"]["volume"], serde_json::json!(0.7));
        let restored: Settings = serde_json::from_value(value).unwrap();
        assert_eq!(
            serde_json::to_string(&restored.speech).unwrap(),
            serde_json::to_string(&settings.speech).unwrap()
        );
        settings.speech.speed = 1.35;
        assert_eq!(
            settings.api_value()["speech"]["speed"],
            serde_json::json!(1.35)
        );
        assert_eq!(
            settings.api_value()["speech"]["pitch"],
            serde_json::json!(0)
        );
    }
    #[test]
    fn replay_titles_keep_one_marker() {
        assert_eq!(replay_title("晚上好"), "重播 · 晚上好");
        assert_eq!(replay_title("重播 · 晚上好"), "重播 · 晚上好");
        assert_eq!(replay_title("重播 · 重播 · 晚上好"), "重播 · 晚上好");
        assert_eq!(
            replay_title(&replay_title("晚上好")),
            replay_title("晚上好")
        );
        assert_eq!(replay_title("关于重播的说明"), "重播 · 关于重播的说明");
    }
    #[test]
    fn legacy_privacy_fields_do_not_change_delivery() {
        assert_eq!(effective_sensitivity("private", "normal"), "normal");
        assert_eq!(effective_sensitivity("normal", "normal"), "normal");
    }
    #[test]
    fn partial_settings_preserve_voice() {
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        deep_merge(&mut v, serde_json::json!({"speech":{"speed":1.15}}));
        let s: Settings = serde_json::from_value(v).unwrap();
        assert_eq!(s.speech.pitch, 0);
        assert_eq!(s.speech.speed, 1.15);
    }
    #[test]
    fn scoped_pronunciation_rules_filter_and_override_by_language() {
        let dict = PronunciationDictionary {
            tone: Vec::new(),
            rules: vec![
                PronunciationRule {
                    word: "ORIS".into(),
                    pronunciation: "Oris".into(),
                    scope: "all".into(),
                },
                PronunciationRule {
                    word: "API".into(),
                    pronunciation: "A P I".into(),
                    scope: "zh".into(),
                },
                PronunciationRule {
                    word: "ORIS".into(),
                    pronunciation: "Oh-ris".into(),
                    scope: "en".into(),
                },
            ],
        };
        assert_eq!(dict.tone_for_language("zh"), vec!["ORIS/Oris", "API/A P I"]);
        assert_eq!(dict.tone_for_language("en"), vec!["ORIS/Oh-ris"]);
    }
}
