//! Speech, TTS provider profile, and scoped pronunciation dictionary models.
use serde::{Deserialize, Serialize};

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
                pitch: -1,
            }
        } else {
            Self {
                voice_id: "Chinese (Mandarin)_Gentleman".into(),
                speed: 1.1,
                pitch: -1,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_origin: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub profiles: std::collections::BTreeMap<String, OpenAiVoiceProfile>,
}
impl OpenAiSpeechSettings {
    pub fn origin_of_url(raw: &str) -> Option<String> {
        let parsed = reqwest::Url::parse(raw.trim()).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return None;
        }
        Some(parsed.origin().ascii_serialization())
    }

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
            credential_origin: None,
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

    pub fn minimax_url_for_slot(&self, slot: &str) -> Option<&str> {
        match slot {
            "minimax" => Some(self.original_endpoint.as_deref().unwrap_or(&self.base_url)),
            "minimax_cn" => Some("https://api.minimaxi.com/v1/t2a_v2"),
            "minimax_global" => Some("https://api.minimax.io/v1/t2a_v2"),
            "minimax_custom" if self.credential() == slot => Some(&self.base_url),
            _ => None,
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
