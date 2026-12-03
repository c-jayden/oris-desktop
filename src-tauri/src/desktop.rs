//! GUI process: window lifecycle and a private Rust-to-Service bridge only.
use crate::app::{
    commands,
    gui_client::{GuiClient, WindowState},
};
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{path::PathBuf, sync::Arc};
#[cfg(target_os = "macos")]
use tauri::Emitter;
use tauri::Manager;

/// On macOS:
/// - When `show_when_closed` ("在 Dock 中显示") is true, always stay visible in the Dock
///   whether the main window is foreground, background, or closed.
/// - When `show_when_closed` is false, remain visible in the Dock while the main window is
///   open (foreground or background), and hide from the Dock only after the window is closed.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn effective_dock_visible(show_when_closed: bool, window_open: bool) -> bool {
    show_when_closed || window_open
}

#[cfg(target_os = "macos")]
pub(crate) struct DockPolicy {
    show_when_closed: AtomicBool,
    window_open: AtomicBool,
}

#[cfg(target_os = "macos")]
impl DockPolicy {
    pub(crate) fn new(window_open: bool) -> Arc<Self> {
        Arc::new(Self {
            show_when_closed: AtomicBool::new(true),
            window_open: AtomicBool::new(window_open),
        })
    }

    pub(crate) fn effective_visible(&self) -> bool {
        effective_dock_visible(
            self.show_when_closed.load(Ordering::SeqCst),
            self.window_open.load(Ordering::SeqCst),
        )
    }

    pub(crate) fn set_show_when_closed(&self, show: bool, handle: &tauri::AppHandle) {
        self.show_when_closed.store(show, Ordering::SeqCst);
        self.sync(handle);
    }

    pub(crate) fn set_window_open(&self, open: bool, handle: &tauri::AppHandle) {
        self.window_open.store(open, Ordering::SeqCst);
        self.sync(handle);
    }

    pub(crate) fn ensure_window_open(&self, handle: &tauri::AppHandle) {
        if !self.window_open.swap(true, Ordering::SeqCst) {
            self.sync(handle);
        }
    }

    pub(crate) fn sync(&self, handle: &tauri::AppHandle) {
        let visible = self.effective_visible();
        let _ = handle.set_dock_visibility(visible);
        if !visible {
            // Tao ignores hide requests for ~1s after showing the Dock icon; re-apply once
            // if the main window is still closed and the preference is still off.
            let handle = handle.clone();
            if let Some(policy) = handle
                .try_state::<Arc<DockPolicy>>()
                .map(|s| s.inner().clone())
            {
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
                    if !policy.effective_visible() {
                        let _ = handle.set_dock_visibility(false);
                    }
                });
            }
        }
    }
}

fn application_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}
pub fn identity() -> serde_json::Value {
    let context = application_context();
    let mut identity = crate::runtime_identity("client");
    identity["identifier"] = serde_json::json!(context.config().identifier);
    identity["frontend_embedded"] = serde_json::json!(
        !tauri::is_dev()
            && context
                .assets()
                .get(&tauri::utils::assets::AssetKey::from("index.html"))
                .is_some()
    );
    identity
}

