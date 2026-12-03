//! Shared domain data shapes for settings, messages, jobs, and live device state.
mod jobs;
mod presence;
mod settings;
mod speech;

pub use jobs::*;
pub use presence::*;
pub use settings::*;
pub use speech::*;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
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
        assert_eq!(value["speech"]["pitch"], serde_json::json!(-1));
        assert_eq!(
            value["speech"]["profiles"]["zh"]["speed"],
            serde_json::json!(1.1)
        );
        assert_eq!(
            value["speech"]["profiles"]["zh"]["pitch"],
            serde_json::json!(-1)
        );
        assert_eq!(
            value["speech"]["profiles"]["en"]["speed"],
            serde_json::json!(1.0)
        );
        assert_eq!(
            value["speech"]["profiles"]["en"]["pitch"],
            serde_json::json!(-1)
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
            serde_json::json!(-1)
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
        assert_eq!(s.speech.pitch, -1);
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
