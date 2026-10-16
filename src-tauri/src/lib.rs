// Connect Rust commands, the menu bar, and background workers to Tauri.
mod app;
mod domain;
mod integrations;
mod platform;
mod storage;
mod instance;

use crate::{
    app::{commands, core, scheduler},
    integrations::api,
    platform::native,
};

use std::sync::Arc;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    unsafe { libc::umask(0o077); }
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    let storage = match storage::paths::home().and_then(|home| storage::migration::prepare(&home)) {
        Ok(storage) => storage,
        Err(error) => {
            eprintln!("ORIS startup stopped: {error}");
            // A launch from Finder has no terminal. Explain why startup was safely refused.
            let _ = std::process::Command::new("/usr/bin/osascript").args([
                "-e", "on run argv\ndisplay alert \"ORIS 暂未启动\" message (item 1 of argv) as warning\nend run",
                &error,
            ]).status();
            return;
        }
    };
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    let env_path = {
        let process = std::env::vars().filter(|(key, _)| key.starts_with("ORIS_")).collect();
        let environment = storage::env_file::EnvStore::open(&storage.directory, process)
            .and_then(storage::env_file::install);
        if let Err(error) = environment {
            eprintln!("ORIS environment initialization failed (contents redacted)");
            let _ = std::process::Command::new("/usr/bin/osascript").args([
                "-e", "on run argv\ndisplay alert \"ORIS 配置未载入\" message (item 1 of argv) as warning\nend run", &error,
            ]).status();
            return;
        }
        Some(storage.directory.join(".env"))
    };
    #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
    let env_path = storage::config::load_environment();
    let log_builder = tauri_plugin_log::Builder::default().level(log::LevelFilter::Info)
        .max_file_size(2 * 1024 * 1024)
        .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(3))
        .timezone_strategy(tauri_plugin_log::TimezoneStrategy::UseLocal)
        .filter(|metadata| metadata.target().starts_with("oris_desktop_lib"))
        .format(|out, message, record| out.finish(format_args!("[{}][{}][{}] {}", chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true), record.level(), record.target(), message)));
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    let log_builder = {
        let logs = storage.directory.join("logs");
        if storage::private_files::directory(&logs).is_err() { eprintln!("ORIS log directory unavailable"); return; }
        log_builder.targets([
            tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Folder { path: logs.clone(), file_name: Some("oris".into()) }),
            tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Folder { path: logs, file_name: Some("oris-errors".into()) }).filter(|metadata| metadata.level() <= log::Level::Warn),
        ])
    };
    let result = tauri::Builder::default()
        .plugin(log_builder.build())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(app::shortcuts::plugin())
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::mail_setup,
            commands::plan_mail_review,
            commands::start_mail_review,
            commands::enqueue_mail_review_summary,
            commands::replay_mail_review_summary,
            commands::get_mail_reviews,
            commands::reuse_mail_review_results,
            commands::get_mail_review_items,
            commands::get_mail_review_body,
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
            commands::open_minimax_console
        ])
        .setup(move |app| {
            #[cfg(all(target_os = "macos", feature = "isolated-release"))]
            {
                if app.config().identifier != instance::IDENTIFIER {
                    return Err("Standalone release requires the isolated bundle identifier".into());
                }
                app.manage(storage);
            }
            #[cfg(all(target_os = "macos", feature = "isolated-release"))]
            app::diagnostics::install_panic_logging();
            log::info!("ORIS_START version={} build={} credentials={}", env!("CARGO_PKG_VERSION"), option_env!("ORIS_BUILD_ID").unwrap_or("local"), if cfg!(feature = "isolated-release") { "files" } else { "platform_store" });
            native::initialize();
            let core = tauri::async_runtime::block_on(core::Core::new(
                app.handle().clone(),
                env_path.clone(),
            ))
            .map_err(std::io::Error::other)?;
            #[cfg(target_os = "macos")]
            let _ = app.set_dock_visibility(true);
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
                .show_menu_on_left_click(!cfg!(target_os = "macos"))
                .tooltip(&app.package_info().name)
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
                    #[cfg(target_os = "macos")]
                    if matches!(event, TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }) {
                        platform::tray::show_main_window(tray.app_handle());
                    }
                })
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => platform::tray::show_main_window(app),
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
                if window.hide().is_ok() {
                    #[cfg(target_os = "macos")]
                    {
                        let app = window.app_handle().clone();
                        let _ = app.set_dock_visibility(false);
                        // Tao ignores hide requests within one second of showing the Dock.
                        // Retry only while the window is still closed, never when minimized.
                        tauri::async_runtime::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
                            let handle = app.clone();
                            let _ = app.run_on_main_thread(move || {
                                if let Some(window) = handle.get_webview_window("main") {
                                    if window.is_visible().ok() == Some(false) && window.is_minimized().ok() == Some(false) {
                                        let _ = handle.set_dock_visibility(false);
                                    }
                                }
                            });
                        });
                    }
                }
            }
        })
        .run(tauri::generate_context!());
    if result.is_err() {
        log::error!("ORIS_START_FAILED; details redacted");
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        let _ = std::process::Command::new("/usr/bin/osascript").args([
            "-e", "display alert \"ORIS 暂未启动\" message \"配置或初始化失败。请检查 ~/.oris/config.toml、.env 和 logs；原有数据不会被重置。\" as warning",
        ]).status();
        eprintln!("ORIS startup failed; inspect configuration and application logs (details redacted)");
    }
}
