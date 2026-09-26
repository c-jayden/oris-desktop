// Load app settings, apply environment values, and check allowed ranges.
use crate::domain::model::*;
use std::path::{Path, PathBuf};

// Find the optional .env file without copying it into the packaged app.
pub fn load_environment() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(path) = std::env::var("ORIS_ENV_FILE") {
        candidates.push(PathBuf::from(path));
    }
    if let Ok(path) = std::env::current_dir() {
        candidates.push(path.join(".env"));
    }
    #[cfg(target_os = "macos")]
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(Path::new(&home).join("Library/Application Support/com.jaydenh.oris/.env"));
    }
    #[cfg(target_os = "windows")]
    if let Ok(app_data) = std::env::var("APPDATA") {
        candidates.push(Path::new(&app_data).join("com.jaydenh.oris/.env"));
    }
    #[cfg(debug_assertions)]
    candidates.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.env"));
    for path in candidates {
        if path.is_file() {
            match dotenvy::from_path(&path) {
                Ok(()) => return Some(path),
                Err(_) => {
                    eprintln!("ORIS .env could not be parsed; check its syntax. Secret values are not logged.");
                    return None;
                }
            }
        }
    }
    None
}
fn value(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}
// Environment values override saved settings when the app starts.
pub fn apply_environment(s: &mut Settings) {
    if let Some(v) = value("ORIS_MINIMAX_BASE_URL") {
        s.speech.base_url = v;
    }
    if let Some(v) = value("ORIS_MINIMAX_MODEL") {
        s.speech.model = v;
    }
    if let Some(v) = value("ORIS_MINIMAX_VOICE_ID") {
        s.speech.voice_id = v;
    }
    if let Some(v) = value("ORIS_MINIMAX_SPEED").and_then(|v| v.parse().ok()) {
        s.speech.speed = v;
    }
    if let Some(v) = value("ORIS_MINIMAX_PITCH").and_then(|v| v.parse().ok()) {
        s.speech.pitch = v;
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
// Reject invalid settings before they can change runtime behavior.
pub fn validate(s: &Settings) -> Result<(), String> {
    if s.salutation.chars().count() > 40 || s.salutation.chars().any(char::is_control) {
        return Err("称呼最多 40 个字符，不能包含换行或控制字符".into());
    }
    if !matches!(s.server.host.as_str(), "127.0.0.1" | "0.0.0.0") || s.server.port == 0 {
        return Err("接口地址必须为 127.0.0.1 或 0.0.0.0，端口须大于零".into());
    }
    if !s.speech.speed.is_finite()
        || !(0.5..=2.0).contains(&s.speech.speed)
        || !(-12..=12).contains(&s.speech.pitch)
        || !s.speech.volume.is_finite()
        || !(0.0..=1.0).contains(&s.speech.volume)
    {
        return Err("语速范围为 0.5–2，声调 −12–12，音量 0–1".into());
    }
    if !(1..=365).contains(&s.retention_days)
        || s.merge_window_seconds > 60
        || !(15..=3600).contains(&s.idle_seconds)
    {
        return Err("保留天数或检测时间超出允许范围".into());
    }
    if s.shortcuts.check_and_speak.is_some()
        && s.shortcuts.check_and_speak == s.shortcuts.toggle_mute
    {
        return Err("两个全局热键不能使用同一个组合键".into());
    }
    if s.camera_device_id.is_empty()
        || s.camera_device_id.len() > 512
        || s.camera_device_id.chars().any(char::is_control)
    {
        return Err("摄像头设备标识无效".into());
    }
    let tones = &s.speech.pronunciation_dict.tone;
    if tones.len() > 100
        || tones.iter().any(|entry| {
            entry.len() > 512
                || entry.chars().any(char::is_control)
                || entry
                    .split_once('/')
                    .is_none_or(|(from, to)| from.trim().is_empty() || to.trim().is_empty())
        })
    {
        return Err("发音词典最多 100 条，每条使用 原词/读法 格式，且不能包含换行".into());
    }
    for raw in [&s.speech.base_url, &s.summary.base_url] {
        let u = reqwest::Url::parse(raw).map_err(|_| "服务地址不是有效 URL")?;
        if !matches!(u.scheme(), "https" | "http") || u.host_str().is_none() {
            return Err("服务地址须使用 HTTP 或 HTTPS".into());
        }
    }
    for v in [&s.quiet_start, &s.quiet_end] {
        if chrono::NaiveTime::parse_from_str(v, "%H:%M").is_err() {
            return Err("勿扰时间须使用 HH:MM".into());
        }
    }
    Ok(())
}
pub fn quiet_now(s: &Settings) -> bool {
    if s.quiet {
        return true;
    }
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
