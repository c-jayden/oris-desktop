// Classify AI failures and compute bounded retry delays; persistence lives in db_summary.
use serde::{Deserialize, Serialize};

pub const MAX_ATTEMPTS: u32 = 3;
pub const ATTEMPT_LEASE_MS: i64 = 90_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SummaryRetry {
    pub attempts: u32,
    pub attempt_id: Option<String>,
    pub started_at: Option<i64>,
    pub failure_kind: Option<String>,
    pub mail_reload_id: Option<String>,
    pub mail_reload_started_at: Option<i64>,
    pub mail_reload_error: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Timeout,
    Connection,
    RateLimited,
    Unavailable,
    Authentication,
    Configuration,
    InvalidResponse,
    Rejected,
}
impl FailureKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::Connection => "connection",
            Self::RateLimited => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::Authentication => "authentication",
            Self::Configuration => "configuration",
            Self::InvalidResponse => "invalid_response",
            Self::Rejected => "rejected",
        }
    }
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::Timeout
                | Self::Connection
                | Self::RateLimited
                | Self::Unavailable
                | Self::InvalidResponse
        )
    }
}
#[derive(Debug, Clone)]
pub struct SummaryFailure {
    pub kind: FailureKind,
    pub message: String,
    pub retry_after_seconds: Option<u64>,
}
impl SummaryFailure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            retry_after_seconds: None,
        }
    }
    pub fn timeout() -> Self {
        Self::new(FailureKind::Timeout, "Provider request timed out")
    }
}
impl From<String> for SummaryFailure {
    fn from(message: String) -> Self {
        let text = message.to_ascii_lowercase();
        let kind = if text.contains("model is required")
            || text.contains("key is not configured")
            || text.contains("provider url")
            || text.contains("配置")
            || text.contains("密钥")
        {
            FailureKind::Configuration
        } else {
            FailureKind::InvalidResponse
        };
        Self::new(kind, message)
    }
}
impl From<&str> for SummaryFailure {
    fn from(value: &str) -> Self {
        value.to_owned().into()
    }
}

pub fn retry_delay_ms(attempts: u32, failure: &SummaryFailure) -> Option<i64> {
    if !failure.kind.retryable() || attempts >= MAX_ATTEMPTS {
        return None;
    }
    let base = if attempts <= 1 { 30_000 } else { 120_000 };
    Some(base.max(failure.retry_after_seconds.unwrap_or(0).min(300) as i64 * 1000))
}
#[derive(Debug, Clone)]
pub struct SummaryAttempt {
    pub job_id: String,
    pub event_ids: Vec<String>,
    pub token: String,
    pub number: u32,
}

#[derive(Debug, Clone)]
pub struct MailRecoveryClaim {
    pub job_id: String,
    pub event_id: String,
    pub token: String,
    pub event_ids: Vec<String>,
    pub mail_key: String,
    pub text_snapshot: String,
}
