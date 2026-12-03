//! Live user presence, device/calendar permission state, and active playback status.
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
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
    #[serde(default)]
    pub output_speaker_unknown: bool,
    #[serde(default = "default_true")]
    pub output_device_available: bool,
    #[serde(default)]
    pub focus_active: bool,
    #[serde(default)]
    pub focus_status: String,
    #[serde(default)]
    pub calendar_busy: bool,
    #[serde(default)]
    pub calendar_status: String,
    #[serde(default)]
    pub next_meeting_title: Option<String>,
    #[serde(default)]
    pub next_meeting_start_ms: Option<i64>,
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
            output_speaker_unknown: false,
            output_device_available: true,
            focus_active: false,
            focus_status: "unsupported".into(),
            calendar_busy: false,
            calendar_status: "disabled".into(),
            next_meeting_title: None,
            next_meeting_start_ms: None,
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
