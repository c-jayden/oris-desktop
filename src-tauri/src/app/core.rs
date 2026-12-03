// Service-owned application state shared by client actions, collectors and playback workers.
mod gates;
#[cfg(all(test, any(target_os = "macos", windows), feature = "isolated-release"))]
mod minimax_origin_tests;
mod playback;
mod presence;
mod runtime;
mod settings;
mod snapshot;
mod sources;
mod voice_preview;

#[cfg(test)]
pub use gates::gate;
pub use gates::{
    audio_muted, automatic_block_reason, gate_for_source, job_bypasses_backlog,
    subtitle_fallback_notice, summary_bypasses_backlog,
};
#[cfg(test)]
pub(crate) use presence::input_clock_advanced;
pub use runtime::{invalidate, Runtime};
use sources::mail_test_signature;

// Client requests and collectors converge on the same Service actions and queue.
use crate::{
    domain::model::*,
    integrations::{mail, services},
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
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, OnceLock, Weak,
    },
    time::{Duration, Instant},
};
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
        core.clone().spawn_background(async move {
            {
                let mut rt = core.runtime.lock().await;
                rt.presence.locked = true;
                invalidate(&mut rt, "locked", "电脑已锁屏或休眠");
                rt.history.lock();
                rt.camera.observation = None;
            }
            let _ = core.requeue_active("锁屏或休眠中断，恢复后从头播报").await;
            let _ = core.db.begin_backlog().await;
        });
    }
}

pub type SpeechPrefetchState = Option<Result<Vec<u8>, String>>;
pub type SpeechPrefetchTx = tokio::sync::watch::Sender<SpeechPrefetchState>;
pub type SpeechPrefetchRx = tokio::sync::watch::Receiver<SpeechPrefetchState>;

// The app service shared by UI commands, HTTP requests, and background workers.
/// Reconcile crash-safe companion credential origins stored atomically alongside secrets in
/// `.env`/`.env.dpapi`. If the process crashed after replacing `.env` and before writing
/// `config.toml`, startup immediately heals `settings.*.credential_origin` from `.env`.
pub(crate) fn reconcile_credential_origins_with(
    settings: &mut Settings,
    secret_origin: impl Fn(&str) -> String,
    file_env: impl Fn(&str) -> Option<String>,
) -> bool {
    let mut changed = false;
    for slot in ["tts_openai", "summary", "summary_fallback"] {
        let key_origin = secret_origin(slot);
        if matches!(key_origin.as_str(), "process_env" | "env") {
            continue;
        }
        let Some(origin_var) = secrets::origin_environment_name(slot) else {
            continue;
        };
        let resolved = if key_origin == "missing" {
            Some(None)
        } else {
            file_env(origin_var)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .map(Some)
        };
        let Some(next) = resolved else {
            continue;
        };
        let target = match slot {
            "tts_openai" => &mut settings.speech.openai.credential_origin,
            "summary" => &mut settings.summary.credential_origin,
            "summary_fallback" => &mut settings.summary.fallback_credential_origin,
            _ => continue,
        };
        if *target != next {
            *target = next;
            changed = true;
        }
    }
    changed
}

/// Pin legacy unbound credential origins before environment URL overrides are applied so a
/// launch-time `ORIS_SUMMARY_BASE_URL` change never sends an older persisted primary or
/// standalone fallback key to a new host.
pub(crate) fn pin_legacy_origins_before_env_override(settings: &mut Settings) {
    pin_legacy_origins_with(
        settings,
        secrets::get_secret_origin,
        config::environment_value,
    );
}

