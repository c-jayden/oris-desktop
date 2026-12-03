// Load app settings, apply environment values, and check allowed ranges.
use crate::domain::model::*;
use std::collections::BTreeMap;

fn value(key: &str) -> Option<String> {
    environment_value(key).filter(|v| !v.trim().is_empty())
}
pub fn environment_value(key: &str) -> Option<String> {
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    {
        super::env_file::global().ok()?.get(key)
    }
    #[cfg(not(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    )))]
    {
        std::env::var(key).ok()
    }
}
// Environment values override saved settings when the app starts.
pub fn apply_environment(s: &mut Settings) {
    apply_environment_from(s, &environment_value);
}
pub fn apply_environment_from(s: &mut Settings, resolve: &impl Fn(&str) -> Option<String>) {
    let value = |key: &str| resolve(key).filter(|value| !value.trim().is_empty());
    if let Some(v) = value("ORIS_MINIMAX_BASE_URL") {
        s.speech.base_url = v;
    }
    if let Some(v) = value("ORIS_MINIMAX_MODEL") {
        s.speech.model = v;
    }
    if let Some(v) = value("ORIS_MINIMAX_VOICE_ID") {
        s.speech.voice_id = v;
        s.speech.sync_from_active(&s.output_language);
    }
    if let Some(v) = value("ORIS_MINIMAX_SPEED").and_then(|v| v.parse().ok()) {
        s.speech.speed = v;
        s.speech.sync_from_active(&s.output_language);
    }
    if let Some(v) = value("ORIS_MINIMAX_PITCH").and_then(|v| v.parse().ok()) {
        s.speech.pitch = v;
        s.speech.sync_from_active(&s.output_language);
    }
    if let Some(v) = value("ORIS_SUMMARY_BASE_URL") {
        s.summary.base_url = v;
    }
    if let Some(v) = value("ORIS_SUMMARY_MODEL") {
        s.summary.model = v;
    }
    if let Some(v) = value("ORIS_API_HOST") {
        s.server.host = v;
    }
    if let Some(v) = value("ORIS_API_PORT").and_then(|v| v.parse().ok()) {
        s.server.port = v;
    }
    if let Some(v) = value("ORIS_API_ENABLED") {
        s.server.enabled = v == "true" || v == "1";
    }
}

pub(crate) const ENV_FIELDS: &[(&str, &[&str])] = &[
    ("ORIS_MINIMAX_BASE_URL", &["speech", "base_url"]),
    ("ORIS_MINIMAX_MODEL", &["speech", "model"]),
    ("ORIS_MINIMAX_VOICE_ID", &["speech", "voice_id"]),
    ("ORIS_MINIMAX_SPEED", &["speech", "speed"]),
    ("ORIS_MINIMAX_PITCH", &["speech", "pitch"]),
    ("ORIS_SUMMARY_BASE_URL", &["summary", "base_url"]),
    ("ORIS_SUMMARY_MODEL", &["summary", "model"]),
    ("ORIS_API_HOST", &["server", "host"]),
    ("ORIS_API_PORT", &["server", "port"]),
    ("ORIS_API_ENABLED", &["server", "enabled"]),
];

/// Strict allowlist of launch-environment variables accepted by the isolated Service host.
/// Ambient OS variables and unknown `ORIS_*` keys are never imported.
fn is_supported_process_override(key: &str) -> bool {
    if ENV_FIELDS.iter().any(|(allowed, _)| *allowed == key) {
        return true;
    }
    if matches!(
        key,
        "ORIS_MINIMAX_API_KEY"
            | "ORIS_MINIMAX_API_KEY_ORIGIN"
            | "ORIS_MINIMAX_CN_API_KEY"
            | "ORIS_MINIMAX_GLOBAL_API_KEY"
            | "ORIS_MINIMAX_CUSTOM_API_KEY"
            | "ORIS_MINIMAX_CUSTOM_API_KEY_ORIGIN"
            | "ORIS_OPENAI_TTS_API_KEY"
            | "ORIS_SUMMARY_API_KEY"
            | "ORIS_SUMMARY_FALLBACK_API_KEY"
            | "ORIS_CALENDAR_ICS_URL"
    ) {
        return true;
    }
    if let Some(middle) = key
        .strip_prefix("ORIS_MAIL_")
        .and_then(|rest| rest.strip_suffix("_PASSWORD"))
    {
        return !middle.is_empty()
            && middle
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
    }
    false
}

