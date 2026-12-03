//! Native session shell. AppKit/Windows UI objects remain on their main thread.
use crate::{
    app::{core::Core, host::SessionHost, shortcuts},
    control::{events::Events, leases::Leases},
    domain::model::ShortcutSettings,
    platform::{launch::LaunchSpec, native, tray},
};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock, Weak,
    },
    time::Duration,
};
use tokio::sync::watch;

pub struct NativeHost {
    pub events: Arc<Events>,
    pub leases: Arc<Leases>,
    pub launch: LaunchSpec,
    pub shell_enabled: bool,
    pub stop: watch::Sender<bool>,
    core: OnceLock<Weak<Core>>,
    session_ready: AtomicBool,
    tray_ready: AtomicBool,
    shortcuts_ready: AtomicBool,
}
impl NativeHost {
    pub fn new(
        events: Arc<Events>,
        leases: Arc<Leases>,
        launch: LaunchSpec,
        shell_enabled: bool,
        stop: watch::Sender<bool>,
    ) -> Arc<Self> {
        Arc::new(Self {
            events,
            leases,
            launch,
            shell_enabled,
            stop,
            core: OnceLock::new(),
            session_ready: AtomicBool::new(false),
            tray_ready: AtomicBool::new(false),
            shortcuts_ready: AtomicBool::new(false),
        })
    }
    pub fn attach(&self, core: &Arc<Core>) {
        let _ = self.core.set(Arc::downgrade(core));
    }
    fn core(&self) -> Option<Arc<Core>> {
        self.core.get().and_then(Weak::upgrade)
    }
    fn action(self: &Arc<Self>, action: tray::Action) {
        let Some(core) = self.core() else {
            return;
        };
        if core.is_stopping() {
            return;
        }
        if matches!(action, tray::Action::Stop) {
            let stop = self.stop.clone();
            core.executor.clone().spawn(async move {
                core.begin_shutdown().await;
                let _ = stop.send(true);
            });
            return;
        }
        let host = self.clone();
        core.clone().spawn_background(async move {
            let result = match action {
                tray::Action::Open => {
                    let launch = host.launch.clone();
                    tokio::task::spawn_blocking(move || launch.open_gui())
                        .await
                        .unwrap_or_else(|_| Err("GUI launch task failed".into()))
                }
                tray::Action::Check => {
                    if native::session_blocked() {
                        Err("User session is inactive".into())
                    } else {
                        core.check_and_speak().await
                    }
                }
                tray::Action::Pause => core.toggle_playback_pause().await,
                tray::Action::Skip => core.player_action("skip").await,
                tray::Action::ReplayLast => {
                    if native::session_blocked() {
                        Err("User session is inactive".into())
                    } else {
                        core.replay_last_spoken().await
                    }
                }
                tray::Action::Mute => core.toggle_muted().await,
                tray::Action::Mute30m => core.mute_for_minutes(30).await,
                tray::Action::Mute1h => core.mute_for_minutes(60).await,
                tray::Action::MuteToday => core.mute_until_end_of_day().await,
                tray::Action::Stop => {
                    core.begin_shutdown().await;
                    let _ = host.stop.send(true);
                    Ok(())
                }
            };
            if let Err(error) = result {
                log::warn!(
                    "NATIVE_ACTION_FAILED category={}",
                    crate::app::diagnostics::category(&error)
                );
                core.runtime.lock().await.host_errors.insert(
                    "action".into(),
                    "Native action could not complete; inspect its configuration".into(),
                );
                core.runtime_changed();
            }
        });
    }
    pub fn start(self: &Arc<Self>, core: &Arc<Core>) {
        let callback_host = self.clone();
        let _ = self.dispatch(Box::new(move || install_reopen_handler(&callback_host)));
        if !self.shell_enabled {
            return;
        }
        let host = self.clone();
        let owned = core.clone();
        core.spawn_background(async move{
            let settings=owned.settings.read().await.clone();let weak=Arc::downgrade(&host);let result_host=host.clone();
            let _=host.dispatch(Box::new(move||{
                let tray_callback=weak.clone();let tray=tray::initialize(&settings.output_language,!result_host.launch.installed,Arc::new(move|action|{if let Some(host)=tray_callback.upgrade(){host.action(action);}}));
                result_host.tray_ready.store(tray.is_ok(),Ordering::SeqCst);
                let callback=weak.clone();let shortcut=shortcuts::initialize(Arc::new(move|action|{if let Some(host)=callback.upgrade(){host.action(match action{shortcuts::Action::Check=>tray::Action::Check,shortcuts::Action::Mute=>tray::Action::Mute,shortcuts::Action::TogglePause=>tray::Action::Pause,shortcuts::Action::Skip=>tray::Action::Skip,shortcuts::Action::ReplayLast=>tray::Action::ReplayLast});}})).and_then(|_|shortcuts::replace(shortcuts::bindings(&settings.shortcuts)?).map(|_|()));
                result_host.shortcuts_ready.store(shortcut.is_ok(),Ordering::SeqCst);
                if let Some(core)=result_host.core(){let executor=core.executor.clone();executor.spawn(async move{let mut rt=core.runtime.lock().await;if tray.is_err(){rt.host_errors.insert("tray".into(),"Status icon unavailable".into());}
                if let Err(error)=shortcut{rt.shortcut_error=Some(error);rt.host_errors.insert("shortcuts".into(),"Native shortcuts unavailable".into());}drop(rt);core.runtime_changed();});}
            }));
            loop {
                if owned.is_stopping(){break;}
                let settings=owned.settings.read().await.clone();
                let count=owned.db.unspoken_count().await.unwrap_or(0);
                let rt=owned.runtime.lock().await;
                let now=crate::domain::model::now_ms();
                let temp_muted=crate::storage::config::temp_mute_active(&settings,now);
                let muted=rt.muted||settings.muted||temp_muted;
                let active_playback=rt.playback.job_id.is_some();
                let paused=rt.user_paused||rt.playback.status=="paused";
                let block=crate::app::core::automatic_block_reason(&settings,&rt);
                let status_line=if settings.output_language=="en"{
                    if temp_muted{"Temporarily muted".into()}
                    else if muted{"Muted".into()}
                    else if active_playback&&!paused{"Speaking".into()}
                    else if paused{"Paused".into()}
                    else if block.is_some(){"Holding speech".into()}
                    else if count>0{format!("Ready · {count} pending")}
                    else{"Ready".into()}
                } else {
                    if temp_muted{"状态：临时静音中".into()}
                    else if muted{"状态：已静音".into()}
                    else if active_playback&&!paused{"状态：播报中".into()}
                    else if paused{"状态：已暂停".into()}
                    else if let Some(reason)=block{format!("状态：{reason}")}
                    else if count>0{format!("状态：在场 · {count} 条待播")}
                    else{"状态：在场".into()}
                };
                drop(rt);
                let tray_status=tray::TrayStatus{language:settings.output_language,count,status_line,active_playback,paused,muted};
                let current=host.clone();
                let _=host.dispatch(Box::new(move||{if current.tray_ready.load(Ordering::SeqCst)&&tray::update(tray_status).is_err(){log::warn!("TRAY_UPDATE_FAILED; detail=redacted");}}));
                tokio::select!{_=owned.tray_changed.notified()=>{},_=tokio::time::sleep(Duration::from_secs(1))=>{}}
            }
        });
    }
    pub fn shutdown(&self) {
        #[cfg(target_os = "macos")]
        {
            let _ = self.dispatch(Box::new(|| {
                native::hide_caption();
                native::set_caption_action_callback(None);
                shortcuts::shutdown();
                tray::shutdown();
            }));
        }
        #[cfg(windows)]
        {
            native::hide_caption();
            native::hide_code_alert();
            native::set_caption_action_callback(None);
            unsafe {
                super::windows::ffi::oris_win_restore_all_media_ducks();
            }
            if super::windows_session::stop().is_err() {
                log::error!("NATIVE_LOOP_STOP_FAILED; detail=redacted");
            }
        }
    }
}
#[cfg(any(target_os = "macos", target_os = "windows"))]
static SESSION_HOST: OnceLock<Weak<NativeHost>> = OnceLock::new();
#[cfg(target_os = "macos")]
extern "C" fn application_action(action: i32) {
    if let Some(host) = SESSION_HOST.get().and_then(Weak::upgrade) {
        host.action(if action == 1 {
            tray::Action::Open
        } else {
            tray::Action::Stop
        });
    }
}
#[cfg(any(target_os = "macos", target_os = "windows"))]
extern "C" fn caption_action(raw_action: *const std::ffi::c_char, raw_id: *const std::ffi::c_char) {
    if raw_action.is_null() || raw_id.is_null() {
        return;
    }
    let Ok(action) = unsafe { std::ffi::CStr::from_ptr(raw_action) }.to_str() else {
        return;
    };
    let Ok(id) = unsafe { std::ffi::CStr::from_ptr(raw_id) }.to_str() else {
        return;
    };
    let action = action.to_owned();
    let id = id.to_owned();
    let Some(host) = SESSION_HOST.get().and_then(Weak::upgrade) else {
        return;
    };
    let Some(core) = host.core() else {
        return;
    };
    if core.is_stopping() {
        return;
    }
    core.clone().spawn_background(async move {
        if action == "choose-reminder-time" && !native::session_blocked() {
            core.runtime.lock().await.caption_time_picker =
                Some((id.clone(), uuid::Uuid::new_v4().to_string()));
            core.changed();
            if core.host.open_gui().is_err() {
                log::warn!("CAPTION_PICKER_OPEN_FAILED");
            }
            return;
        }
        if let Some(at) = action
            .strip_prefix("remind:")
            .and_then(|value| value.parse().ok())
        {
            if native::session_blocked() {
                return;
            }
            if core.remind_from_caption(&id, at).await.is_err() {
                log::warn!("CAPTION_REMINDER_FAILED");
            }
            return;
        }
        let (active_caption, active_audio) = {
            let mut rt = core.runtime.lock().await;
            let active_caption = rt.caption_job_id.as_deref() == Some(id.as_str());
            let active_audio = rt.playback.job_id.as_deref() == Some(id.as_str());
            if active_caption {
                rt.caption_job_id = None;
            }
            (active_caption, active_audio)
        };
        let was_subtitle_only = active_caption && !active_audio;
        match action.as_str() {
            "skip" if active_audio || active_caption => {
                let _ = core.stop_if_active(&id).await;
                let _ = core.job_action(id, "skip".into(), false).await;
            }
            "handled" => {
                let _ = core.job_action(id, "handled".into(), false).await;
            }
            "snooze" => {
                let _ = core.job_action(id, "snooze".into(), false).await;
            }
            "close" => {
                if active_caption {
                    native::hide_caption();
                }
                if was_subtitle_only {
                    let _ = core.db.complete_job(&id).await;
                    core.changed();
                }
            }
            _ => {}
        }
    });
}
#[cfg(target_os = "macos")]
fn install_reopen_handler(host: &Arc<NativeHost>) {
    let _ = SESSION_HOST.set(Arc::downgrade(host));
    unsafe {
        native::ffi::oris_session_set_actions(Some(application_action));
    }
    native::set_caption_action_callback(Some(caption_action));
    host.session_ready.store(true, Ordering::SeqCst);
}

