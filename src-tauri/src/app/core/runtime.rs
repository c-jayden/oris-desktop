//! Shared runtime state and invalidation rules.
use super::*;

#[derive(Default)]
pub struct CameraState {
    pub observation: Option<(Instant, bool)>,
    pub checking: bool,
    pub automatic: bool,
    pub epoch: u64,
    pub permit: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub auto_allowed: bool,
    pub has_work: bool,
    pub manual_preview_pending: bool,
    pub preview_active: bool,
}

#[derive(Default)]
pub struct RefreshState {
    pub running: bool,
    pub id: String,
    pub completed_at: Option<i64>,
    pub errors: std::collections::HashSet<String>,
    pub started_at: Option<Instant>,
    pub results: HashMap<String, String>,
    pub pending: std::collections::HashSet<String>,
}

// State that lives only while the app runs. Messages themselves are saved in SQLite.
pub struct Runtime {
    pub refresh: RefreshState,
    pub camera: CameraState,
    pub history: crate::app::history::HistoryLock,
    pub stopping: bool,
    pub host_errors: HashMap<String, String>,
    pub muted: bool,
    pub input_generation: u64,
    pub presence_basis: String,
    pub manual_batch: bool,
    pub manual_batch_jobs: std::collections::HashSet<String>,
    pub delivery_available: Option<bool>,
    pub shortcut_error: Option<String>,
    pub presence: Presence,
    // Last camera observation controls the next idle recheck.
    pub identity_checked_at: Option<Instant>,
    pub playback: Playback,
    // A manual approval is valid for this job ID only.
    pub manual_grant: Option<String>,

    pub user_paused: bool,
    pub window_focused: bool,
    // Increase this number to reject results started before a lock or state change.
    pub generation: u64,
    pub away_since: Option<i64>,
    pub welcome_pending: Option<i64>,
    pub speech_part: Option<(String, usize)>,
    pub tts_billing_blocked: Option<(String, String)>,
    pub caption_time_picker: Option<(String, String)>,
    pub caption_job_id: Option<String>,
    pub paused_caption_job_id: Option<String>,
    pub api_running: bool,
    pub api_bound: Option<ServerSettings>,
    pub api_error: Option<String>,
    pub notification_access: Value,
    pub sms_access: Value,
    pub mail: HashMap<String, String>,
}
impl Runtime {
    pub fn clear_manual_grant_for(&mut self, job_id: &str) {
        if self.manual_grant.as_deref() == Some(job_id) {
            self.manual_grant = None;
        }
    }

    pub fn begin_camera(
        &mut self,
        automatic: bool,
    ) -> Result<(u64, Arc<std::sync::atomic::AtomicBool>), String> {
        if self.camera.checking {
            return Err("摄像头正在核验，请稍后".into());
        }
        if automatic
            && (!self.camera.auto_allowed
                || self.camera.preview_active
                || self.camera.manual_preview_pending)
        {
            return Err("自动摄像头检查当前无需运行".into());
        }
        self.camera.epoch = self.camera.epoch.wrapping_add(1);
        let permit = Arc::new(std::sync::atomic::AtomicBool::new(true));
        self.camera.permit = Some(permit.clone());
        self.camera.checking = true;
        self.camera.automatic = automatic;
        Ok((self.camera.epoch, permit))
    }
    pub fn owns_camera(&self, epoch: u64, permit: &Arc<std::sync::atomic::AtomicBool>) -> bool {
        self.camera.epoch == epoch
            && permit.load(Ordering::SeqCst)
            && self
                .camera
                .permit
                .as_ref()
                .is_some_and(|owner| Arc::ptr_eq(owner, permit))
    }
    pub fn cancel_automatic_camera(&mut self) -> bool {
        if !self.camera.checking || !self.camera.automatic {
            return false;
        }
        if let Some(permit) = self.camera.permit.take() {
            permit.store(false, Ordering::SeqCst);
        }
        self.camera.epoch = self.camera.epoch.wrapping_add(1);
        self.camera.checking = false;
        self.camera.automatic = false;
        self.identity_checked_at = None;
        true
    }

    pub fn returned(&mut self, now: i64) {
        self.welcome_pending = self
            .away_since
            .take()
            .filter(|since| now.saturating_sub(*since) > 3_600_000)
            .map(|_| now);
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            refresh: RefreshState::default(),
            camera: CameraState::default(),
            history: crate::app::history::HistoryLock::default(),
            stopping: false,
            host_errors: HashMap::new(),
            muted: false,
            input_generation: 0,
            presence_basis: "unknown".into(),
            manual_batch: false,
            manual_batch_jobs: std::collections::HashSet::new(),
            delivery_available: None,
            shortcut_error: None,
            presence: Presence::default(),
            identity_checked_at: None,
            playback: Playback::default(),
            manual_grant: None,
            user_paused: false,
            window_focused: false,
            generation: 0,
            away_since: None,
            welcome_pending: None,
            speech_part: None,
            tts_billing_blocked: None,
            caption_time_picker: None,
            caption_job_id: None,
            paused_caption_job_id: None,
            api_running: false,
            api_bound: None,
            api_error: None,
            sms_access: json!({"available":false,"status":"unchecked","message":"尚未检查短信读取权限。"}),
            notification_access: json!({"available":false,"status":"unchecked","message":"尚未启用通知采集","apps":[]}),
            mail: HashMap::new(),
        }
    }
}
// Clear all old playback approvals when identity or system state changes.
pub fn invalidate(rt: &mut Runtime, state: &str, reason: &str) {
    if matches!(state, "away" | "locked") {
        rt.welcome_pending = None;
    }
    rt.generation = rt.generation.wrapping_add(1);
    if matches!(state, "away" | "locked") && rt.away_since.is_none() {
        rt.away_since = Some(now_ms());
    }
    rt.presence.state = state.into();
    rt.presence.identity_valid = false;
    rt.presence.identity_expires_at = None;
    rt.presence.reason = reason.into();
    rt.manual_grant = None;
    rt.manual_batch = false;
    rt.manual_batch_jobs.clear();
}
