//! Message sources, events, queued speech jobs, mail configs, and automation records.
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    pub content: crate::domain::content::ContentState,
    #[serde(default)]
    pub speech: crate::domain::content::SpeechProgress,
    #[serde(default)]
    pub summary_retry: crate::domain::summary_retry::SummaryRetry,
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
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auth_mode: String,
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
            auth_mode: String::new(),
        }
    }
}
impl MailConfig {
    pub fn is_xoauth2(&self) -> bool {
        self.auth_mode.eq_ignore_ascii_case("xoauth2")
    }

    pub fn mailboxes(&self) -> Vec<String> {
        let mut folders = Vec::new();
        for part in self.mailbox.split([',', '，', '\n']) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !folders.iter().any(|existing| existing == trimmed) {
                folders.push(trimmed.to_owned());
            }
            if folders.len() >= 10 {
                break;
            }
        }
        folders
    }

    pub fn primary_mailbox(&self) -> String {
        self.mailboxes()
            .into_iter()
            .next()
            .unwrap_or_else(|| "INBOX".into())
    }

    pub fn for_mailbox(&self, folder: &str) -> Self {
        let mut copy = self.clone();
        copy.mailbox = folder.to_owned();
        copy
    }

    pub fn same_mailbox(a: &str, b: &str) -> bool {
        let (a, b) = (a.trim(), b.trim());
        a == b || (a.eq_ignore_ascii_case("INBOX") && b.eq_ignore_ascii_case("INBOX"))
    }

    pub fn contains_folder_config(&self, folder_cfg: &MailConfig) -> bool {
        self.host.eq_ignore_ascii_case(&folder_cfg.host)
            && self.port == folder_cfg.port
            && self.username == folder_cfg.username
            && self.is_xoauth2() == folder_cfg.is_xoauth2()
            && self
                .mailboxes()
                .iter()
                .any(|folder| Self::same_mailbox(folder, &folder_cfg.mailbox))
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