#[cfg(windows)]
fn install_reopen_handler(host: &Arc<NativeHost>) {
    let _ = SESSION_HOST.set(Arc::downgrade(host));
    native::set_caption_action_callback(Some(caption_action));
    let weak = Arc::downgrade(host);
    let result = super::windows_session::set_end_action(Arc::new(move || {
        if let Some(host) = weak.upgrade() {
            if let Some(core) = host.core() {
                core.player.stop_now();
            }
            native::hide_caption();
            native::hide_code_alert();
            unsafe {
                super::windows::ffi::oris_win_restore_all_media_ducks();
            }
            host.action(tray::Action::Stop);
        }
    }));
    host.session_ready.store(result.is_ok(), Ordering::SeqCst);
}
fn parent_pid() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        Some(unsafe { libc::getppid() } as u32)
    }
    #[cfg(windows)]
    {
        None
    }
}
fn on_main() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe { libc::pthread_main_np() != 0 }
    }
    #[cfg(windows)]
    {
        super::windows_session::on_main()
    }
}

impl SessionHost for NativeHost {
    fn changed(&self) {
        self.events.invalidate("workspace");
    }
    fn runtime_changed(&self) {
        self.events.invalidate("runtime");
    }
    fn status(&self) -> Value {
        let status = json!({"pid":std::process::id(),"parent_pid":parent_pid(),"session_ready":self.session_ready.load(Ordering::SeqCst),"native_shell_enabled":self.shell_enabled,"tray_ready":self.tray_ready.load(Ordering::SeqCst),"shortcuts_ready":self.shortcuts_ready.load(Ordering::SeqCst),"installed":self.launch.installed});
        #[cfg(windows)]
        {
            let mut status = status;
            let snapshot = native::snapshot();
            status["session_observer_active"] = snapshot["session_observer_active"].clone();
            status["session_blocked"] = json!(native::session_blocked());
            return status;
        }
        #[cfg(not(windows))]
        status
    }
    fn dispatch(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        #[cfg(windows)]
        {
            super::windows_session::dispatch(task)
        }
        #[cfg(target_os = "macos")]
        {
            extern "C" fn execute(pointer: *mut std::ffi::c_void) {
                let task = unsafe { Box::from_raw(pointer.cast::<Box<dyn FnOnce() + Send>>()) };
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)).is_err() {
                    log::error!("NATIVE_MAIN_TASK_PANIC; payload=redacted");
                }
            }
            unsafe {
                native::ffi::oris_session_dispatch(execute, Box::into_raw(Box::new(task)).cast());
            }
            Ok(())
        }
    }
    fn replace_shortcuts(
        &self,
        _old: &ShortcutSettings,
        new: &ShortcutSettings,
    ) -> Result<(), String> {
        if !self.shell_enabled {
            return Err("Native desktop controls are disabled for this fixture".into());
        }
        let keys = shortcuts::bindings(new)?;
        if on_main() {
            return shortcuts::replace(keys).map(|_| ());
        }
        let (sender, receiver) = std::sync::mpsc::sync_channel(0);
        self.dispatch(Box::new(move || {
            let result = shortcuts::replace(keys);
            let rollback = result.as_ref().ok().cloned();
            if sender.send(result.map(|_| ())).is_err() {
                if let Some(previous) = rollback {
                    if shortcuts::replace(previous).is_err() {
                        log::error!("SHORTCUT_COMPENSATION_FAILED; detail=redacted");
                    }
                }
            }
        }))?;
        tokio::task::block_in_place(|| receiver.recv_timeout(Duration::from_secs(3)))
            .map_err(|_| "Native shortcut update timed out; previous bindings retained")?
    }
    fn set_autostart(&self, enabled: bool) -> Result<(), String> {
        tokio::task::block_in_place(|| crate::platform::supervisor::set(&self.launch, enabled))
    }
    fn open_gui(&self) -> Result<(), String> {
        tokio::task::block_in_place(|| self.launch.open_gui())
    }
    fn main_window_focused(&self) -> bool {
        self.leases.focused()
    }
}
