// Shared app actions. Both the window and HTTP API use this same state and queue.
use crate::{
    domain::model::*,
    integrations::{automation, mail, services},
    platform::{native, speech},
    storage::{
        config,
        db::{new_token, token_hash, Database},
        secrets,
    },
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, OnceLock, Weak},
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};
use tokio::sync::{Mutex, Notify, RwLock, Semaphore};

static SYSTEM_CORE: OnceLock<Weak<Core>> = OnceLock::new();
pub fn register_system_callback(core: &Arc<Core>) {
    let _ = SYSTEM_CORE.set(Arc::downgrade(core));
    native::set_block_callback(system_blocked);
    native::set_activity_callback(system_interaction);
}
extern "C" fn system_interaction() {
    if let Some(core) = SYSTEM_CORE.get().and_then(Weak::upgrade) {
        core.request_interaction_verification();
    }
}
extern "C" fn system_blocked() {
    if let Some(core) = SYSTEM_CORE.get().and_then(Weak::upgrade) {
        core.player.stop_now();
        tauri::async_runtime::spawn(async move {
            {
                let mut rt = core.runtime.lock().await;
                rt.presence.locked = true;
                invalidate(&mut rt, "locked", "电脑已锁屏或休眠");
            }
            let _ = core.requeue_active("锁屏或休眠中断，恢复后从头播报").await;
        });
    }
}