pub fn run() {
    let result = tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::get_messages,
            commands::get_message_detail,
            commands::get_message_events,
            commands::get_message_text,
            commands::get_automation_run,
            commands::mail_setup,
            commands::plan_mail_review,
            commands::start_mail_review,
            commands::enqueue_mail_review_summary,
            commands::replay_mail_review_summary,
            commands::get_mail_reviews,
            commands::reuse_mail_review_results,
            commands::get_mail_review_items,
            commands::get_mail_review_body,
            commands::get_mail_original,
            commands::recover_mail_summary,
            commands::retry_full_translation,
            commands::get_summary_evidence,
            commands::prepare_reading_points,
            commands::cancel_mail_review,
            commands::remove_secret,
            commands::open_logs_folder,
            commands::open_config_folder,
            commands::clear_environment_override,
            commands::adopt_legacy_theme,
            commands::migrate_legacy_credentials,
            commands::report_operation_failure,
            commands::set_muted,
            commands::check_and_speak,
            commands::configure_history_password,
            commands::unlock_history,
            commands::lock_history,
            commands::unlock_history_face,
            commands::get_notification_apps,
            commands::get_automation_runs,
            commands::save_notification_apps,
            commands::recheck_notifications,
            commands::submit_sample,
            commands::get_permissions,
            commands::get_camera_devices,
            commands::start_camera_preview,
            commands::get_camera_frame,
            commands::stop_camera_preview,
            commands::update_settings,
            commands::save_secret,
            commands::save_secret_revision,
            commands::remove_secret_revision,
            commands::authorize_secret,
            commands::create_source,
            commands::recheck_sms,
            commands::save_source,
            commands::rotate_source_token,
            commands::get_source_token,
            commands::delete_source,
            commands::submit_speech,
            commands::create_reminder,
            commands::get_reminders,
            commands::get_reminder_plans,
            commands::preview_reminder_batch,
            commands::preview_reminders_from_text,
            commands::create_reminder_batch,
            commands::reminder_plan_action,
            commands::update_reminder_plan,
            commands::job_action,
            commands::player_action,
            commands::presence_action,
            commands::test_connection,
            commands::save_automation,
            commands::choose_script,
            commands::delete_automation,
            commands::clear_history,
            commands::get_output_devices,
            commands::get_available_voices,
            commands::save_sms_topics,
            commands::paste_into_key_field,
            commands::open_external_link,
            commands::open_minimax_console,
            commands::set_dock_preference
        ])
        .on_menu_event(|handle, event| {
            #[cfg(target_os = "macos")]
            if event.id().as_ref() == "quit-oris" {
                handle.exit(0);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (handle, event);
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                use tauri::menu::{Menu, MenuItem};
                let menu = Menu::default(app.handle())?;
                let items = menu.items()?;
                let app_menu = items
                    .first()
                    .and_then(|item| item.as_submenu())
                    .ok_or("Native application menu is unavailable")?;
                // Tauri's default macOS app menu ends with the native terminate:
                // item, which bypasses ExitRequested. Keep its other standard items.
                let index = app_menu
                    .items()?
                    .len()
                    .checked_sub(1)
                    .ok_or("Native application menu is empty")?;
                app_menu.remove_at(index)?;
                app_menu.append(&MenuItem::with_id(
                    app,
                    "quit-oris",
                    "Quit ORIS",
                    true,
                    Some("CmdOrCtrl+Q"),
                )?)?;
                app.set_menu(menu)?;
            }
            #[cfg(all(windows, feature = "isolated-release"))]
            let data = crate::platform::windows_discovery::client_directory(
                std::env::var_os("ORIS_SERVICE_DATA_DIR").map(PathBuf::from),
            )
            .map_err(std::io::Error::other)?;
            #[cfg(not(all(windows, feature = "isolated-release")))]
            let data = match std::env::var_os("ORIS_SERVICE_DATA_DIR") {
                Some(path) => PathBuf::from(path),
                None => {
                    crate::storage::paths::data_dir(app.handle()).map_err(std::io::Error::other)?
                }
            };
            if !data.is_absolute() {
                return Err("Service connection path must be absolute".into());
            }
            let client = GuiClient::new(data);
            #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
            let initial_visible = if let Some(window) = app.get_webview_window("main") {
                let visible = window.is_visible().unwrap_or(true);
                client.window(WindowState {
                    visible,
                    focused: window.is_focused().unwrap_or(false),
                    minimized: window.is_minimized().unwrap_or(true),
                });
                visible
            } else {
                true
            };
            #[cfg(target_os = "macos")]
            app.manage(DockPolicy::new(initial_visible));
            app.manage(client.clone());
            client.start(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            // Closing the window leaves background delivery running. Quit is an
            // explicit application action handled by the event loop below.
            #[cfg(target_os = "macos")]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                if let Some(dock) = window.try_state::<Arc<DockPolicy>>() {
                    dock.set_window_open(false, window.app_handle());
                }
            }
            #[cfg(target_os = "macos")]
            if matches!(event, tauri::WindowEvent::Focused(true))
                && window.is_visible().unwrap_or(false)
            {
                if let Some(dock) = window.try_state::<Arc<DockPolicy>>() {
                    dock.ensure_window_open(window.app_handle());
                }
            }
            if let Some(client) = window.try_state::<Arc<GuiClient>>() {
                let client = client.inner().clone();
                let closing = matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                );
                let changed = client.window(WindowState {
                    visible: !closing && window.is_visible().unwrap_or(false),
                    focused: !closing && window.is_focused().unwrap_or(false),
                    minimized: window.is_minimized().unwrap_or(true),
                });
                if changed {
                    tauri::async_runtime::spawn(async move {
                        let _ = client.heartbeat().await;
                    });
                }
            }
        })
        .build(application_context());
    let app = match result {
        Ok(app) => app,
        Err(_) => {
            eprintln!("ORIS GUI failed to start; details redacted");
            return;
        }
    };
    #[cfg(target_os = "macos")]
    let quitting = Arc::new(AtomicBool::new(false));
    #[cfg(target_os = "macos")]
    let quit_confirmed = Arc::new(AtomicBool::new(false));
    app.run(move |_handle, _event| {
        // OS-level termination (for example the Dock's Quit action) bypasses
        // ExitRequested too. Finish the same bounded graceful stop before exit.
        #[cfg(target_os = "macos")]
        if matches!(_event, tauri::RunEvent::Exit) && !quit_confirmed.load(Ordering::SeqCst) {
            let directory = _handle.state::<Arc<GuiClient>>().data_dir.clone();
            if tauri::async_runtime::block_on(crate::control::lifecycle::stop(&directory)).is_err()
            {
                log::error!("Service stop could not be confirmed during OS termination");
            }
        }
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = _event {
            if let Some(dock) = _handle.try_state::<Arc<DockPolicy>>() {
                dock.set_window_open(true, _handle);
            }
            if let Some(window) = _handle.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::ExitRequested { api, .. } = _event {
            if quit_confirmed.load(Ordering::SeqCst) {
                return;
            }
            api.prevent_exit();
            if quitting.swap(true, Ordering::SeqCst) {
                return;
            }
            let handle = _handle.clone();
            let quitting = quitting.clone();
            let quit_confirmed = quit_confirmed.clone();
            let directory = handle.state::<Arc<GuiClient>>().data_dir.clone();
            tauri::async_runtime::spawn(async move {
                match crate::control::lifecycle::stop(&directory).await {
                    Ok(_) => {
                        quit_confirmed.store(true, Ordering::SeqCst);
                        handle.exit(0);
                    }
                    Err(error) => {
                        quitting.store(false, Ordering::SeqCst);
                        if let Some(dock) = handle.try_state::<Arc<DockPolicy>>() {
                            dock.set_window_open(true, &handle);
                        }
                        if let Some(window) = handle.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                        let _ = handle.emit("oris:quit-failed", error);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::effective_dock_visible;

    #[test]
    fn dock_visibility_stays_on_while_window_is_open_and_hides_only_when_closed() {
        // Show in Dock ON: always visible whether window is open (fg/bg) or closed.
        assert!(effective_dock_visible(true, true));
        assert!(effective_dock_visible(true, false));

        // Show in Dock OFF: visible whenever the window is open (fg/bg); hidden only when closed.
        assert!(effective_dock_visible(false, true));
        assert!(!effective_dock_visible(false, false));
    }
}
