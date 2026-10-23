//! GUI process: window lifecycle and a private Rust-to-Service bridge only.
use crate::{
    app::{
        commands,
        gui_client::{GuiClient, WindowState},
    },
    storage,
};
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{path::PathBuf, sync::Arc};
#[cfg(target_os = "macos")]
use tauri::Emitter;
use tauri::Manager;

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
            commands::delete_source,
            commands::submit_speech,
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
            commands::open_external_link,
            commands::open_minimax_console
        ])
        .setup(|app| {
            #[cfg(all(windows, feature = "isolated-release"))]
            let data = crate::platform::windows_discovery::client_directory(
                std::env::var_os("ORIS_SERVICE_DATA_DIR").map(PathBuf::from),
            )
            .map_err(std::io::Error::other)?;
            #[cfg(not(all(windows, feature = "isolated-release")))]
            let data = match std::env::var_os("ORIS_SERVICE_DATA_DIR") {
                Some(path) => PathBuf::from(path),
                None => storage::paths::data_dir(app.handle()).map_err(std::io::Error::other)?,
            };
            if !data.is_absolute() {
                return Err("Service connection path must be absolute".into());
            }
            let client = GuiClient::new(data);
            if let Some(window) = app.get_webview_window("main") {
                client.window(WindowState {
                    visible: window.is_visible().unwrap_or(false),
                    focused: window.is_focused().unwrap_or(false),
                    minimized: window.is_minimized().unwrap_or(true),
                });
            }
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
            }
            if let Some(client) = window.try_state::<Arc<GuiClient>>() {
                let client = client.inner().clone();
                let closing = matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                );
                client.window(WindowState {
                    visible: !closing && window.is_visible().unwrap_or(false),
                    focused: !closing && window.is_focused().unwrap_or(false),
                    minimized: window.is_minimized().unwrap_or(true),
                });
                tauri::async_runtime::spawn(async move {
                    let _ = client.heartbeat().await;
                });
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
    app.run(move |_handle, _event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = _event {
            if let Some(window) = _handle.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::ExitRequested {
            code: None, api, ..
        } = _event
        {
            api.prevent_exit();
            if quitting.swap(true, Ordering::SeqCst) {
                return;
            }
            let handle = _handle.clone();
            let quitting = quitting.clone();
            let directory = handle.state::<Arc<GuiClient>>().data_dir.clone();
            tauri::async_runtime::spawn(async move {
                match crate::control::lifecycle::stop(&directory).await {
                    Ok(_) => handle.exit(0),
                    Err(error) => {
                        quitting.store(false, Ordering::SeqCst);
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