// State that lives only while the app runs. Messages themselves are saved in SQLite.
pub struct Runtime {
    pub presence: Presence,
    // All required system permission checks passed on this run.
    pub permissions_ready: bool,
    // Use a steady clock for expiry, so changing the system clock cannot extend identity.
    pub identity_deadline: Option<Instant>,
    // Include manual and private checks when deciding if another camera check is needed.
    pub identity_checked_at: Option<Instant>,
    pub interaction_checked_at: Option<Instant>,
    pub playback: Playback,
    // A manual approval is valid for this job ID only.
    pub manual_grant: Option<String>,
    // Save both the private job ID and the time of its fresh identity check.
    pub private_grant: Option<(String, Instant)>,
    pub user_paused: bool,
    pub camera_checking: bool,
    pub camera_preview_active: bool,
    // Increase this number to reject results started before a lock or state change.
    pub generation: u64,
    pub away_since: Option<i64>,
    pub api_running: bool,
    pub api_error: Option<String>,
    pub notification_access: Value,
    pub mail: HashMap<String, String>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            presence: Presence::default(),
            permissions_ready: false,
            identity_deadline: None,
            identity_checked_at: None,
            interaction_checked_at: None,
            playback: Playback::default(),
            manual_grant: None,
            private_grant: None,
            user_paused: false,
            camera_checking: false,
            camera_preview_active: false,
            generation: 0,
            away_since: None,
            api_running: false,
            api_error: None,
            notification_access: json!({"available":false,"status":"unchecked","message":"尚未启用通知采集","apps":[]}),
            mail: HashMap::new(),
        }
    }
}
// The app service shared by UI commands, HTTP requests, and background workers.
pub struct Core {
    pub db: Database,
    pub settings: RwLock<Settings>,
    pub runtime: Mutex<Runtime>,
    pub player: speech::AudioPlayer,
    pub app: tauri::AppHandle,
    pub resources: PathBuf,
    pub env_path: Option<PathBuf>,
    pub script_slots: Arc<Semaphore>,
    pub tray_changed: Notify,
}
impl Core {
    // Open saved data, recover unfinished jobs, and create shared services.
    pub async fn new(
        app: tauri::AppHandle,
        env_path: Option<PathBuf>,
    ) -> Result<Arc<Self>, String> {
        let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
        let db = Database::open(&data_dir.join("oris.sqlite"))?;
        db.recover().await?;
        let mut settings = db.settings().await?;
        config::apply_environment(&mut settings);
        config::validate(&settings)?;
        let resources = app.path().resource_dir().map_err(|e| e.to_string())?;
        let core = Arc::new(Self {
            db,
            settings: RwLock::new(settings),
            runtime: Mutex::new(Runtime::default()),
            player: speech::AudioPlayer::new()?,
            app,
            resources,
            env_path,
            script_slots: Arc::new(Semaphore::new(2)),
            tray_changed: Notify::new(),
        });
        core.bootstrap_sources().await?;
        crate::integrations::codex_hook::bootstrap(&core).await?;
        Ok(core)
    }
    // Tell React to fetch a fresh snapshot after app state changes.
    pub fn changed(&self) {
        self.tray_changed.notify_one();
        let _ = self.app.emit("oris:changed", ());
    }
    // Create built-in sources and apply optional source settings from .env.
    async fn bootstrap_sources(&self) -> Result<(), String> {
        if self.db.source("local-ui").await.is_err() {
            self.db
                .save_source(
                    &Source {
                        id: "local-ui".into(),
                        name: "手动播报".into(),
                        kind: "local".into(),
                        enabled: true,
                        sensitivity: "private".into(),
                        summary_enabled: false,
                        token_hint: None,
                        config: json!({}),
                        created_at: now_ms(),
                    },
                    None,
                )
                .await?;
        }
        if let Ok(token) = std::env::var("ORIS_LOCAL_API_TOKEN") {
            if !token.is_empty() {
                if token.len() < 32 {
                    return Err("ORIS_LOCAL_API_TOKEN 至少需要 32 个字符".into());
                }
                let mut s = self.db.source("env-client").await.unwrap_or(Source {
                    id: "env-client".into(),
                    name: "外部应用（.env）".into(),
                    kind: "webhook".into(),
                    enabled: true,
                    sensitivity: "private".into(),
                    summary_enabled: false,
                    token_hint: None,
                    config: json!({}),
                    created_at: now_ms(),
                });
                s.token_hint = Some(
                    token
                        .chars()
                        .rev()
                        .take(4)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect(),
                );
                self.db.save_source(&s, Some(&token)).await?;
            }
        }
        if let Ok(host) = std::env::var("ORIS_IMAP_HOST") {
            if !host.is_empty() {
                let username = std::env::var("ORIS_IMAP_USERNAME").unwrap_or_default();
                let conf = MailConfig {
                    id: "mail-env".into(),
                    host,
                    port: std::env::var("ORIS_IMAP_PORT")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(993),
                    username,
                    mailbox: std::env::var("ORIS_IMAP_MAILBOX").unwrap_or("INBOX".into()),
                    secret_env: "ORIS_IMAP_PASSWORD".into(),
                };
                let s = Source {
                    id: "mail-env".into(),
                    name: "邮箱（.env）".into(),
                    kind: "mail".into(),
                    enabled: matches!(
                        std::env::var("ORIS_IMAP_ENABLED").as_deref(),
                        Ok("true") | Ok("1")
                    ),
                    sensitivity: "private".into(),
                    summary_enabled: matches!(
                        std::env::var("ORIS_IMAP_SUMMARY").as_deref(),
                        Ok("true") | Ok("1")
                    ),
                    token_hint: None,
                    config: serde_json::to_value(conf).map_err(|e| e.to_string())?,
                    created_at: now_ms(),
                };
                self.db.save_source(&s, None).await?;
            }
        }
        Ok(())
    }
    // Collect the data the UI needs without exposing secret values.
    pub async fn snapshot(&self) -> Result<Value, String> {
        let settings = self.settings.read().await.clone();
        let rt = self.runtime.lock().await;
        let presence = rt.presence.clone();
        let playback = rt.playback.clone();
        let diagnostics = json!({"api_running":rt.api_running,"api_error":rt.api_error,"notification_access":rt.notification_access,"mail":rt.mail,"env_loaded":self.env_path.is_some(),"env_path":self.env_path.as_ref().map(|p|p.display().to_string())});
        drop(rt);
        let mut sources = self.db.sources().await?;
        for s in &mut sources {
            if s.kind == "mail" {
                let conf: MailConfig = serde_json::from_value(s.config.clone()).unwrap_or_default();
                let configured = (!conf.secret_env.is_empty()
                    && secrets::environment_secret(&conf.secret_env).is_some())
                    || secrets::get_secret(&format!("mail:{}", s.id))
                        .ok()
                        .flatten()
                        .is_some();
                s.config["password_configured"] = json!(configured);
                s.config["credential_unavailable"] =
                    json!(!configured && secrets::get_secret(&format!("mail:{}", s.id)).is_err());
            }
        }
        let voice_signature = voice_test_signature(&settings);
        let voice_tested = self
            .db
            .meta("voice_test_signature")
            .await?
            .is_some_and(|saved| !saved.is_empty() && saved == voice_signature);
        let mut mail_tested = serde_json::Map::new();
        for source in sources.iter().filter(|s| s.kind == "mail") {
            let saved = self.db.meta(&format!("mail_test:{}", source.id)).await?;
            mail_tested.insert(
                source.id.clone(),
                json!(saved.is_some_and(|v| !v.is_empty() && v == mail_test_signature(source))),
            );
        }
        let onboarding = json!({"voice_tested": voice_tested, "mail_tested": mail_tested,
            "sample_job_id": self.db.meta("sample_job_id").await?,
            "sample_completed": self.db.meta("sample_completed").await?.as_deref() == Some("true")});
        let minimax = secrets::get_secret("minimax").ok().flatten().is_some();
        let summary = secrets::get_secret("summary").ok().flatten().is_some();
        Ok(
            json!({"onboarding":onboarding,"settings":settings.api_value(),"secret_status":{"minimax":minimax,"summary":summary},"secret_origins":{"minimax":secrets::get_secret_origin("minimax"),"summary":secrets::get_secret_origin("summary")},"presence":presence,"playback":playback,"diagnostics":diagnostics,"sources":sources,"jobs":self.db.jobs().await?,"events":self.db.events().await?,"automations":self.db.automations().await?,"automation_runs":self.db.runs().await?}),
        )
    }
    // Check a settings change before saving it. Some changes also clear identity approval.
    pub async fn update_settings(&self, patch: Value) -> Result<Settings, String> {
        let mut guard = self.settings.write().await;
        let old = guard.clone();
        let mut value = serde_json::to_value(&*guard).map_err(|e| e.to_string())?;
        deep_merge(&mut value, patch);
        let new: Settings = serde_json::from_value(value).map_err(|e| e.to_string())?;
        config::validate(&new)?;
        if new.autostart != old.autostart {
            use tauri_plugin_autostart::ManagerExt;
            let launcher = self.app.autolaunch();
            if new.autostart {
                launcher.enable()
            } else {
                launcher.disable()
            }
            .map_err(|e| e.to_string())?;
        }
        #[cfg(target_os = "macos")]
        if new.show_in_dock != old.show_in_dock {
            self.app
                .set_dock_visibility(new.show_in_dock)
                .map_err(|e| e.to_string())?;
        }
        if let Err(error) = self.db.save_settings(&new).await {
            #[cfg(target_os = "macos")]
            if new.show_in_dock != old.show_in_dock {
                let _ = self.app.set_dock_visibility(old.show_in_dock);
            }
            return Err(error);
        }
        *guard = new.clone();
        drop(guard);
        if (!old.paused && new.paused)
            || (!old.quiet && new.quiet)
            || old.presence_enabled != new.presence_enabled
            || old.quiet_schedule_enabled != new.quiet_schedule_enabled
            || old.quiet_start != new.quiet_start
            || old.quiet_end != new.quiet_end
            || old.identity_ttl_seconds != new.identity_ttl_seconds
            || old.camera_device_id != new.camera_device_id
            || (!old.pause_during_meetings && new.pause_during_meetings)
        {
            self.player.stop_now();
            self.requeue_active("播报规则已改变，等待条件满足").await?;
        }
        if old.presence_enabled != new.presence_enabled
            || old.identity_ttl_seconds != new.identity_ttl_seconds
            || old.camera_device_id != new.camera_device_id
        {
            let mut rt = self.runtime.lock().await;
            invalidate(&mut rt, "unknown", "在场检测设置已更改");
        }
        if old.camera_device_id != new.camera_device_id {
            crate::platform::camera::stop_preview(None)?;
        }
        self.changed();
        Ok(new)
    }
    pub async fn create_source(&self, name: String, kind: String) -> Result<Value, String> {
        if !matches!(kind.as_str(), "mail" | "webhook" | "notification") || name.trim().is_empty() {
            return Err("请选择来源类型并填写名称".into());
        }
        let id = uuid::Uuid::new_v4().to_string();
        let token = if kind == "webhook" {
            Some(new_token())
        } else {
            None
        };
        let config = if kind == "mail" {
            serde_json::to_value(MailConfig {
                id: id.clone(),
                secret_env: String::new(),
                ..Default::default()
            })
            .map_err(|e| e.to_string())?
        } else {
            json!({})
        };
        let source = Source {
            id,
            name,
            kind,
            enabled: false,
            sensitivity: "private".into(),
            summary_enabled: false,
            token_hint: token.as_ref().map(|v| v[v.len() - 4..].to_string()),
            config,
            created_at: now_ms(),
        };
        self.db.save_source(&source, token.as_deref()).await?;
        self.changed();
        Ok(json!({"source":source,"token":token}))
    }
    // Save source rules and stop old playback if those rules now block it.
    pub async fn save_source(&self, mut s: Source) -> Result<Source, String> {
        let old = self.db.source(&s.id).await?;
        if s.id == "local-ui" || !s.config.is_object() {
            return Err("此来源不可编辑或配置格式无效".into());
        }
        if s.name.trim().is_empty() || !matches!(s.sensitivity.as_str(), "normal" | "private") {
            return Err("来源名称或隐私级别无效".into());
        }
        s.kind = old.kind;
        s.created_at = old.created_at;
        s.token_hint = old.token_hint;
        let keyword_config = ["include_keywords", "exclude_keywords", "urgent_keywords"]
            .into_iter()
            .map(|key| {
                let values = s
                    .config
                    .get(key)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                (
                    key,
                    Value::Array(
                        values
                            .into_iter()
                            .filter(|v| v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 200))
                            .take(50)
                            .collect(),
                    ),
                )
            })
            .collect::<Vec<_>>();
        if s.kind == "notification" && s.enabled {
            let bundle = s
                .config
                .get("bundle_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            if bundle.trim().is_empty() {
                return Err("请选择要接收通知的应用".into());
            }
            if self.db.sources().await?.iter().any(|other| {
                other.id != s.id
                    && other.kind == "notification"
                    && other.config.get("bundle_id").and_then(Value::as_str) == Some(bundle)
            }) {
                return Err("这个应用已经添加，请编辑已有的通知来源".into());
            }
        }
        if s.kind == "mail" {
            let mut config: MailConfig =
                serde_json::from_value(s.config.clone()).map_err(|e| e.to_string())?;
            config.id = s.id.clone();
            if s.enabled
                && (config.host.trim().is_empty()
                    || config.username.trim().is_empty()
                    || config.port == 0)
            {
                return Err("请填写 IMAP 服务器、用户名和端口".into());
            }
            s.config = serde_json::to_value(config).map_err(|e| e.to_string())?;
        }
        for (key, value) in keyword_config {
            s.config[key] = value;
        }
        // Playback commits, grant changes and source policy changes share this
        // lock. A late prepared buffer cannot start between save and revocation.
        let mut rt = self.runtime.lock().await;
        self.db.save_source(&s, None).await?;
        if (old.enabled && !s.enabled)
            || (old.sensitivity != "private" && s.sensitivity == "private")
        {
            self.revoke_source_locked(&mut rt, &s.id).await?;
        }
        drop(rt);
        self.changed();
        Ok(s)
    }
    // Replace a source token. The previous token will no longer work.
    pub async fn rotate_token(&self, id: &str) -> Result<Value, String> {
        let mut s = self.db.source(id).await?;
        if s.kind != "webhook" {
            return Err("只有接口来源使用令牌".into());
        }
        let token = new_token();
        s.token_hint = Some(token[token.len() - 4..].into());
        self.db.save_source(&s, Some(&token)).await?;
        self.changed();
        Ok(json!({"token":token}))
    }
    pub async fn revoke_source_output(&self, source_id: &str) -> Result<(), String> {
        let mut rt = self.runtime.lock().await;
        self.revoke_source_locked(&mut rt, source_id).await
    }
    async fn revoke_source_locked(&self, rt: &mut Runtime, source_id: &str) -> Result<(), String> {
        if let Some(id) = rt.manual_grant.clone() {
            if self
                .db
                .job(&id)
                .await
                .is_ok_and(|j| j.source_id == source_id)
            {
                rt.manual_grant = None;
                rt.private_grant = None;
            }
        }
        if let Some(id) = rt.playback.job_id.clone() {
            if self
                .db
                .job(&id)
                .await
                .is_ok_and(|j| j.source_id == source_id)
            {
                self.player.stop_now();
                rt.playback = Playback::default();
                rt.manual_grant = None;
                rt.private_grant = None;
                rt.user_paused = false;
                self.db
                    .edit_job(&id, |j| {
                        if !j.terminal() && !j.handled {
                            j.status = "queued".into();
                            j.wait_reason = Some("来源规则已改变，等待重新核验".into());
                            j.ready_at = now_ms();
                        }
                        Ok(())
                    })
                    .await?;
            }
        }
        Ok(())
    }
    // Accept a message through the shared database path, then notify configured actions.
    pub async fn ingest(
        self: &Arc<Self>,
        source: Source,
        input: Incoming,
        kind: &str,
        key: Option<String>,
    ) -> Result<Job, String> {
        if !self.runtime.lock().await.permissions_ready {
            return Err("请先完成首次权限授权".into());
        }
        if !source.enabled {
            return Err("来源已停用".into());
        }
        let merge = self.settings.read().await.merge_window_seconds;
        let (j, new) = self
            .db
            .ingest(source, input, kind.into(), key, merge)
            .await?;
        if new && j.status != "skipped" {
            self.changed();
            self.fire(
                "message.received",
                Some(j.source_id.clone()),
                json!({"job_id":j.id,"title":j.title,"text":j.original_text}),
            );
        }
        Ok(j)
    }
    pub async fn submit_speech(self: &Arc<Self>, text: String) -> Result<Job, String> {
        let s = self.db.source("local-ui").await?;
        self.ingest(
            s,
            Incoming {
                text,
                ..Default::default()
            },
            "speak",
            None,
        )
        .await
    }
    // Foreground/menu events share this path. One click can emit several OS events.
    pub fn request_interaction_verification(self: &Arc<Self>) {
        let core = self.clone();
        tauri::async_runtime::spawn(async move {
            let settings = core.settings.read().await.clone();
            let mut rt = core.runtime.lock().await;
            let now = Instant::now();
            if !interaction_check_due(&settings, &rt, now) {
                return;
            }
            rt.interaction_checked_at = Some(now);
            drop(rt);
            let _ = core.verify("verify").await;
        });
    }
    // Run camera work off the async thread, then update the short-lived identity approval.
    pub async fn verify(self: &Arc<Self>, action: &str) -> Result<Value, String> {
        // Remember this state version. A later lock or settings change makes the result too old to use.
        let generation = {
            let mut rt = self.runtime.lock().await;
            if !rt.permissions_ready {
                return Err("请先完成首次权限授权".into());
            }
            if rt.camera_checking {
                return Err("摄像头正在核验，请稍后".into());
            }
            rt.camera_checking = true;
            rt.presence.reason = "正在核验本人身份".into();
            rt.generation
        };
        self.changed();
        let device_id = self.settings.read().await.camera_device_id.clone();
        let resources = self.resources.clone();
        let action = action.to_string();
        let started = Instant::now();
        let result = tokio::task::spawn_blocking(move || {
            native::verify_identity(&action, &resources, &device_id)
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        let ttl = self.settings.read().await.identity_ttl_seconds;
        let mut rt = self.runtime.lock().await;
        rt.camera_checking = false;
        rt.identity_checked_at = Some(Instant::now());
        rt.presence.last_verification_ms = Some(started.elapsed().as_millis() as u64);
        let away_since = rt.away_since;
        let mut returned = false;
        match &result {
            Ok(face) => {
                rt.presence.last_verification_ms = Some(face.elapsed_ms);
                rt.presence.enrolled = face.enrolled;
                rt.presence.identity_samples = face.profile_count;
                if generation != rt.generation || rt.presence.locked {
                    rt.presence.reason = "系统状态已改变，请重新核验".into();
                } else if matches!(face.outcome.as_str(), "owner" | "enrolled" | "updated") {
                    rt.presence.state = "present".into();
                    rt.presence.identity_valid = true;
                    rt.presence.last_verified_at = Some(now_ms());
                    rt.presence.identity_expires_at = Some(now_ms() + ttl as i64 * 1000);
                    rt.identity_deadline = Some(Instant::now() + Duration::from_secs(ttl));
                    rt.presence.reason = face.detail.clone();
                    returned = away_since.is_some();
                    rt.away_since = None;
                } else {
                    let state = if face.outcome == "absent" {
                        "away"
                    } else {
                        "unknown"
                    };
                    invalidate(&mut rt, state, &face.detail);
                }
            }
            Err(e) => invalidate(&mut rt, "unknown", e),
        }
        let must_stop = !rt.presence.identity_valid && rt.playback.job_id.is_some();
        drop(rt);
        if must_stop {
            self.player.stop_now();
            self.requeue_active("在场或身份改变，等待重新核验").await?;
        }
        self.changed();
        if returned {
            self.fire(
                "presence.returned",
                None,
                json!({"at":now_ms(),"away_since":away_since}),
            );
        }
        result.map(|v| serde_json::to_value(v).unwrap_or(Value::Null))
    }
    // Handle user actions such as play, skip, retry, and mark as handled.
    pub async fn job_action(
        self: &Arc<Self>,
        id: String,
        action: String,
        confirm_private: bool,
    ) -> Result<(), String> {
        let j = self.db.job(&id).await?;
        match action.as_str() {
            "handled" | "unhandled" => {
                if action == "handled" {
                    self.stop_if_active(&id).await?;
                }
                self.db.mark_handled(&id, action == "handled").await?;
            }
            "cancel" | "skip" => {
                self.stop_if_active(&id).await?;
                let status = if action == "skip" {
                    "skipped"
                } else {
                    "cancelled"
                }
                .to_string();
                self.db
                    .edit_job(&id, move |j| {
                        j.status = status;
                        j.wait_reason = None;
                        Ok(())
                    })
                    .await?;
            }
            "pause" => {
                self.player_action("pause").await?;
            }
            "play" | "replay" => {
                let locked = native::snapshot()
                    .get("locked")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                if locked {
                    return Err("请先解锁电脑".into());
                }
                if j.sensitivity == "private" && !confirm_private {
                    return Err("PRIVATE_CONFIRMATION_REQUIRED".into());
                }
                if j.handled && action == "play" {
                    return Err("事项已处理，请使用重播".into());
                }
                if action == "replay" {
                    let rt = self.runtime.lock().await;
                    if rt.playback.job_id.is_some() {
                        return Err("请先结束当前播放再重播".into());
                    }
                    drop(rt);
                    let source = self.db.source("local-ui").await?;
                    let replay = self
                        .ingest(
                            source,
                            Incoming {
                                text: if j.text.is_empty() {
                                    j.original_text.clone()
                                } else {
                                    j.text.clone()
                                },
                                title: replay_title(&j.title),
                                ..Default::default()
                            },
                            "speak",
                            None,
                        )
                        .await?;
                    let mut rt = self.runtime.lock().await;
                    if native::snapshot()
                        .get("locked")
                        .and_then(Value::as_bool)
                        .unwrap_or(true)
                    {
                        return Err("请先解锁电脑".into());
                    }
                    rt.manual_grant = Some(replay.id);
                    rt.user_paused = false;
                    drop(rt);
                    self.changed();
                    return Ok(());
                }
                let mut rt = self.runtime.lock().await;
                if rt
                    .playback
                    .job_id
                    .as_ref()
                    .is_some_and(|active| active != &id)
                {
                    return Err("已有内容正在播放，请先暂停或结束".into());
                }
                let confirmation = confirm_private;
                self.db
                    .edit_job(&id, move |j| {
                        if j.sensitivity == "private" && !confirmation {
                            return Err("PRIVATE_CONFIRMATION_REQUIRED".into());
                        }
                        if j.handled {
                            return Err("事项已处理，请使用重播".into());
                        }
                        j.status = if j.text.is_empty() && j.kind == "event" {
                            "pending_summary"
                        } else {
                            "queued"
                        }
                        .into();
                        j.error = None;
                        j.wait_reason = None;
                        j.expires_at = None;
                        j.ready_at = now_ms();
                        j.merge_until = now_ms();
                        Ok(())
                    })
                    .await?;
                rt.manual_grant = Some(id.clone());
                rt.user_paused = false;
                drop(rt);
            }
            "retry" => {
                self.db
                    .edit_job(&id, |j| {
                        j.status = if j.text.is_empty() && j.kind == "event" {
                            "pending_summary"
                        } else {
                            "queued"
                        }
                        .into();
                        j.error = None;
                        j.wait_reason = None;
                        j.ready_at = now_ms();
                        Ok(())
                    })
                    .await?;
            }
            _ => return Err("未知任务操作".into()),
        }
        self.changed();
        Ok(())
    }
    pub async fn stop_if_active(&self, id: &str) -> Result<(), String> {
        let mut rt = self.runtime.lock().await;
        if rt.playback.job_id.as_deref() == Some(id) {
            self.player.stop()?;
            rt.playback = Playback::default();
            rt.manual_grant = None;
            rt.private_grant = None;
            rt.user_paused = false;
        }
        Ok(())
    }
    // Stop the current audio and put unfinished work back in the queue.
    pub async fn requeue_active(&self, reason: &str) -> Result<(), String> {
        self.player.stop_now();
        let mut rt = self.runtime.lock().await;
        let id = rt.playback.job_id.clone();
        rt.playback = Playback::default();
        rt.private_grant = None;
        rt.manual_grant = None;
        rt.user_paused = false;
        drop(rt);
        if let Some(id) = id {
            let reason = reason.to_string();
            self.db
                .edit_job(&id, move |j| {
                    if !j.terminal() && !j.handled {
                        j.status = "queued".into();
                        j.wait_reason = Some(reason);
                        j.ready_at = now_ms();
                    }
                    Ok(())
                })
                .await?;
        }
        self.changed();
        Ok(())
    }
    // Apply player controls to the shared player, not to a separate UI-only player.
    pub async fn player_action(&self, action: &str) -> Result<(), String> {
        let mut rt = self.runtime.lock().await;
        let id = rt.playback.job_id.clone();
        match action {
            "pause" => {
                rt.user_paused = true;
                self.player.pause()?;
                rt.playback.status = "paused".into();
            }
            "resume" => {
                rt.user_paused = false;
            }
            "stop" | "skip" => {
                self.player.stop()?;
                rt.playback = Playback::default();
                rt.manual_grant = None;
                rt.private_grant = None;
                rt.user_paused = false;
            }
            _ => return Err("未知播放操作".into()),
        };
        drop(rt);
        if let Some(id) = id {
            match action {
                "pause" => {
                    self.db
                        .edit_job(&id, |j| {
                            j.status = "paused".into();
                            j.wait_reason = Some("手动暂停".into());
                            Ok(())
                        })
                        .await?;
                }
                "stop" | "skip" => {
                    let status = if action == "skip" {
                        "skipped"
                    } else {
                        "interrupted"
                    }
                    .to_string();
                    self.db
                        .edit_job(&id, move |j| {
                            j.status = status;
                            j.wait_reason = None;
                            Ok(())
                        })
                        .await?;
                }
                _ => {}
            }
        }
        self.changed();
        Ok(())
    }
    // Find matching user rules and run their fixed scripts with a small JSON payload.
    pub fn fire(self: &Arc<Self>, event: &str, source_id: Option<String>, payload: Value) {
        let core = self.clone();
        let event = event.to_string();
        tauri::async_runtime::spawn(async move {
            let rules = match core.db.automations().await {
                Ok(v) => v,
                Err(_) => return,
            };
            for rule in rules {
                if !core.runtime.lock().await.permissions_ready {
                    return;
                }
                if !rule.enabled
                    || rule.trigger != event
                    || rule
                        .source_id
                        .as_ref()
                        .is_some_and(|id| Some(id) != source_id.as_ref())
                {
                    continue;
                }
                let mut run = AutomationRun {
                    id: uuid::Uuid::new_v4().to_string(),
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    event: event.clone(),
                    started_at: now_ms(),
                    finished_at: None,
                    success: false,
                    output: String::new(),
                    error: None,
                };
                let permit = match core.script_slots.clone().try_acquire_owned() {
                    Ok(permit) => permit,
                    Err(_) => {
                        run.finished_at = Some(now_ms());
                        run.error = Some("脚本并发上限已达到，本次执行已跳过".into());
                        let _ = core.db.record_run(run).await;
                        core.changed();
                        continue;
                    }
                };
                let result = automation::run_script(
                    &rule,
                    json!({"event":event,"source_id":source_id,"data":payload}),
                )
                .await;
                drop(permit);
                run.finished_at = Some(now_ms());
                match result {
                    Ok(r) => {
                        run.success = r.success;
                        run.output = format!("{}{}", r.stdout, r.stderr);
                        if !r.success {
                            run.error = Some(format!("脚本退出码：{:?}", r.exit_code));
                        }
                    }
                    Err(e) => run.error = Some(e),
                }
                let _ = core.db.record_run(run).await;
                core.changed();
            }
        });
    }
    pub async fn test_connection(
        &self,
        kind: &str,
        source_id: Option<String>,
    ) -> Result<String, String> {
        let settings = self.settings.read().await.clone();
        match kind {
            "minimax" => {
                let signature = voice_test_signature(&settings);
                let result = services::test_minimax(&settings.speech).await;
                self.db
                    .set_meta(
                        "voice_test_signature",
                        if result.is_ok() { &signature } else { "" },
                    )
                    .await?;
                self.changed();
                result
            }
            "summary" => services::test_summary(&settings.summary).await,
            "mail" => {
                let s = self.db.source(&source_id.ok_or("缺少邮箱来源")?).await?;
                let signature = mail_test_signature(&s);
                let c: MailConfig = serde_json::from_value(s.config).map_err(|e| e.to_string())?;
                let result = mail::test(&c).await;
                self.db
                    .set_meta(
                        &format!("mail_test:{}", s.id),
                        if result.is_ok() { &signature } else { "" },
                    )
                    .await?;
                self.changed();
                result
            }
            _ => Err("未知连接类型".into()),
        }
    }
}
// Clear all old playback approvals when identity or system state changes.
pub fn invalidate(rt: &mut Runtime, state: &str, reason: &str) {
    rt.generation = rt.generation.wrapping_add(1);
    if matches!(state, "away" | "locked") && rt.away_since.is_none() {
        rt.away_since = Some(now_ms());
    }
    rt.presence.state = state.into();
    rt.presence.identity_valid = false;
    rt.presence.identity_expires_at = None;
    rt.presence.reason = reason.into();
    rt.identity_deadline = None;
    rt.private_grant = None;
    rt.manual_grant = None;
}
// Return a waiting reason when speech is blocked. None means the checks passed.
pub fn gate(settings: &Settings, rt: &Runtime, j: &Job, require_private: bool) -> Option<String> {
    if !rt.permissions_ready {
        return Some("必要权限未完成，等待授权".into());
    }
    if rt.presence.locked {
        return Some("电脑已锁屏".into());
    }
    if rt.user_paused {
        return Some("手动暂停".into());
    }
    if rt.manual_grant.as_deref() == Some(&j.id) {
        return None;
    }
    if settings.paused {
        return Some("自动播报已暂停".into());
    }
    if config::quiet_now(settings) {
        return Some("勿扰中".into());
    }
    if settings.pause_during_meetings && rt.presence.camera_busy {
        return Some("摄像头被其他应用使用".into());
    }
    if settings.pause_during_meetings && rt.presence.microphone_busy {
        return Some("麦克风正在使用，会议保护中".into());
    }
    if settings.pause_during_meetings && rt.presence.microphone_status == "unknown" {
        return Some("无法确认麦克风使用状态，可手动播放或关闭会议保护".into());
    }
    if !settings.presence_enabled {
        return Some("尚未开启在场检测，可手动播放".into());
    }
    if rt.presence.state != "present" {
        return Some(rt.presence.reason.clone());
    }
    if !rt.identity_deadline.is_some_and(|d| Instant::now() < d) {
        return Some("身份已过期，等待核验".into());
    }
    if require_private
        && j.sensitivity == "private"
        && !rt
            .private_grant
            .as_ref()
            .is_some_and(|(id, at)| id == &j.id && at.elapsed() < Duration::from_secs(10))
    {
        return Some("私密内容等待即时核验".into());
    }
    None
}

// Store hashes only. A changed credential or connection setting needs a new test.
fn voice_test_signature(settings: &Settings) -> String {
    let secret = secrets::get_secret("minimax")
        .ok()
        .flatten()
        .unwrap_or_default();
    token_hash(&format!(
        "{}:{}",
        serde_json::to_string(&settings.speech).unwrap_or_default(),
        secret
    ))
}
fn mail_test_signature(source: &Source) -> String {
    let config: MailConfig = serde_json::from_value(source.config.clone()).unwrap_or_default();
    let secret = secrets::environment_secret(&config.secret_env)
        .or_else(|| {
            secrets::get_secret(&format!("mail:{}", source.id))
                .ok()
                .flatten()
        })
        .unwrap_or_default();
    token_hash(&format!(
        "{}:{}",
        serde_json::to_string(&config).unwrap_or_default(),
        secret
    ))
}

// A foreground action skips the absent-user polling interval, but never permissions or locks.
pub fn interaction_check_due(settings: &Settings, rt: &Runtime, now: Instant) -> bool {
    settings.presence_enabled
        && rt.permissions_ready
        && rt.presence.enrolled
        && !rt.presence.locked
        && rt.presence.camera_permission == "authorized"
        && rt.presence.identity_storage_error.is_none()
        && !rt.camera_checking
        && !rt.camera_preview_active
        && !(rt.presence.state == "present" && rt.identity_deadline.is_some_and(|at| at > now))
        && rt
            .interaction_checked_at
            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(3))
}
