// Connect Rust commands, the menu bar, and background workers to Tauri.
mod app;
mod domain;
mod integrations;
mod platform;
mod storage;

use crate::{
    app::{commands, core, scheduler},
    integrations::api,
    platform::native,
    storage::config,
};

use std::sync::Arc;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let env_path = config::load_environment();
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(app::shortcuts::plugin())
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::set_muted,
            commands::check_and_speak,
            commands::configure_history_password,
            commands::unlock_history,
            commands::lock_history,
            commands::unlock_history_face,
            commands::get_notification_apps,
            commands::submit_sample,
            commands::get_permissions,
            commands::get_camera_devices,
            commands::start_camera_preview,
            commands::get_camera_frame,
            commands::stop_camera_preview,
            commands::update_settings,
            commands::save_secret,
            commands::authorize_secret,
            commands::create_source,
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
            commands::get_output_devices
        ])
        .setup(move |app| {
            native::initialize();
            let core = tauri::async_runtime::block_on(core::Core::new(
                app.handle().clone(),
                env_path.clone(),
            ))
            .map_err(std::io::Error::other)?;
            #[cfg(target_os = "macos")]
            app.set_dock_visibility(tauri::async_runtime::block_on(async {
                core.settings.read().await.show_in_dock
            }));
            app.manage(core.clone());
            let bindings = tauri::async_runtime::block_on(async { core.settings.read().await.shortcuts.clone() });
            if let Err(error) = app::shortcuts::replace(app.handle(), &domain::model::ShortcutSettings::default(), &bindings) {
                tauri::async_runtime::block_on(async { core.runtime.lock().await.shortcut_error = Some(error); });
            }
            core::register_system_callback(&core);
            let show = MenuItem::with_id(app, "show", "打开 ORIS", true, None::<&str>)?;
            let pause = MenuItem::with_id(app, "pause", "静音 / 恢复播报", true, None::<&str>)?;
            let check = MenuItem::with_id(app, "check", "检查消息并播报", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出 ORIS", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &check, &pause, &quit])?;
            let tray = TrayIconBuilder::with_id("oris")
                // A separate alpha-only mark lets macOS choose the menu-bar color.
                .icon(tauri::include_image!("icons/tray/36x36.png"))
                .icon_as_template(true)
                .menu(&menu)
                .tooltip("ORIS Desktop")
                .on_tray_icon_event(|tray, event| {
                    if matches!(
                        event,
                        TrayIconEvent::Click {
                            button_state: MouseButtonState::Down,
                            ..
                        }
                    ) {
                        tray.app_handle()
                            .state::<Arc<core::Core>>()
                            .request_interaction_verification();
                    }
                })
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "pause" => {
                        let core = app.state::<Arc<core::Core>>().inner().clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = core.toggle_muted().await;
                        });
                    }
                    "check" => {
                        let core = app.state::<Arc<core::Core>>().inner().clone();
                        tauri::async_runtime::spawn(async move { let _ = core.check_and_speak().await; });
                    }
                    "quit" => app.exit(0),
                    _ => {}
                });
            let tray = tray.build(app)?;
            platform::tray::start(core.clone(), tray);
            // Each worker checks only its own capabilities; reception stays independent.
            scheduler::start(core.clone());
            tauri::async_runtime::spawn(api::supervise(core));
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Focused(true)) {
                if let Some(core) = window.try_state::<Arc<core::Core>>() {
                    core.request_interaction_verification();
                }
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // Closing the window keeps the menu-bar app alive. The Quit action exits it.
                let _ = platform::camera::stop_preview(None);
                if let Some(core) = window.try_state::<Arc<core::Core>>() {
                    let core = core.inner().clone();
                    tauri::async_runtime::spawn(async move { core.lock_history().await; });
                }
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("Could not start ORIS Desktop");
}
