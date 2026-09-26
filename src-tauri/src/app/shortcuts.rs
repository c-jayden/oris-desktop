// Register shortcuts in Rust so they work while the window is closed.
use crate::{app::core::Core, domain::model::ShortcutSettings};
use std::{collections::HashSet, sync::{Arc, LazyLock, Mutex}};
use tauri::Manager;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

static PRESSED: LazyLock<Mutex<HashSet<u32>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

fn bindings(settings: &ShortcutSettings) -> Result<Vec<(Shortcut, &'static str)>, String> {
    let mut result: Vec<(Shortcut, &'static str)> = Vec::new();
    for (value, action) in [(&settings.check_and_speak, "check"), (&settings.toggle_mute, "mute")] {
        if let Some(value) = value {
            let shortcut = value.parse::<Shortcut>().map_err(|_| "热键格式无效".to_string())?;
            if result.iter().any(|(existing, _)| existing.id() == shortcut.id()) {
                return Err("两个操作不能使用同一个热键".into());
            }
            result.push((shortcut, action));
        }
    }
    Ok(result)
}

pub fn replace(app: &tauri::AppHandle, old: &ShortcutSettings, new: &ShortcutSettings) -> Result<(), String> {
    let old = bindings(old)?;
    let new = bindings(new)?;
    if let Ok(mut pressed) = PRESSED.lock() { pressed.clear(); }
    let manager = app.global_shortcut();
    let mut added = Vec::new();
    for (shortcut, _) in &new {
        if !manager.is_registered(shortcut.clone()) {
            if let Err(error) = manager.register(shortcut.clone()) {
                for value in added { let _ = manager.unregister(value); }
                return Err(format!("热键无法注册，可能已被占用：{error}"));
            }
            added.push(shortcut.clone());
        }
    }
    for (shortcut, _) in &old {
        if !new.iter().any(|(value, _)| value.id() == shortcut.id()) && manager.is_registered(shortcut.clone()) {
            if let Err(error) = manager.unregister(shortcut.clone()) {
                for value in added { let _ = manager.unregister(value); }
                for (value, _) in &old {
                    if !manager.is_registered(value.clone()) { let _ = manager.register(value.clone()); }
                }
                return Err(format!("无法更新热键：{error}"));
            }
        }
    }
    Ok(())
}

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if let Ok(mut pressed) = PRESSED.lock() {
                if event.state() == ShortcutState::Released { pressed.remove(&shortcut.id()); return; }
                if !pressed.insert(shortcut.id()) { return; }
            } else { return; }
            let Some(state) = app.try_state::<Arc<Core>>() else { return; };
            let core = state.inner().clone();
            let id = shortcut.id();
            tauri::async_runtime::spawn(async move {
                let settings = core.settings.read().await.shortcuts.clone();
                let action = bindings(&settings).ok().and_then(|values| {
                    values.into_iter().find(|(value, _)| value.id() == id).map(|(_, action)| action)
                });
                let result = match action {
                    Some("check") => core.check_and_speak().await,
                    Some("mute") => core.toggle_muted().await,
                    _ => Ok(()),
                };
                if let Err(error) = result {
                    core.runtime.lock().await.shortcut_error = Some(error);
                    core.changed();
                }
            });
        }).build()
}