pub(crate) fn filter_process_overrides<I, K, V>(vars: I) -> BTreeMap<String, String>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<std::ffi::OsStr>,
    V: AsRef<std::ffi::OsStr>,
{
    let mut out = BTreeMap::new();
    for (k, v) in vars {
        let (Some(key), Some(val)) = (k.as_ref().to_str(), v.as_ref().to_str()) else {
            continue;
        };
        if is_supported_process_override(key)
            && !val.trim().is_empty()
            && val.len() <= 32768
            && !val.chars().any(char::is_control)
        {
            out.insert(key.to_owned(), val.to_owned());
        }
    }
    out
}

pub(crate) fn capture_process_overrides() -> BTreeMap<String, String> {
    filter_process_overrides(std::env::vars_os())
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub fn validate_environment() -> Result<(), String> {
    for key in ["ORIS_MINIMAX_SPEED", "ORIS_MINIMAX_PITCH", "ORIS_API_PORT"] {
        if let Some(value) = value(key) {
            let valid = match key {
                "ORIS_MINIMAX_SPEED" => value
                    .parse::<f32>()
                    .is_ok_and(|v| v.is_finite() && (0.5..=2.0).contains(&v)),
                "ORIS_MINIMAX_PITCH" => value.parse::<i32>().is_ok_and(|v| (-12..=12).contains(&v)),
                _ => value.parse::<u16>().is_ok_and(|v| v > 0),
            };
            if !valid {
                return Err(format!("环境变量 {key} 的类型或范围无效；值未显示"));
            }
        }
    }
    if value("ORIS_API_ENABLED")
        .is_some_and(|v| !matches!(v.as_str(), "true" | "false" | "1" | "0"))
    {
        return Err("ORIS_API_ENABLED 必须为 true/false 或 1/0".into());
    }
    Ok(())
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub fn environment_overrides() -> Vec<serde_json::Value> {
    ENV_FIELDS.iter().filter_map(|(key, path)| {
        value(key)?;
        Some(serde_json::json!({"field":path.join("."),"variable":key,"origin":super::env_file::global().ok()?.origin(key)}))
    }).collect()
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub fn filter_settings_patch(patch: serde_json::Value) -> Result<serde_json::Value, String> {
    let mut effective = Settings::default();
    apply_environment(&mut effective);
    let effective = serde_json::to_value(effective).map_err(|_| "无法校验环境覆盖")?;
    let overrides: Vec<_> = ENV_FIELDS
        .iter()
        .filter(|(key, _)| value(key).is_some())
        .map(|(key, path)| (*key, *path))
        .collect();
    strip_overrides(patch, &effective, &overrides)
}
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub fn clear_file_override(variable: &str) -> Result<super::env_file::Undo, String> {
    if !ENV_FIELDS.iter().any(|(key, _)| *key == variable) {
        return Err("不支持移除此覆盖项".into());
    }
    let env = super::env_file::global()?;
    if env.origin(variable) == Some("process_env") {
        return Err("此项由启动进程提供，不能通过修改 .env 覆盖".into());
    }
    env.change_with_undo(variable, None)
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
fn strip_overrides(
    mut patch: serde_json::Value,
    effective: &serde_json::Value,
    fields: &[(&str, &[&str])],
) -> Result<serde_json::Value, String> {
    for (variable, path) in fields {
        let pointer = format!("/{}", path.join("/"));
        if let Some(requested) = patch.pointer(&pointer) {
            if Some(requested) != effective.pointer(&pointer) {
                return Err(format!(
                    "{} 由环境变量 {variable} 覆盖；未写入 config.toml。请调整对应环境变量",
                    path.join(".")
                ));
            }
            let parent = if path.len() == 1 {
                String::new()
            } else {
                format!("/{}", path[..path.len() - 1].join("/"))
            };
            if let Some(object) = patch
                .pointer_mut(&parent)
                .and_then(serde_json::Value::as_object_mut)
            {
                object.remove(path[path.len() - 1]);
            }
        }
    }
    Ok(patch)
}
// Reject invalid settings before they can change runtime behavior.
pub fn validate(s: &Settings) -> Result<(), String> {
    if !(4096..=262144).contains(&s.summary.context_tokens) {
        return Err("模型上下文预算须为4096至262144 tokens".into());
    }
    if !matches!(
        s.summary.style.as_str(),
        "concise" | "standard" | "detailed"
    ) {
        return Err("摘要风格无效".into());
    }
    if s.summary.fallback_model.len() > 200
        || s.summary.fallback_model.chars().any(char::is_control)
    {
        return Err("回退模型标识无效".into());
    }
    if !matches!(s.output_language.as_str(), "zh" | "en") {
        return Err("摘要与播报语言无效".into());
    }
    if !matches!(s.theme.as_str(), "light" | "dark" | "system") {
        return Err("外观设置无效".into());
    }
    if s.salutation.chars().count() > 40 || s.salutation.chars().any(char::is_control) {
        return Err("称呼最多 40 个字符，不能包含换行或控制字符".into());
    }
    if !matches!(s.server.host.as_str(), "127.0.0.1" | "0.0.0.0") || s.server.port == 0 {
        return Err("接口地址必须为 127.0.0.1 或 0.0.0.0，端口须大于零".into());
    }
    if !crate::integrations::services::is_supported_speech_provider(&s.speech.provider) {
        return Err("不支持的语音服务商".into());
    }
    crate::integrations::calendar_ics::normalize_ics_url(&s.calendar_ics_url)?;
    if !matches!(
        s.caption_mode.as_str(),
        "always" | "when_muted_or_unavailable" | "billing_fallback_only" | "off"
    ) {
        return Err("字幕显示模式无效".into());
    }
    if !s.speech.speed.is_finite()
        || !(0.5..=2.0).contains(&s.speech.speed)
        || !(-12..=12).contains(&s.speech.pitch)
        || !s.speech.volume.is_finite()
        || !(0.0..=1.0).contains(&s.speech.volume)
    {
        return Err("语速范围为 0.5–2，声调 −12–12，音量 0–1".into());
    }
    for (lang, profile) in &s.speech.profiles {
        if !matches!(lang.as_str(), "zh" | "en") {
            return Err("声音配置语言无效".into());
        }
        if !profile.speed.is_finite()
            || !(0.5..=2.0).contains(&profile.speed)
            || !(-12..=12).contains(&profile.pitch)
        {
            return Err("语速范围为 0.5–2，声调 −12–12，音量 0–1".into());
        }
        if profile.voice_id.len() > 256 || profile.voice_id.chars().any(char::is_control) {
            return Err("音色标识无效".into());
        }
    }
    if !matches!(s.calendar_pre_meeting_minutes, 0 | 5 | 10 | 15) {
        return Err("会前提醒提前时间仅支持关闭、5、10 或 15 分钟".into());
    }
    if s.retention_days > 365
        || s.merge_window_seconds > 60
        || !(15..=3600).contains(&s.idle_seconds)
    {
        return Err("保留天数或检测时间超出允许范围".into());
    }
    let mut seen_shortcuts = std::collections::HashSet::new();
    for binding in [
        &s.shortcuts.check_and_speak,
        &s.shortcuts.toggle_mute,
        &s.shortcuts.toggle_pause,
        &s.shortcuts.skip_current,
        &s.shortcuts.replay_last,
    ] {
        if let Some(key) = binding.as_deref() {
            if !seen_shortcuts.insert(key) {
                return Err("全局热键不能使用同一个组合键".into());
            }
        }
    }
    if s.camera_device_id.is_empty()
        || s.camera_device_id.len() > 512
        || s.camera_device_id.chars().any(char::is_control)
    {
        return Err("摄像头设备标识无效".into());
    }
    let tones = &s.speech.pronunciation_dict.tone;
    let rules = &s.speech.pronunciation_dict.rules;
    if tones.len() > 100
        || tones.iter().any(|entry| {
            entry.len() > 512
                || entry.chars().any(char::is_control)
                || entry
                    .split_once('/')
                    .is_none_or(|(from, to)| from.trim().is_empty() || to.trim().is_empty())
        })
        || rules.len() > 100
        || rules.iter().any(|rule| {
            !matches!(rule.scope.as_str(), "all" | "zh" | "en")
                || rule.word.trim().is_empty()
                || rule.pronunciation.trim().is_empty()
                || rule.word.contains('/')
                || rule.word.chars().any(char::is_control)
                || rule.pronunciation.chars().any(char::is_control)
                || rule.word.len() + 1 + rule.pronunciation.len() > 512
        })
    {
        return Err("发音词典最多 100 条，每条使用 原词/读法 格式，且不能包含换行".into());
    }
    for (lang, profile) in &s.speech.openai.profiles {
        if !matches!(lang.as_str(), "zh" | "en") {
            return Err("声音配置语言无效".into());
        }
        if !profile.speed.is_finite() || !(0.25..=4.0).contains(&profile.speed) {
            return Err("OpenAI TTS 语速范围为 0.25–4.0".into());
        }
        if profile.voice_id.len() > 128 || profile.voice_id.chars().any(char::is_control) {
            return Err("音色标识无效".into());
        }
    }
    if s.speech.openai.instructions.chars().count() > 500 {
        return Err("语音风格提示最多 500 个字符".into());
    }
    for raw in [
        &s.speech.base_url,
        &s.speech.openai.base_url,
        &s.summary.base_url,
    ] {
        let u = reqwest::Url::parse(raw).map_err(|_| "服务地址不是有效 URL")?;
        if !matches!(u.scheme(), "https" | "http") || u.host_str().is_none() {
            return Err("服务地址须使用 HTTP 或 HTTPS".into());
        }
    }
    if !s.summary.fallback_base_url.trim().is_empty() {
        let u = reqwest::Url::parse(s.summary.fallback_base_url.trim())
            .map_err(|_| "回退模型服务地址不是有效 URL")?;
        if !matches!(u.scheme(), "https" | "http") || u.host_str().is_none() {
            return Err("回退模型服务地址须使用 HTTP 或 HTTPS".into());
        }
    }
    for v in [&s.quiet_start, &s.quiet_end] {
        if chrono::NaiveTime::parse_from_str(v, "%H:%M").is_err() {
            return Err("勿扰时间须使用 HH:MM".into());
        }
    }
    Ok(())
}
pub fn temp_mute_active(s: &Settings, now: i64) -> bool {
    s.muted_until.is_some_and(|until| until > now)
}
pub fn quiet_now(s: &Settings) -> bool {
    if !s.quiet_schedule_enabled || s.quiet_start == s.quiet_end {
        return false;
    }
    let now = chrono::Local::now().format("%H:%M").to_string();
    if s.quiet_start < s.quiet_end {
        now >= s.quiet_start && now < s.quiet_end
    } else {
        now >= s.quiet_start || now < s.quiet_end
    }
}

// Give each mailbox configuration a separate saved read position.
pub fn mail_fingerprint(config: &MailConfig) -> String {
    crate::storage::db::token_hash(
        &serde_json::json!([
            config.host.to_lowercase(),
            config.port,
            config.username,
            config.mailbox
        ])
        .to_string(),
    )
}

// Older clients may still send the retired switches. Keep one authoritative mute bit.
pub fn normalize_mute_patch(mut patch: serde_json::Value) -> serde_json::Value {
    if let Some(object) = patch.as_object_mut() {
        if !object.contains_key("muted")
            && (object.contains_key("paused") || object.contains_key("quiet"))
        {
            let muted = ["paused", "quiet"]
                .iter()
                .any(|key| object.get(*key).and_then(serde_json::Value::as_bool) == Some(true));
            object.insert("muted".into(), serde_json::json!(muted));
        }
        object.insert("paused".into(), serde_json::json!(false));
        object.insert("quiet".into(), serde_json::json!(false));
    }
    patch
}

#[cfg(all(unix, test))]
#[test]
fn process_overrides_ignore_non_unicode_values() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let invalid = OsString::from_vec(vec![0xff]);
    let url = "https://calendar.example.test/temporary.ics";
    let values = filter_process_overrides([
        (OsString::from("ORIS_CALENDAR_ICS_URL"), OsString::from(url)),
        (OsString::from("ORIS_SUMMARY_API_KEY"), invalid.clone()),
        (invalid, OsString::from("ignored")),
    ]);
    assert_eq!(
        values,
        BTreeMap::from([("ORIS_CALENDAR_ICS_URL".into(), url.into())])
    );
}

#[cfg(test)]
mod mute_compatibility_tests {
    use super::*;
    use serde_json::json;
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    #[test]
    fn overridden_fields_never_leak_into_base_settings() {
        let effective = json!({"theme":"dark","speech":{"speed":1.5}});
        let fields: &[(&str, &[&str])] = &[
            ("ORIS_THEME", &["theme"]),
            ("ORIS_SPEED", &["speech", "speed"]),
        ];
        let patch = strip_overrides(
            json!({"theme":"dark","speech":{"speed":1.5,"voice_id":"fixture"}}),
            &effective,
            fields,
        )
        .unwrap();
        assert_eq!(patch, json!({"speech":{"voice_id":"fixture"}}));
        assert!(strip_overrides(json!({"theme":"light"}), &effective, fields).is_err());
    }
    #[test]
    fn retention_accepts_unlimited_and_legacy_days_but_rejects_out_of_range() {
        for days in [0, 1, 3, 7, 14, 30, 180, 42, 365] {
            let settings = Settings {
                retention_days: days,
                ..Settings::default()
            };
            assert!(validate(&settings).is_ok());
        }
        let settings = Settings {
            retention_days: 366,
            ..Settings::default()
        };
        assert!(validate(&settings).is_err());
    }
    #[test]
    fn legacy_mute_and_explicit_resume_share_one_state() {
        assert_eq!(normalize_mute_patch(json!({"quiet":true}))["muted"], true);
        assert_eq!(normalize_mute_patch(json!({"paused":true}))["muted"], true);
        let resumed = normalize_mute_patch(json!({"muted":false,"paused":true,"quiet":true}));
        assert_eq!(resumed, json!({"muted":false,"paused":false,"quiet":false}));
        assert!(normalize_mute_patch(json!({"quiet_schedule_enabled":true}))
            .get("muted")
            .is_none());
    }
}

#[cfg(test)]
mod output_language_tests {
    use super::*;
    #[test]
    fn old_settings_default_to_chinese_and_only_two_languages_round_trip() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.output_language, "zh");
        let old_toml: Settings = toml::from_str("").unwrap();
        assert_eq!(old_toml.output_language, "zh");
        let mut settings = old;
        settings.output_language = "en".into();
        assert!(validate(&settings).is_ok());
        let saved = toml::to_string(&settings).unwrap();
        assert_eq!(
            toml::from_str::<Settings>(&saved).unwrap().output_language,
            "en"
        );
        settings.output_language = "ja".into();
        assert!(validate(&settings).is_err());
    }
}
