//! Notification speech policy uses local metadata, never model-generated redaction.
use super::model::{EventRecord, Source};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NotificationOptions {
    pub summary_enabled: bool,
    pub sender_only: bool,
    pub debounce_enabled: bool,
    pub debounce_seconds: u64,
    #[serde(default)]
    pub include_keywords: Vec<String>,
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
    #[serde(default)]
    pub urgent_keywords: Vec<String>,
    #[serde(default)]
    pub vip_senders: Vec<String>,
    #[serde(default)]
    pub muted_senders: Vec<String>,
    #[serde(default)]
    pub vip_bypass_quiet: bool,
}
impl NotificationOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=60).contains(&self.debounce_seconds) {
            return Err("合并等待时长须为1至60秒".into());
        }
        for list in [
            &self.include_keywords,
            &self.exclude_keywords,
            &self.urgent_keywords,
            &self.vip_senders,
            &self.muted_senders,
        ] {
            if list.len() > 50 || list.iter().any(|word| word.len() > 200) {
                return Err("每组过滤关键词最多 50 项，每项不超过 200 字符".into());
            }
        }
        Ok(())
    }
    pub fn apply(&self, source: &mut Source) {
        let clean = |items: &[String]| -> Vec<String> {
            items
                .iter()
                .map(|word| word.trim())
                .filter(|word| !word.is_empty())
                .take(50)
                .map(str::to_owned)
                .collect()
        };
        source.summary_enabled = self.summary_enabled;
        source.config["sender_only"] = self.sender_only.into();
        source.config["debounce_enabled"] = self.debounce_enabled.into();
        source.config["debounce_seconds"] = self.debounce_seconds.into();
        source.config["include_keywords"] = serde_json::json!(clean(&self.include_keywords));
        source.config["exclude_keywords"] = serde_json::json!(clean(&self.exclude_keywords));
        source.config["urgent_keywords"] = serde_json::json!(clean(&self.urgent_keywords));
        source.config["vip_senders"] = serde_json::json!(clean(&self.vip_senders));
        source.config["muted_senders"] = serde_json::json!(clean(&self.muted_senders));
        source.config["vip_bypass_quiet"] = self.vip_bypass_quiet.into();
    }
}

pub fn validate_config(source: &Source) -> Result<(), String> {
    if source.kind != "notification" {
        return Ok(());
    }
    for field in ["sender_only", "debounce_enabled", "vip_bypass_quiet"] {
        if source
            .config
            .get(field)
            .is_some_and(|value| !value.is_boolean())
        {
            return Err("通知播报选项须为开关值".into());
        }
    }
    if source.config.get("debounce_seconds").is_some_and(|value| {
        value
            .as_u64()
            .is_none_or(|seconds| !(1..=60).contains(&seconds))
    }) {
        return Err("合并等待时长须为1至60秒".into());
    }
    Ok(())
}

pub fn sender_only(source: &Source) -> bool {
    source.kind == "notification" && source.config["sender_only"].as_bool() == Some(true)
}
pub fn debounce_seconds(source: &Source) -> u64 {
    if source.config["debounce_enabled"].as_bool() == Some(false) {
        0
    } else {
        source.config["debounce_seconds"]
            .as_u64()
            .unwrap_or(30)
            .clamp(1, 60)
    }
}
pub fn policy_changed(old: &Source, new: &Source) -> bool {
    old.summary_enabled != new.summary_enabled
        || sender_only(old) != sender_only(new)
        || old.name != new.name
        || old.config["bundle_id"] != new.config["bundle_id"]
}

// A generic notification title may be a document subject or a body preview.
// Only known chat adapters use it as contact/conversation metadata.
pub fn sender<'a>(source: &Source, title: &'a str) -> Option<&'a str> {
    let bundle = source.config["bundle_id"].as_str().unwrap_or("");
    let title = title.trim();
    (bundle.eq_ignore_ascii_case("com.tencent.xinWeChat")
        && !title.is_empty()
        && title.chars().count() <= 80
        && !title.chars().any(char::is_control)
        && !["微信", "WeChat", "新消息", "通知"]
            .iter()
            .any(|label| title.eq_ignore_ascii_case(label)))
    .then_some(title)
}

pub fn conversation_key(source: &Source, title: &str, explicit_sender: Option<&str>) -> String {
    let name = explicit_sender
        .map(str::trim)
        .filter(|name| {
            !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control)
        })
        .or_else(|| sender(source, title));
    name.map(|name| serde_json::json!(["notification_sender", name]).to_string())
        .unwrap_or_default()
}

pub fn event_sender(source: &Source, event: &EventRecord) -> Option<String> {
    if let Ok((kind, name)) = serde_json::from_str::<(String, String)>(&event.conversation_id) {
        if kind == "notification_sender"
            && !name.is_empty()
            && name.chars().count() <= 80
            && !name.chars().any(char::is_control)
        {
            return Some(name);
        }
    }
    sender(source, &event.title).map(str::to_owned)
}

pub fn announcement(source: &Source, events: &[EventRecord], language: &str) -> String {
    let mut senders = Vec::new();
    for event in events {
        if let Some(name) = event_sender(source, event) {
            if !senders.contains(&name) {
                senders.push(name);
            }
        }
    }
    if language == "en" {
        if senders.is_empty() {
            format!(
                "{} received {} new notification(s).",
                source.name,
                events.len()
            )
        } else {
            format!(
                "{} received {} new message(s) from {}.",
                source.name,
                events.len(),
                senders.join(", ")
            )
        }
    } else if senders.is_empty() {
        format!("{}收到{}条新消息。", source.name, events.len())
    } else {
        format!(
            "{}收到来自{}的{}条新消息。",
            source.name,
            senders.join("、"),
            events.len()
        )
    }
}
