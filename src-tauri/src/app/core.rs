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
    sync::{atomic::{AtomicU64, Ordering}, Arc, OnceLock, Weak},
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
                rt.history.lock();
                rt.camera_observation = None;
            }
            let _ = core.requeue_active("锁屏或休眠中断，恢复后从头播报").await;
            let _ = core.db.begin_backlog().await;
        });
    }
}

// State that lives only while the app runs. Messages themselves are saved in SQLite.
pub struct Runtime {
    pub history: super::history::HistoryLock,
    pub muted: bool,
    pub input_generation: u64,
    pub camera_observation: Option<(Instant, bool)>,
    pub presence_basis: String,
    pub manual_batch: bool,
    pub manual_batch_jobs: std::collections::HashSet<String>,
    pub delivery_available: Option<bool>,
    pub refresh_running: bool,
    pub refresh_started_at: Option<Instant>,
    pub refresh_results: HashMap<String, String>,
    pub refresh_pending: std::collections::HashSet<String>,
    pub shortcut_error: Option<String>,
    pub presence: Presence,
    // Last camera observation controls the next idle recheck.
    pub identity_checked_at: Option<Instant>,
    pub playback: Playback,
    // A manual approval is valid for this job ID only.
    pub manual_grant: Option<String>,

    pub user_paused: bool,
    pub camera_checking: bool,
    pub camera_preview_active: bool,
    // Increase this number to reject results started before a lock or state change.
    pub generation: u64,
    pub away_since: Option<i64>,
    pub api_running: bool,
    pub api_bound: Option<ServerSettings>,
    pub api_error: Option<String>,
    pub notification_access: Value,
    pub sms_access: Value,
    pub mail: HashMap<String, String>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            history: super::history::HistoryLock::default(),
            muted: false,
            input_generation: 0,
            camera_observation: None,
            presence_basis: "unknown".into(),
            manual_batch: false,
            manual_batch_jobs: std::collections::HashSet::new(),
            delivery_available: None,
            refresh_running: false,
            refresh_started_at: None,
            refresh_results: HashMap::new(),
            refresh_pending: std::collections::HashSet::new(),
            shortcut_error: None,
            presence: Presence::default(),
            identity_checked_at: None,
            playback: Playback::default(),
            manual_grant: None,
            user_paused: false,
            camera_checking: false,
            camera_preview_active: false,
            generation: 0,
            away_since: None,
            api_running: false,
            api_bound: None,
            api_error: None,
            sms_access: json!({"available":false,"status":"unchecked","message":"尚未检查短信读取权限。"}),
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
    pub sms_policy: Mutex<()>,
    pub player: speech::AudioPlayer,
    pub app: tauri::AppHandle,
    pub resources: PathBuf,
    pub env_path: Option<PathBuf>,
    pub script_slots: Arc<Semaphore>,
    pub review_slots: Arc<Semaphore>,
    pub tray_changed: Notify,
    pub history_control: Mutex<()>,
    pub settings_control: Mutex<()>,
    // Serializes the latest requested mute value with the audio barrier commit.
    pub mute_intent: std::sync::Mutex<bool>,
    pub refresh_epoch: Arc<AtomicU64>,
    pub refresh_changed: Notify,
    pub mail_interrupts: Arc<std::sync::Mutex<HashMap<String, std::net::TcpStream>>>,
}
impl Core {
    // Open saved data, recover unfinished jobs, and create shared services.
    pub async fn new(
        app: tauri::AppHandle,
        env_path: Option<PathBuf>,
    ) -> Result<Arc<Self>, String> {
        let data_dir = crate::storage::paths::data_dir(&app)?;
        let db = Database::open(&data_dir.join("oris.sqlite"))?;
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        let db = db.with_files(&data_dir, crate::storage::env_file::global()?.clone()).await?;
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        {
            let sources = db.sources().await?;
            let result = tokio::task::spawn_blocking(move || crate::storage::legacy_credentials::migrate_once(&sources, false)).await;
            if !matches!(result, Ok(Ok(()))) { log::warn!("LEGACY_MIGRATION_PENDING; no automatic authorization retry"); }
        }
        db.recover().await?;
        db.recover_reviews().await?;
        db.recover_external_batches().await?;
        db.recover_review_deliveries().await?;
        if db.unspoken_count().await? > 0 { db.begin_backlog().await?; }
        let mut settings = db.settings().await?;
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        config::validate_environment()?;
        config::apply_environment(&mut settings);
        config::validate(&settings)?;
        native::set_ui_language(&settings.output_language);
        let resources = app.path().resource_dir().map_err(|e| e.to_string())?;
        let mut runtime = Runtime::default();
        runtime.muted = settings.muted;
        runtime.history = super::history::HistoryLock::new(db.meta("history_password_hash").await?);
        let player = speech::AudioPlayer::new()?;
        player.set_muted(settings.muted);
        let muted = settings.muted;
        let core = Arc::new(Self {
            db,
            settings: RwLock::new(settings),
            runtime: Mutex::new(runtime),
            sms_policy: Mutex::new(()),
            player,
            app,
            resources,
            env_path,
            review_slots: Arc::new(Semaphore::new(1)),
            script_slots: Arc::new(Semaphore::new(2)),
            tray_changed: Notify::new(),
            history_control: Mutex::new(()),
            settings_control: Mutex::new(()),
            mute_intent: std::sync::Mutex::new(muted),
            refresh_epoch: Arc::new(AtomicU64::new(0)),
            refresh_changed: Notify::new(),
            mail_interrupts: Arc::new(std::sync::Mutex::new(HashMap::new())),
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
    pub async fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.update_settings(json!({"muted":muted})).await?;
        Ok(())
    }
    async fn mute_immediately(&self) {
        let mut rt = self.runtime.lock().await;
        {
            let intent = self.mute_intent.lock().unwrap_or_else(|error| error.into_inner());
            if *intent && !rt.muted {
                rt.muted = true;
                rt.generation = rt.generation.wrapping_add(1);
                rt.manual_grant = None;
                rt.manual_batch = false;
                rt.manual_batch_jobs.clear();
            }
        }
        drop(rt);
        self.changed();
    }
    fn request_mute(&self, muted: bool) {
        let mut intent = self.mute_intent.lock().unwrap_or_else(|error| error.into_inner());
        *intent = muted;
        if muted { self.player.set_muted(true); }
    }
    pub async fn toggle_muted(&self) -> Result<(), String> {
        let _control = self.settings_control.lock().await;
        let muted = self.runtime.lock().await.muted;
        self.request_mute(!muted);
        if !muted { self.mute_immediately().await; }
        self.update_settings_locked(json!({"muted":!muted})).await?;
        Ok(())
    }
    pub async fn finish_refresh(&self, id: &str, result: String, observed_epoch: u64) {
        let mut rt = self.runtime.lock().await;
        if self.refresh_epoch.load(Ordering::SeqCst) != observed_epoch { return; }
        if rt.refresh_pending.remove(id) {
            rt.refresh_results.insert(id.into(), result);
            rt.refresh_running = !rt.refresh_pending.is_empty();
        }
        drop(rt);
        self.changed();
    }
    pub fn credentials_changed(&self, mail: bool) {
        if mail {
            self.refresh_epoch.fetch_add(1, Ordering::SeqCst);
            if let Ok(sockets) = self.mail_interrupts.lock() {
                for socket in sockets.values() { let _ = socket.shutdown(std::net::Shutdown::Both); }
            }
            self.refresh_changed.notify_waiters();
        }
        self.changed();
    }
    pub async fn check_and_speak(self: &Arc<Self>) -> Result<(), String> {
        if native::snapshot()["locked"].as_bool().unwrap_or(true) {
            return Err("请先解锁电脑".into());
        }
        let sources = self.db.sources().await?;
        let notifications_enabled = self.settings.read().await.notifications_enabled;
        let mut rt = self.runtime.lock().await;
        if rt.refresh_running { return Ok(()); }
        // Freeze the refresh generation under the same lock used by completions.
        // Persist the backlog before exposing a playable manual request.
        self.db.begin_backlog().await?;
        self.refresh_epoch.fetch_add(1, Ordering::SeqCst);
        rt.manual_batch = !rt.muted;
        rt.refresh_results.clear();
        rt.refresh_pending.clear();
        for source in sources.iter().filter(|s| s.enabled) {
            match source.kind.as_str() {
                "mail" | "sms" => { rt.refresh_pending.insert(source.id.clone()); }
                "notification" if notifications_enabled => { rt.refresh_pending.insert(source.id.clone()); }
                "notification" => { rt.refresh_results.insert(source.id.clone(), "通知采集未开启".into()); }
                "webhook" => { rt.refresh_results.insert(source.id.clone(), "已检查接收队列，等待应用推送".into()); }
                _ => {}
            }
        }
        rt.refresh_running = !rt.refresh_pending.is_empty();
        rt.refresh_started_at = Some(Instant::now());
        drop(rt);
        // Interrupt the actual IDLE socket, then let its single worker poll again.
        if let Ok(streams) = self.mail_interrupts.lock() {
            for stream in streams.values() { let _ = stream.shutdown(std::net::Shutdown::Both); }
        }
        self.refresh_changed.notify_waiters();
        self.changed();
        Ok(())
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
                        sensitivity: "normal".into(),
                        summary_enabled: false,
                        token_hint: None,
                        config: json!({}),
                        created_at: now_ms(),
                    },
                    None,
                )
                .await?;
        }
        if let Some(token) = config::environment_value("ORIS_LOCAL_API_TOKEN") {
            if !token.is_empty() {
                if token.len() < 32 {
                    return Err("ORIS_LOCAL_API_TOKEN 至少需要 32 个字符".into());
                }
                let mut s = self.db.source("env-client").await.unwrap_or(Source {
                    id: "env-client".into(),
                    name: "外部应用（.env）".into(),
                    kind: "webhook".into(),
                    enabled: true,
                    sensitivity: "normal".into(),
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
                #[cfg(all(target_os = "macos", feature = "isolated-release"))]
                {
                    s.config["token_env"] = json!("ORIS_LOCAL_API_TOKEN");
                    s.config["token_mode"] = json!("reference");
                }
                self.db.save_source(&s, Some(&token)).await?;
            }
        }
        if let Some(host) = config::environment_value("ORIS_IMAP_HOST") {
            if !host.is_empty() {
                let username = config::environment_value("ORIS_IMAP_USERNAME").unwrap_or_default();
                let conf = MailConfig {
                    id: "mail-env".into(),
                    host,
                    port: config::environment_value("ORIS_IMAP_PORT")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(993),
                    username,
                    mailbox: config::environment_value("ORIS_IMAP_MAILBOX").unwrap_or("INBOX".into()),
                    secret_env: "ORIS_IMAP_PASSWORD".into(),
                    credential_mode: "reference".into(),
                    credential_id: String::new(),
                };
                let s = Source {
                    id: "mail-env".into(),
                    name: "邮箱（.env）".into(),
                    kind: "mail".into(),
                    enabled: matches!(
                        config::environment_value("ORIS_IMAP_ENABLED").as_deref(),
                        Some("true") | Some("1")
                    ),
                    sensitivity: "normal".into(),
                    summary_enabled: matches!(
                        config::environment_value("ORIS_IMAP_SUMMARY").as_deref(),
                        Some("true") | Some("1")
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
        let diagnostics = json!({"api_bound":rt.api_bound,"api_addresses":rt.api_bound.as_ref().filter(|s|s.host=="0.0.0.0").map(|s|crate::platform::network::addresses(s.port)).unwrap_or_default(),"api_running":rt.api_running,"api_error":rt.api_error,"sms":rt.sms_access,"notification_access":rt.notification_access,"mail":rt.mail,"env_loaded":self.env_path.as_ref().is_some_and(|p|p.is_file()),"env_path":self.env_path.as_ref().map(|p|p.display().to_string())});
        drop(rt);
        let mut sources = self.db.sources().await?;
        for s in &mut sources {
            if s.kind == "webhook" { s.config["last_received_at"] = json!(self.db.meta(&format!("source_last_received:{}",s.id)).await?.and_then(|v|v.parse::<i64>().ok())); }
            if s.kind == "mail" {
                let conf: MailConfig = serde_json::from_value(s.config.clone()).unwrap_or_default();
                let credential = mail::password(&conf);
                s.config["password_configured"] = json!(credential.is_ok());
                let origin = secrets::get_secret_origin(&format!("mail:{}", if conf.credential_id.is_empty() { &s.id } else { &conf.credential_id }));
                s.config["credential_unavailable"] = json!(credential.is_err() && matches!(origin.as_str(), "unavailable" | "legacy_pending"));
                s.config["credential_origin"] = json!(origin);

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
        let missing=services::review_missing(&settings.summary,summary);
        let mut value = json!({"summary_readiness":{"ready":missing.is_empty(),"missing":missing},"onboarding":onboarding,"settings":settings.api_value(),"secret_status":{"minimax":minimax,"summary":summary},"secret_origins":{"minimax":secrets::get_secret_origin("minimax"),"summary":secrets::get_secret_origin("summary")},"presence":presence,"playback":playback,"diagnostics":diagnostics,"sources":sources,"jobs":self.db.jobs().await?,"events":self.db.events().await?,"automations":self.db.automations().await?,"automation_runs":self.db.runs().await?});
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        {
            let root = crate::storage::paths::mac_data_dir()?;
            value["configuration"] = json!({"store":"files","config_path":root.join("config.toml"),"env_path":root.join(".env"),"log_path":root.join("logs"),"overrides":config::environment_overrides(),"legacy_migration":crate::storage::legacy_credentials::status(),"client_theme_pending":self.db.files.as_ref().is_some_and(|f| f.theme_pending())});
        }
        // Check after all database reads: a lock during a read must redact that response.
        let rt = self.runtime.lock().await;
        value["history_lock"] = rt.history.status();
        value["presence"]["basis"] = json!(rt.presence_basis);
        value["settings"]["muted"] = json!(rt.muted);
        value["refresh"] = json!({"running":rt.refresh_running,"results":rt.refresh_results});
        value["shortcut_error"] = json!(rt.shortcut_error);
        value["capabilities"] = native::capabilities();
        if rt.history.locked {
            let mut public_settings = Settings::default().api_value();
            public_settings["muted"] = json!(rt.muted);
            public_settings["theme"] = json!(settings.theme);
            public_settings["presence_enabled"] = json!(settings.presence_enabled);
            public_settings["camera_assist_enabled"] = json!(settings.camera_assist_enabled);
            public_settings["speech"]["volume"] = json!(settings.speech.volume);
            value["settings"] = public_settings;
            for key in ["jobs", "events", "sources", "automations", "automation_runs"] {
                value[key] = json!([]);
            }
            value["refresh"] = json!({"running":rt.refresh_running,"results":{}});
            value["diagnostics"] = json!({"api_running":rt.api_running});
            value["onboarding"] = json!({});
        }
        Ok(value)
    }
    // Check a settings change before saving it. Some changes also clear identity approval.
    pub async fn update_settings(&self, patch: Value) -> Result<Settings, String> {
        let patch = config::normalize_mute_patch(patch);
        if let Some(muted) = patch.get("muted").and_then(Value::as_bool) {
            self.request_mute(muted);
            if muted { self.mute_immediately().await; }
        }
        let _control = self.settings_control.lock().await;
        self.update_settings_locked(patch).await
    }
    async fn update_settings_locked(&self, patch: Value) -> Result<Settings, String> {
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        let patch = config::filter_settings_patch(patch)?;
        let mut guard = self.settings.write().await;
        let old = guard.clone();
        let update_shortcuts = patch.get("shortcuts").is_some();
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        let base = if self.db.files.is_some() { self.db.settings().await? } else { guard.clone() };
        #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
        let base = guard.clone();
        let mut value = serde_json::to_value(base).map_err(|e| e.to_string())?;
        // Preserve an immediate mute even if an earlier persistence attempt failed.
        value["muted"] = json!(self.runtime.lock().await.muted);
        deep_merge(&mut value, patch);
        value["paused"] = json!(false);
        value["quiet"] = json!(false);
        let persisted: Settings = serde_json::from_value(value).map_err(|e| e.to_string())?;
        let mut new = persisted.clone();
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        config::apply_environment(&mut new);
        config::validate(&new)?;
        if update_shortcuts {
            super::shortcuts::replace(&self.app, &old.shortcuts, &new.shortcuts)?;
        }
        let mute_changed = self.runtime.lock().await.muted != new.muted;
        if mute_changed && new.muted {
            self.player.set_muted(true);
            let mut rt = self.runtime.lock().await;
            rt.muted = true;
            rt.generation = rt.generation.wrapping_add(1);
            rt.manual_batch = false;
            rt.manual_batch_jobs.clear();
        }
        if new.autostart != old.autostart {
            use tauri_plugin_autostart::ManagerExt;
            let launcher = self.app.autolaunch();
            let result = if new.autostart {
                launcher.enable()
            } else {
                launcher.disable()
            };
            if let Err(error) = result {
                if update_shortcuts { let _ = super::shortcuts::replace(&self.app, &new.shortcuts, &old.shortcuts); }
                return Err(error.to_string());
            }
        }
        if let Err(error) = self.db.save_settings(&persisted).await {
            if update_shortcuts { let _ = super::shortcuts::replace(&self.app, &new.shortcuts, &old.shortcuts); }
            self.restore_autostart(&old, &new);
            return Err(error);
        }
        *guard = new.clone();
        if old.output_language != new.output_language { native::set_ui_language(&new.output_language); }
        drop(guard);
        {
            let mut rt = self.runtime.lock().await;
            let intent = self.mute_intent.lock().unwrap_or_else(|error| error.into_inner());
            // A late unmute save cannot revoke a newer immediate mute request.
            if new.muted == *intent {
                rt.muted = new.muted;
                self.player.set_muted(new.muted);
            }
        }
        if update_shortcuts { self.runtime.lock().await.shortcut_error = None; }
        if old.output_language != new.output_language
            || (new.muted && (mute_changed || !old.muted))
            || old.presence_enabled != new.presence_enabled
            || old.quiet_schedule_enabled != new.quiet_schedule_enabled
            || old.quiet_start != new.quiet_start
            || old.quiet_end != new.quiet_end
            || old.camera_assist_enabled != new.camera_assist_enabled
            || old.idle_seconds != new.idle_seconds
            || old.camera_device_id != new.camera_device_id
            || (!old.pause_during_meetings && new.pause_during_meetings)
        {
            self.player.stop_now();
            self.requeue_active("播报规则已改变，等待条件满足").await?;
            self.db.begin_backlog().await?;
        }
        if old.presence_enabled != new.presence_enabled
            || old.camera_assist_enabled != new.camera_assist_enabled
            || old.idle_seconds != new.idle_seconds
            || old.camera_device_id != new.camera_device_id
        {
            let mut rt = self.runtime.lock().await;
            invalidate(&mut rt, "unknown", "在场检测设置已更改");
            rt.camera_observation = None;
        }
        if old.camera_device_id != new.camera_device_id {
            crate::platform::camera::stop_preview(None)?;
            crate::platform::camera::reset_default_binding()?;
        }
        self.changed();
        Ok(new)
    }
    fn restore_autostart(&self, old: &Settings, new: &Settings) {
        if old.autostart != new.autostart {
            use tauri_plugin_autostart::ManagerExt;
            let launcher = self.app.autolaunch();
            let _ = if old.autostart { launcher.enable() } else { launcher.disable() };
        }
    }
    pub async fn create_source(&self, name: String, kind: String) -> Result<Value, String> {
        let _sms_guard=if kind=="sms" {Some(self.sms_policy.lock().await)} else {None};
        if !matches!(kind.as_str(), "mail" | "webhook" | "notification" | "sms") || name.trim().is_empty() {
            return Err("请选择来源类型并填写名称".into());
        }
        if kind=="sms" {
            if !cfg!(target_os="macos"){return Err("短信来源目前仅支持 macOS".into());}
            if self.db.sources().await?.iter().any(|s|s.kind=="sms"){return Err("短信来源已添加，请编辑现有来源".into());}
        }
        let id = if kind=="sms" {"local-sms".into()} else {uuid::Uuid::new_v4().to_string()};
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
            sensitivity: "normal".into(),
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
        let _sms_guard=if old.kind=="sms" {Some(self.sms_policy.lock().await)} else {None};
        let old = self.db.source(&s.id).await?;
        if s.id == "mail-env" && config::environment_value("ORIS_IMAP_HOST").is_some() { return Err("此邮箱由环境配置管理，请修改对应 ORIS_IMAP_* 变量后重启".into()); }
        if s.id == "local-ui" || !s.config.is_object() {
            return Err("此来源不可编辑或配置格式无效".into());
        }
        if s.name.trim().is_empty() {
            return Err("请填写来源名称".into());
        }
        s.config.as_object_mut().map(|object|object.remove("last_received_at"));
        s.sensitivity = "normal".into();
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
        if s.kind=="sms" {
            native::set_sms_codes_allowed(false);
            s.summary_enabled=false;
            s.config=json!({"sms_epoch":if !old.enabled&&s.enabled {uuid::Uuid::new_v4().to_string()}else{old.config["sms_epoch"].as_str().unwrap_or("initial").to_owned()}});
        }
        if s.kind=="webhook" {
            let enabled=s.config.get("debounce_enabled").and_then(Value::as_bool).unwrap_or(false);
            let seconds=s.config.get("debounce_seconds").and_then(Value::as_u64).unwrap_or(5);
            if !(1..=60).contains(&seconds){return Err("合并等待时长须为1至60秒".into());}
            s.config["debounce_enabled"]=json!(enabled);s.config["debounce_seconds"]=json!(seconds);
        }
        if s.kind == "notification" {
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
        if let Err(error) = self.db.save_source(&s, None).await {
            self.player.stop_now();
            return Err(error);
        }
        if (old.enabled && !s.enabled) || (old.summary_enabled && !s.summary_enabled) {
            self.revoke_source_locked(&mut rt, &s.id).await?;
        }
        drop(rt);
        self.changed();
        Ok(s)
    }
    // Topic edits are partial and serialized with collection/source changes.
    pub async fn save_sms_topics(&self, id: &str, topics: Vec<String>) -> Result<Source, String> {
        if topics.len()>50 || topics.iter().any(|t| t.trim().is_empty() || t.len()>200 || t.chars().any(char::is_control)) {
            return Err("最多添加 50 个主题，每项最多 200 字节且不能包含换行".into());
        }
        let mut unique=Vec::new();
        for topic in topics { let topic=topic.trim().to_owned();if !unique.iter().any(|old:&String|old.to_lowercase()==topic.to_lowercase()){unique.push(topic);} }
        let _guard=self.sms_policy.lock().await;
        let mut source=self.db.source(id).await?;
        if source.kind!="sms" {return Err("此来源不是短信来源".into());}
        source.config["exclude_keywords"]=json!(unique);
        native::set_sms_codes_allowed(false);
        self.db.save_source(&source,None).await?;
        self.changed();Ok(source)
    }
    // Replace a source token. The previous token will no longer work.
    pub async fn rotate_token(&self, id: &str) -> Result<Value, String> {
        let mut s = self.db.source(id).await?;
        if s.kind != "webhook" {
            return Err("只有接口来源使用令牌".into());
        }
        if s.config.get("token_mode").and_then(Value::as_str) == Some("reference") {
            return Err("此来源令牌由环境变量提供，不能在界面静默替换".into());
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
            }
        }
        if let Some(id) = rt.playback.job_id.clone() {
            let active = self.db.job(&id).await?;
            let revoked = active.source_id == source_id || (active.kind == "briefing" && !self.db.validate_briefing(&id).await?);
            if revoked {
                self.player.stop_now();
                rt.generation = rt.generation.wrapping_add(1);
                rt.playback = Playback::default();
                rt.manual_grant = None;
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
        if !source.enabled {
            return Err("来源已停用".into());
        }
        let merge = self.settings.read().await.merge_window_seconds;
        let (j, new) = self
            .db
            .ingest(source, input, kind.into(), key, merge)
            .await?;
        if new && !matches!(j.status.as_str(),"skipped"|"buffered") {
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
    // Wake the sampler; focus events themselves are not proof of physical input.
    pub fn request_interaction_verification(self: &Arc<Self>) {
        self.refresh_changed.notify_waiters();
    }
    // A fresh camera observation supplements idle input; it is not a speech grant.
    pub async fn verify(self: &Arc<Self>, action: &str) -> Result<Value, String> {
        if matches!(action, "enroll" | "enroll_add") {
            self.require_history_unlocked().await?;
        }
        let started = Instant::now();
        let before = native::snapshot();
        if before["locked"].as_bool().unwrap_or(true) { return Err("请先解锁电脑".into()); }
        let initial_idle = before["idle_seconds"].as_f64().unwrap_or(f64::INFINITY);
        let (generation, input_generation) = {
            let mut rt = self.runtime.lock().await;
            if rt.presence.locked { return Err("请先解锁电脑".into()); }
            if rt.camera_checking { return Err("摄像头正在核验，请稍后".into()); }
            rt.camera_checking = true;
            (rt.generation, rt.input_generation)
        };
        self.changed();
        let settings = self.settings.read().await.clone();
        let resources = self.resources.clone();
        let device_id = settings.camera_device_id.clone();
        let action = action.to_string();
        let result = tokio::task::spawn_blocking(move || {
            native::verify_identity(&action, &resources, &device_id)
        }).await.map_err(|e| e.to_string()).and_then(|r| r);
        // The sampler may not have observed input in the last second yet.
        let after = native::snapshot();
        let input_during_check = input_clock_advanced(initial_idle, after["idle_seconds"].as_f64(), started.elapsed());
        let mut rt = self.runtime.lock().await;
        rt.camera_checking = false;
        rt.presence.last_verification_ms = Some(started.elapsed().as_millis() as u64);
        let applied = generation == rt.generation && input_generation == rt.input_generation
            && !rt.presence.locked && !after["locked"].as_bool().unwrap_or(true) && !input_during_check;
        let owner = result.as_ref().is_ok_and(|face| matches!(face.outcome.as_str(), "owner" | "enrolled" | "updated"));
        if let Ok(face) = &result {
            rt.presence.enrolled = face.enrolled;
            rt.presence.identity_samples = face.profile_count;
            rt.presence.last_verification_ms = Some(face.elapsed_ms);
        }
        let mut returned = false;
        let mut became_away = false;
        let away_since = rt.away_since;
        if applied {
            rt.identity_checked_at = Some(Instant::now());
            rt.camera_observation = Some((Instant::now(), owner));
            rt.presence.identity_valid = owner;
            rt.presence.identity_expires_at = None;
            if owner { rt.presence.last_verified_at = Some(now_ms()); }
            if rt.presence.idle_seconds >= settings.idle_seconds as f64 {
                if owner {
                    returned = rt.presence.state != "present";
                    rt.presence.state = "present".into();
                    rt.presence_basis = "camera".into();
                    rt.presence.reason = "摄像头确认你仍在电脑前".into();
                    rt.away_since = None;
                } else {
                    became_away = rt.presence.state != "away";
                    let reason = result.as_ref().map(|f| f.detail.as_str()).unwrap_or("摄像头暂不可用，等待键鼠活动");
                    invalidate(&mut rt, "away", reason);
                    rt.history.lock();
                }
            }
        }
        drop(rt);
        if became_away {
            self.player.stop_now();
            self.requeue_active("等待你回来后继续播报").await?;
            self.db.begin_backlog().await?;
        }
        self.changed();
        if returned {
            self.fire("presence.returned", None, json!({"at":now_ms(),"away_since":away_since}));
        }
        result.map(|face| {
            let mut value = serde_json::to_value(face).unwrap_or(Value::Null);
            value["applied"] = json!(applied);
            value
        })
    }
    // Handle user actions such as play, skip, retry, and mark as handled.
    pub async fn job_action(
        self: &Arc<Self>,
        id: String,
        action: String,
        _confirm_private: bool,
    ) -> Result<(), String> {
        let j = self.db.job(&id).await?;
        if j.deleted { return Err("记录已删除".into()); }
        match action.as_str() {
            "archive" | "restore" | "delete" => {
                self.db.set_history_visibility(&id, &action).await?;
            }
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
            "play_original" => {
                if j.kind != "event" { return Err("请从原消息中选择播放原文".into()); }
                if native::snapshot()["locked"].as_bool().unwrap_or(true) { return Err("请先解锁电脑".into()); }
                let rt = self.runtime.lock().await;
                if rt.playback.job_id.is_some() { return Err("请先结束当前播放".into()); }
                drop(rt);
                // An explicit raw read is a separate utterance; it never consumes a briefing.
                let source = self.db.source("local-ui").await?;
                let raw = self.ingest(source, Incoming {
                    text: j.original_text.clone(), title: format!("原文 · {}", j.title),
                    ..Default::default()
                }, "speak", None).await?;
                let mut rt = self.runtime.lock().await;
                rt.manual_grant = Some(raw.id);
                rt.user_paused = false;
            }
            "play" | "replay" => {
                let locked = native::snapshot()
                    .get("locked")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                if locked {
                    return Err("请先解锁电脑".into());
                }
                if j.handled && action == "play" {
                    return Err("事项已处理，请使用重播".into());
                }
                if j.requires_output_language() && !j.text.is_empty() && j.output_language != self.settings.read().await.output_language {
                    return Err("这条摘要的语言与当前设置不同，请重新整理；原文仍可查看或明确选择播放原文".into());
                }
                // Resume unfinished work on its original ID so completion also consumes
                // briefing membership. Historical replays are separate utterances.
                let resume_original = !j.handled && !j.terminal() && (j.kind == "briefing" || j.text.is_empty());
                if action == "replay" && !resume_original {
                    if j.text.trim().is_empty() { return Err("摘要尚未生成，请重试摘要或明确选择播放原文".into()); }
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
                                text: j.text.clone(),
                                notice_language:j.output_language.clone(),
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

                self.db
                    .edit_job(&id, move |j| {
                        if j.handled {
                            return Err("事项已处理，请使用重播".into());
                        }
                        j.status = if j.text.is_empty() && matches!(j.kind.as_str(), "event" | "briefing") {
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
                        j.status = if j.text.is_empty() && matches!(j.kind.as_str(), "event" | "briefing") {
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
        // Cancelling an original can invalidate the aggregate currently speaking.
        let active_id = self.runtime.lock().await.playback.job_id.clone();
        if let Some(active_id) = active_id {
            let active = self.db.job(&active_id).await?;
            if active.kind == "briefing" && !self.db.validate_briefing(&active_id).await? {
                self.stop_if_active(&active_id).await?;
            }
        }
        self.changed();
        Ok(())
    }
    pub async fn stop_if_active(&self, id: &str) -> Result<(), String> {
        let mut rt = self.runtime.lock().await;
        if rt.playback.job_id.as_deref() == Some(id) {
            self.player.stop()?;
            rt.generation = rt.generation.wrapping_add(1);
            rt.playback = Playback::default();
            rt.manual_grant = None;
            rt.user_paused = false;
        }
        Ok(())
    }
    // Stop the current audio and put unfinished work back in the queue.
    pub async fn requeue_active(&self, reason: &str) -> Result<(), String> {
        self.player.stop_now();
        let mut rt = self.runtime.lock().await;
        let id = rt.playback.job_id.clone();
        rt.generation = rt.generation.wrapping_add(1);
        rt.playback = Playback::default();
        // Pausing while synthesis is in flight must survive the late result.
        if !rt.user_paused { rt.manual_grant = None; }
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
                rt.generation = rt.generation.wrapping_add(1);
                rt.playback = Playback::default();
                rt.manual_grant = None;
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
            "summary" => services::test_summary(&settings.summary, &settings.output_language).await,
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
// A new input resets the native idle timer. Compare snapshots so a fast camera
// result cannot beat the once-per-second presence sampler.
pub(crate) fn input_clock_advanced(initial_idle: f64, final_idle: Option<f64>, elapsed: Duration) -> bool {
    match final_idle {
        Some(idle) if initial_idle.is_finite() && initial_idle >= 0.0 && idle.is_finite() && idle >= 0.0 => {
            idle + 0.1 < initial_idle + elapsed.as_secs_f64()
        }
        _ => true,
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
    rt.manual_grant = None;
    rt.manual_batch = false;
    rt.manual_batch_jobs.clear();
}
// Automatic delivery does not depend on history protection or camera identity caches.
pub fn automatic_block_reason(settings: &Settings, rt: &Runtime) -> Option<String> {
    if rt.presence.locked { return Some("电脑已锁屏或休眠".into()); }
    if rt.muted || settings.muted { return Some("已静音，消息继续积累".into()); }
    if rt.user_paused { return Some("手动暂停".into()); }
    if !settings.presence_enabled { return Some("自动播报未开启，可手动播放".into()); }
    if config::quiet_now(settings) { return Some("勿扰时段，消息继续积累".into()); }
    if settings.pause_during_meetings && rt.presence.microphone_busy {
        return Some("麦克风正在使用，会议保护中".into());
    }
    if rt.presence.state != "present" { return Some(rt.presence.reason.clone()); }
    None
}
pub fn gate(settings: &Settings, rt: &Runtime, job: &Job, _legacy_private: bool) -> Option<String> {
    if job.kind=="mail_review" && crate::domain::spoken::validate_length(&job.text,&settings.output_language,3).is_err(){return Some("旧汇总过长，请重新检查范围并整理".into());}

    if job.requires_output_language() && (job.output_language != settings.output_language || matches!(job.summary_mode.as_deref(),Some("original"|"fallback"))) {return Some("摘要语言或整理状态已改变，等待重新整理".into());}
    if rt.presence.locked { return Some("电脑已锁屏或休眠".into()); }
    if rt.muted || settings.muted { return Some("已静音，消息继续积累".into()); }
    if rt.user_paused { return Some("手动暂停".into()); }
    if rt.manual_grant.as_deref() == Some(&job.id) { return None; }
    if rt.manual_batch_jobs.contains(&job.id) { return None; }
    automatic_block_reason(settings, rt)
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
    let secret = mail::password(&config).unwrap_or_default();
    token_hash(&format!(
        "{}:{}",
        serde_json::to_string(&config).unwrap_or_default(),
        secret
    ))
}