pub(crate) fn pin_legacy_origins_with(
    settings: &mut Settings,
    secret_origin: impl Fn(&str) -> String,
    env_value: impl Fn(&str) -> Option<String>,
) {
    if let Some(env_url) = env_value("ORIS_SUMMARY_BASE_URL").filter(|v| !v.trim().is_empty()) {
        let old_origin = OpenAiSpeechSettings::origin_of_url(&settings.summary.base_url);
        let env_origin = OpenAiSpeechSettings::origin_of_url(&env_url);
        let key_origin = secret_origin("summary");
        if old_origin != env_origin
            && settings.summary.credential_origin.is_none()
            && !matches!(key_origin.as_str(), "missing" | "process_env" | "env")
        {
            settings.summary.credential_origin = old_origin;
        }
        // When `fallback_base_url` is blank, the fallback endpoint inherits `summary.base_url`.
        // Pin an existing persisted standalone `summary_fallback` key to its pre-override origin
        // even if `summary` itself is overridden by `process_env`.
        let old_fb_url = settings.summary.effective_fallback_base_url();
        let new_fb_url = if settings.summary.fallback_base_url.trim().is_empty() {
            env_url.as_str()
        } else {
            settings.summary.fallback_base_url.trim()
        };
        let old_fb_origin = OpenAiSpeechSettings::origin_of_url(&old_fb_url);
        let new_fb_origin = OpenAiSpeechSettings::origin_of_url(new_fb_url);
        let fb_key_origin = secret_origin("summary_fallback");
        if old_fb_origin != new_fb_origin
            && settings.summary.fallback_credential_origin.is_none()
            && !matches!(fb_key_origin.as_str(), "missing" | "process_env" | "env")
        {
            settings.summary.fallback_credential_origin = old_fb_origin;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LegacyIcsDecision {
    /// Keep `settings.calendar_ics_url` as-is (already empty, temporarily shadowed by a
    /// launch-env override before any file value exists, or invalid/deferred).
    Keep,
    /// Safe to clear `settings.calendar_ics_url` without writing to secret storage because the
    /// persistent file store already holds either a saved URL or an explicit deletion tombstone.
    Clear,
    /// Migrate this normalized URL into secret storage, then clear `settings.calendar_ics_url`
    /// only after persistence succeeds.
    Migrate(String),
}

/// Distinguish all four credential states for `ORIS_CALENDAR_ICS_URL`:
/// 1. Persistent value (`file_value = Some(non_empty)`) -> clear legacy field, keep newer secret.
/// 2. Explicit deletion tombstone (`file_value = Some("")`) -> clear legacy field, NEVER resurrect.
/// 3. Temporary launch-env override (`has_process_env = true`, `file_value = None`) -> KEEP legacy
///    field untouched so removing the temporary env var later does not erase the original subscription.
/// 4. Never configured (`has_process_env = false`, `file_value = None`) -> migrate normalized URL.
pub(crate) fn decide_legacy_ics_migration(
    legacy_url: &str,
    has_process_env: bool,
    file_value: Option<&str>,
) -> LegacyIcsDecision {
    let legacy = legacy_url.trim();
    if legacy.is_empty() {
        return LegacyIcsDecision::Keep;
    }
    if file_value.is_some() {
        return LegacyIcsDecision::Clear;
    }
    if has_process_env {
        return LegacyIcsDecision::Keep;
    }
    match crate::integrations::calendar_ics::normalize_ics_url(legacy) {
        Ok(normalized) if !normalized.is_empty() => LegacyIcsDecision::Migrate(normalized),
        Ok(_) => LegacyIcsDecision::Clear,
        Err(_) => LegacyIcsDecision::Keep,
    }
}

/// Shared retryable migration helper invoked both on startup (`Core::new`) and during
/// `update_settings_locked` so both entry points follow the exact same 4-state decision table.
pub(crate) async fn resolve_legacy_calendar_ics(
    db: &Database,
    settings: &mut Settings,
    persist_clear: bool,
) {
    if settings.calendar_ics_url.trim().is_empty() {
        return;
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    if let Some(files) = db.files.as_ref() {
        let has_process_env = files.env.origin("ORIS_CALENDAR_ICS_URL") == Some("process_env");
        let file_value = files.env.file_value("ORIS_CALENDAR_ICS_URL");
        match decide_legacy_ics_migration(
            &settings.calendar_ics_url,
            has_process_env,
            file_value.as_deref(),
        ) {
            LegacyIcsDecision::Keep => {}
            LegacyIcsDecision::Clear => {
                if persist_clear {
                    let mut cleared = settings.clone();
                    cleared.calendar_ics_url.clear();
                    if db
                        .save_settings_intent(&cleared, None, false, false)
                        .await
                        .is_ok()
                    {
                        settings.calendar_ics_url.clear();
                    }
                } else {
                    settings.calendar_ics_url.clear();
                }
            }
            LegacyIcsDecision::Migrate(normalized) => {
                let next_settings = if persist_clear {
                    let mut cleared = settings.clone();
                    cleared.calendar_ics_url.clear();
                    Some(cleared)
                } else {
                    None
                };
                match db
                    .write_provider_with_settings(
                        "calendar_ics",
                        Some(normalized),
                        None,
                        next_settings,
                        None,
                    )
                    .await
                {
                    Ok(_) => {
                        settings.calendar_ics_url.clear();
                        log::info!("LEGACY_CALENDAR_ICS_MIGRATED");
                    }
                    Err(err) => {
                        log::warn!("LEGACY_CALENDAR_ICS_MIGRATION_DEFERRED reason={err}");
                    }
                }
            }
        }
        return;
    }
    let _ = (db, persist_clear);
}

pub struct Core {
    pub db: Database,
    pub executor: tokio::runtime::Handle,
    pub tasks: super::tasks::BackgroundTasks,
    stopping: std::sync::atomic::AtomicBool,
    // Settings cache persisted preferences; Runtime holds transient presence and playback state.
    pub settings: RwLock<Settings>,
    pub runtime: Mutex<Runtime>,
    pub sms_policy: Mutex<()>,
    pub player: speech::AudioPlayer,
    preview: Mutex<Option<(uuid::Uuid, speech::AudioPlayer)>>,
    pub host: Arc<dyn super::host::SessionHost>,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub resources: PathBuf,
    pub env_path: Option<PathBuf>,
    pub script_slots: Arc<Semaphore>,
    pub review_slots: Arc<Semaphore>,
    pub summary_slots: Arc<Semaphore>,
    pub mail_original_slots: Arc<Semaphore>,
    pub tray_changed: Notify,
    pub history_control: Mutex<()>,
    pub settings_control: Mutex<()>,
    // Serializes the latest requested mute value with the audio barrier commit.
    pub mute_intent: std::sync::Mutex<bool>,
    pub refresh_epoch: Arc<AtomicU64>,
    pub refresh_changed: Notify,
    pub presence_changed: Notify,
    pub delivery_wake: Notify,
    pub speech_inflight: std::sync::Mutex<HashMap<String, SpeechPrefetchRx>>,
    pub mail_interrupts: Arc<std::sync::Mutex<HashMap<String, std::net::TcpStream>>>,
}
impl Core {
    // Open saved data, recover unfinished jobs, and create shared services.
    pub async fn new(options: super::host::CoreOptions) -> Result<Arc<Self>, String> {
        options.validate()?;
        let super::host::CoreOptions {
            data_dir,
            resources,
            log_dir,
            env_path,
            host,
            import_legacy_credentials,
        } = options;
        #[cfg(all(windows, feature = "isolated-release"))]
        if import_legacy_credentials {
            return Err(
                "Windows legacy migration must be implemented and verified before cutover".into(),
            );
        }
        #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
        if crate::storage::recovery::receipt(&data_dir)?.is_some() {
            crate::storage::recovery::validate(&data_dir)?;
        }
        let db = Database::open(&data_dir.join("oris.sqlite"))?;
        #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
        if crate::storage::recovery::receipt(&data_dir)?.is_some() {
            db.enable_replay_fence(&data_dir).await?;
        }
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let db = db
            .with_files(&data_dir, crate::storage::env_file::global()?.clone())
            .await?;
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        {
            if import_legacy_credentials {
                let sources = db.sources().await?;
                let result = tokio::task::spawn_blocking(move || {
                    crate::storage::legacy_credentials::migrate_once(&sources, false)
                })
                .await;
                if !matches!(result, Ok(Ok(()))) {
                    log::warn!("LEGACY_MIGRATION_PENDING; no automatic authorization retry");
                }
                db.refresh_credential_bindings().await?;
            }
            // Reconcile imported values before workers or configuration drafts
            // can observe them. This reads the explicit file store only.
            db.provider_status().await?;
        }
        db.recover().await?;
        db.recover_scripts().await?;
        db.recover_reviews().await?;
        db.recover_external_batches().await?;
        db.recover_review_deliveries().await?;
        db.recover_mail_setups().await?;
        db.consolidate_notifications(None).await?;
        if db.unspoken_count().await? > 0 {
            db.begin_backlog().await?;
        }
        let mut settings = db.settings().await?;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        {
            config::validate_environment()?;
            db.migrate_minimax_credentials(&settings.speech).await?;
            if let Some(files) = db.files.as_ref() {
                if reconcile_credential_origins_with(
                    &mut settings,
                    secrets::get_secret_origin,
                    |k| files.env.file_value(k),
                ) {
                    let _ = db.save_settings_intent(&settings, None, false, false).await;
                }
            }
        }
        resolve_legacy_calendar_ics(&db, &mut settings, true).await;
        pin_legacy_origins_before_env_override(&mut settings);
        config::apply_environment(&mut settings);
        config::validate(&settings)?;
        db.reconcile_settings_revision().await?;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        db.provider_status().await?;
        native::set_ui_language(&settings.output_language);
        let mut runtime = Runtime {
            muted: settings.muted,
            history: super::history::HistoryLock::new(db.meta("history_password_hash").await?),
            ..Runtime::default()
        };
        // Enrollment is durable even when presence polling is disabled.
        match native::identity_profile_status() {
            Ok(samples) => {
                runtime.presence.enrolled = samples > 0;
                runtime.presence.identity_samples = samples;
            }
            Err(error) => runtime.presence.identity_storage_error = Some(error),
        }
        let player = speech::AudioPlayer::new()?;
        player.set_muted(settings.muted);
        let muted = settings.muted;
        let core = Arc::new(Self {
            db,
            executor: tokio::runtime::Handle::current(),
            tasks: Default::default(),
            stopping: std::sync::atomic::AtomicBool::new(false),
            settings: RwLock::new(settings),
            runtime: Mutex::new(runtime),
            sms_policy: Mutex::new(()),
            player,
            preview: Mutex::new(None),
            host,
            data_dir,
            log_dir,
            resources,
            env_path,
            review_slots: Arc::new(Semaphore::new(1)),
            summary_slots: Arc::new(Semaphore::new(2)),
            mail_original_slots: Arc::new(Semaphore::new(1)),
            script_slots: Arc::new(Semaphore::new(2)),
            tray_changed: Notify::new(),
            history_control: Mutex::new(()),
            settings_control: Mutex::new(()),
            mute_intent: std::sync::Mutex::new(muted),
            refresh_epoch: Arc::new(AtomicU64::new(0)),
            refresh_changed: Notify::new(),
            presence_changed: Notify::new(),
            delivery_wake: Notify::new(),
            speech_inflight: std::sync::Mutex::new(HashMap::new()),
            mail_interrupts: Arc::new(std::sync::Mutex::new(HashMap::new())),
        });
        core.bootstrap_sources().await?;
        let usage_db = core.db.clone();
        let usage_exec = core.executor.clone();
        services::set_usage_hook(Arc::new(move |record| {
            let db = usage_db.clone();
            usage_exec.spawn(async move {
                let _ = db
                    .record_usage(
                        record.provider,
                        record.kind,
                        record.input_chars,
                        record.output_chars,
                        record.tokens_in,
                        record.tokens_out,
                    )
                    .await;
            });
        }));
        crate::integrations::codex_hook::bootstrap(&core).await?;
        Ok(core)
    }
    #[cfg(test)]
    pub async fn new_for_test(dir: &std::path::Path) -> Arc<Self> {
        struct NoopHost;
        impl super::host::SessionHost for NoopHost {
            fn screen_locked(&self) -> bool {
                false
            }
            fn changed(&self) {}
            fn dispatch(&self, _task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
                Ok(())
            }
            fn replace_shortcuts(
                &self,
                _old: &ShortcutSettings,
                _new: &ShortcutSettings,
            ) -> Result<(), String> {
                Ok(())
            }
            fn set_autostart(&self, _enabled: bool) -> Result<(), String> {
                Ok(())
            }
            fn main_window_focused(&self) -> bool {
                false
            }
        }
        let db = Database::open(&dir.join("oris.sqlite")).unwrap();
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let db = {
            let env =
                crate::storage::env_file::EnvStore::open(dir, std::collections::BTreeMap::new())
                    .unwrap();
            db.with_files(dir, env).await.unwrap()
        };
        let settings = db.settings().await.unwrap();
        let player = speech::AudioPlayer::new().unwrap();
        let core = Arc::new(Self {
            db,
            executor: tokio::runtime::Handle::current(),
            tasks: Default::default(),
            stopping: std::sync::atomic::AtomicBool::new(false),
            settings: RwLock::new(settings),
            runtime: Mutex::new(Runtime::default()),
            sms_policy: Mutex::new(()),
            player,
            preview: Mutex::new(None),
            host: Arc::new(NoopHost),
            data_dir: dir.to_path_buf(),
            log_dir: dir.join("logs"),
            resources: dir.join("resources"),
            env_path: None,
            review_slots: Arc::new(Semaphore::new(1)),
            summary_slots: Arc::new(Semaphore::new(2)),
            mail_original_slots: Arc::new(Semaphore::new(1)),
            script_slots: Arc::new(Semaphore::new(2)),
            tray_changed: Notify::new(),
            history_control: Mutex::new(()),
            settings_control: Mutex::new(()),
            mute_intent: std::sync::Mutex::new(false),
            refresh_epoch: Arc::new(AtomicU64::new(0)),
            refresh_changed: Notify::new(),
            presence_changed: Notify::new(),
            delivery_wake: Notify::new(),
            speech_inflight: std::sync::Mutex::new(HashMap::new()),
            mail_interrupts: Arc::new(std::sync::Mutex::new(HashMap::new())),
        });
        core.bootstrap_sources().await.unwrap();
        core
    }
    // Register work with the Service task group so shutdown can cancel and drain it.
    pub fn spawn_background(
        &self,
        future: impl std::future::Future<Output = ()> + Send + 'static,
    ) -> tokio::task::JoinHandle<()> {
        self.tasks.spawn(&self.executor, future)
    }
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }
    fn read_managed_secret(&self, slot: &str) -> Result<Option<String>, String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if let Some(files) = self.db.files.as_ref() {
            let var = secrets::environment_name(slot).ok_or("未知凭据类型")?;
            return Ok(files.env.get(&var).filter(|v| !v.trim().is_empty()));
        }
        secrets::get_secret(slot)
    }
    /// Compute a synchronized fingerprint of the active primary + fallback summary provider
    /// configuration and keys under `settings_control`.
    pub(crate) async fn summary_auth_fingerprint(&self) -> String {
        let _control = self.settings_control.lock().await;
        let settings = self.settings.read().await.clone();
        services::summary_auth_fingerprint_with(&settings, |slot| self.read_managed_secret(slot))
    }
    /// Atomically snapshot a same-version `(summary settings, primary key, fallback pair,
    /// fingerprint)` immediately before sending an AI request. Holding `settings_control` for
    /// this brief read window guarantees a concurrent provider switch can never pair an old URL
    /// with a newly saved primary or fallback key.
    pub(crate) async fn snapshot_summary_auth(
        &self,
        expected_fingerprint: Option<&str>,
    ) -> Result<services::SummaryRequestAuth, crate::domain::summary_retry::SummaryFailure> {
        let _control = self.settings_control.lock().await;
        let settings = self.settings.read().await.clone();
        let auth =
            services::build_summary_request_auth(&settings, |slot| self.read_managed_secret(slot))?;
        if let Some(expected) = expected_fingerprint {
            if auth.fingerprint != expected {
                return Err(crate::domain::summary_retry::SummaryFailure::new(
                    crate::domain::summary_retry::FailureKind::Configuration,
                    "摘要服务、备用网关或密钥已改变，旧任务已停止",
                ));
            }
        }
        Ok(auth)
    }
    pub(crate) async fn snapshot_summary_fallback_test_auth(
        &self,
    ) -> Result<(SummarySettings, String, String), String> {
        let _control = self.settings_control.lock().await;
        let settings = self.settings.read().await.clone();
        let (temp, secret) =
            services::build_summary_fallback_test_auth(&settings.summary, |slot| {
                self.read_managed_secret(slot)
            })?;
        Ok((temp, secret, settings.output_language))
    }
    pub(crate) fn read_speech_secret(
        &self,
        settings: &Settings,
        slot: &str,
    ) -> Result<Option<String>, String> {
        if settings.speech.provider != "minimax" {
            return self.read_managed_secret(slot);
        }
        #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
        if self.db.files.is_some() {
            return self.db.minimax_secret(&settings.speech.base_url);
        }
        secrets::get_secret(&secrets::minimax_origin_slot(&settings.speech.base_url)?)
    }

    /// Compute a synchronized TTS account fingerprint under `settings_control`.
    pub(crate) async fn speech_account_fingerprint(&self) -> String {
        let _control = self.settings_control.lock().await;
        let settings = self.settings.read().await.clone();
        services::speech_account_fingerprint_with(&settings, |slot| {
            self.read_speech_secret(&settings, slot)
        })
    }
    /// Atomically snapshot a same-version `(settings, secret, account_fingerprint)` for TTS
    /// synthesis under `settings_control` so prefetch, foreground retry, and voice preview can
    /// never pair an old TTS/summary URL with a newly saved API key.
    pub(crate) async fn snapshot_speech_auth(
        &self,
    ) -> Result<services::SpeechRequestAuth, services::SpeechError> {
        let _control = self.settings_control.lock().await;
        let settings = self.settings.read().await.clone();
        services::build_speech_request_auth(&settings, |slot| {
            self.read_speech_secret(&settings, slot)
        })
    }
    pub(crate) async fn snapshot_speech_auth_with_transform<F>(
        &self,
        transform: F,
    ) -> Result<services::SpeechRequestAuth, services::SpeechError>
    where
        F: FnOnce(&mut Settings) -> Result<(), String>,
    {
        let _control = self.settings_control.lock().await;
        let mut settings = self.settings.read().await.clone();
        transform(&mut settings).map_err(services::SpeechError::config)?;
        services::build_speech_request_auth(&settings, |slot| {
            self.read_speech_secret(&settings, slot)
        })
    }
    pub async fn begin_shutdown(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.player.set_muted(true);
        self.player.stop_now();
        self.tasks.stop();
        let mut rt = self.runtime.lock().await;
        rt.stopping = true;
        rt.muted = true;
        rt.presence.locked = true;
        invalidate(&mut rt, "stopping", "后台正在停止");
        rt.history.lock();
        if let Some(permit) = rt.camera.permit.take() {
            permit.store(false, Ordering::SeqCst);
        }
        rt.camera.epoch = rt.camera.epoch.wrapping_add(1);
        rt.camera.auto_allowed = false;
        drop(rt);
        for stream in self
            .mail_interrupts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
        {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        native::set_sms_codes_allowed(false);
        self.changed();
    }
    // Runtime-only changes let clients refresh indicators without reloading message pages.
    pub fn runtime_changed(&self) {
        self.tray_changed.notify_one();
        self.delivery_wake.notify_one();
        self.host.runtime_changed();
    }
    // Content or configuration changes invalidate the broader workspace view.
    pub fn changed(&self) {
        self.tray_changed.notify_one();
        self.delivery_wake.notify_one();
        self.host.changed();
    }
    pub async fn finish_refresh(
        &self,
        id: &str,
        result: String,
        failed: bool,
        observed_epoch: u64,
    ) {
        let mut rt = self.runtime.lock().await;
        if self.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
            return;
        }
        if !rt.refresh.pending.remove(id) {
            return;
        }
        rt.refresh.results.insert(id.into(), result);
        if failed {
            rt.refresh.errors.insert(id.into());
        }
        rt.refresh.running = !rt.refresh.pending.is_empty();
        if !rt.refresh.running {
            rt.refresh.completed_at = Some(now_ms());
        }
        drop(rt);
        self.runtime_changed();
    }
    pub fn credentials_changed(&self, mail: bool) {
        if mail {
            self.refresh_epoch.fetch_add(1, Ordering::SeqCst);
            if let Ok(sockets) = self.mail_interrupts.lock() {
                for socket in sockets.values() {
                    let _ = socket.shutdown(std::net::Shutdown::Both);
                }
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
        if rt.refresh.running {
            return Ok(());
        }
        // Freeze the refresh generation under the same lock used by completions.
        // Persist the backlog before exposing a playable manual request.
        self.db.begin_backlog().await?;
        self.refresh_epoch.fetch_add(1, Ordering::SeqCst);
        rt.manual_batch = !rt.muted;
        rt.refresh.id = uuid::Uuid::new_v4().to_string();
        rt.refresh.completed_at = None;
        rt.refresh.errors.clear();
        rt.refresh.results.clear();
        rt.refresh.pending.clear();
        for source in sources.iter().filter(|s| s.enabled) {
            match source.kind.as_str() {
                "mail" | "sms" => {
                    rt.refresh.pending.insert(source.id.clone());
                }
                "notification" if notifications_enabled => {
                    rt.refresh.pending.insert(source.id.clone());
                }
                "notification" => {
                    rt.refresh
                        .results
                        .insert(source.id.clone(), "通知采集未开启".into());
                }
                "webhook" => {
                    rt.refresh
                        .results
                        .insert(source.id.clone(), "已检查接收队列，等待应用推送".into());
                }
                _ => {}
            }
        }
        rt.refresh.running = !rt.refresh.pending.is_empty();
        if !rt.refresh.running {
            rt.refresh.completed_at = Some(now_ms());
        }
        rt.refresh.started_at = Some(Instant::now());
        drop(rt);
        // Interrupt the actual IDLE socket, then let its single worker poll again.
        if let Ok(streams) = self.mail_interrupts.lock() {
            for stream in streams.values() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
        self.refresh_changed.notify_waiters();
        self.changed();
        Ok(())
    }
    // Pass source input to the transactional ingestion layer and notify clients only for new work.
    pub async fn ingest(
        self: &Arc<Self>,
        source: Source,
        input: Incoming,
        kind: &str,
        key: Option<String>,
    ) -> Result<Job, String> {
        if self.is_stopping() {
            return Err("Service is stopping".into());
        }
        if !source.enabled {
            return Err("来源已停用".into());
        }
        let merge = self.settings.read().await.merge_window_seconds;
        let (j, new) = self
            .db
            .ingest(source, input, kind.into(), key, merge)
            .await?;
        if new {
            self.changed();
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
    // Native presence edges have no enclosing database mutation; persist their
    // rule intents before execution, using one durable identity per observed edge.
    pub async fn fire(self: &Arc<Self>, event: &str, source_id: Option<String>, payload: Value) {
        if self
            .db
            .publish_automation_event(
                uuid::Uuid::new_v4().to_string(),
                event.into(),
                source_id,
                payload,
            )
            .await
            .is_err()
        {
            log::error!("AUTOMATION_INTENT_FAILED; detail=redacted");
        }
    }
}
