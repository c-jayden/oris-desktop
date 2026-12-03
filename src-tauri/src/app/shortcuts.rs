//! Native global shortcuts. The manager and all OS mutations stay on the host's
//! event-loop thread; no GUI process or Tauri state is involved.
use crate::domain::model::ShortcutSettings;
use global_hotkey::{
    hotkey::{HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Check,
    Mute,
    TogglePause,
    Skip,
    ReplayLast,
}
struct Bindings {
    manager: GlobalHotKeyManager,
    keys: Vec<(HotKey, Action)>,
    pressed: HashSet<u32>,
}
thread_local! {static STATE:RefCell<Option<Bindings>>=const{RefCell::new(None)};}

pub fn bindings(settings: &ShortcutSettings) -> Result<Vec<(HotKey, Action)>, String> {
    let mut keys: Vec<(HotKey, Action)> = Vec::new();
    for (raw, action) in [
        (&settings.check_and_speak, Action::Check),
        (&settings.toggle_mute, Action::Mute),
        (&settings.toggle_pause, Action::TogglePause),
        (&settings.skip_current, Action::Skip),
        (&settings.replay_last, Action::ReplayLast),
    ] {
        if let Some(raw) = raw {
            let key = raw
                .parse::<HotKey>()
                .map_err(|_| "Invalid global shortcut")?;
            if !key.mods.intersects(
                Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER | Modifiers::META,
            ) {
                return Err("A global shortcut requires Control, Command or Alt".into());
            }
            if keys.iter().any(|(existing, _)| existing.id() == key.id()) {
                return Err("Global shortcuts must be distinct".into());
            }
            keys.push((key, action));
        }
    }
    Ok(keys)
}
/// Must run on the native event-loop thread, after it starts.
pub fn initialize(callback: Arc<dyn Fn(Action) + Send + Sync>) -> Result<(), String> {
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        let action = STATE.with(|state| {
            let mut state = state.borrow_mut();
            let state = state.as_mut()?;
            if event.state == HotKeyState::Released {
                state.pressed.remove(&event.id);
                return None;
            }
            if !state.pressed.insert(event.id) {
                return None;
            }
            state
                .keys
                .iter()
                .find(|(key, _)| key.id() == event.id)
                .map(|(_, action)| *action)
        });
        if let Some(action) = action {
            callback(action);
        }
    }));
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.is_none() {
            *state = Some(Bindings {
                manager: GlobalHotKeyManager::new()
                    .map_err(|_| "Native shortcut manager unavailable")?,
                keys: Vec::new(),
                pressed: HashSet::new(),
            });
        }
        Ok(())
    })
}
/// Returns the previous actual bindings so a caller can compensate a lost reply.
pub fn replace(keys: Vec<(HotKey, Action)>) -> Result<Vec<(HotKey, Action)>, String> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let state = state
            .as_mut()
            .ok_or("Native shortcut manager is not ready")?;
        let old = state.keys.clone();
        let previous: HashMap<_, _> = old.iter().map(|(key, _)| (key.id(), *key)).collect();
        let mut added = Vec::new();
        for (key, _) in &keys {
            if !previous.contains_key(&key.id()) {
                if state.manager.register(*key).is_err() {
                    for key in added {
                        let _ = state.manager.unregister(key);
                    }
                    return Err(
                        "Shortcut is unavailable or already registered by another application"
                            .into(),
                    );
                }
                added.push(*key);
            }
        }
        for (key, _) in &old {
            if !keys.iter().any(|(next, _)| next.id() == key.id())
                && state.manager.unregister(*key).is_err()
            {
                for key in added {
                    let _ = state.manager.unregister(key);
                }
                for (key, _) in &old {
                    let _ = state.manager.register(*key);
                }
                return Err(
                    "Shortcut update failed; previous bindings were restored where possible".into(),
                );
            }
        }
        state.keys = keys;
        state.pressed.clear();
        Ok(old)
    })
}
pub fn shutdown() {
    STATE.with(|state| {
        state.borrow_mut().take();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_equivalent_combinations_and_preserves_supported_key_syntax() {
        let keys = bindings(&ShortcutSettings {
            check_and_speak: Some("CommandOrControl+Shift+Space".into()),
            toggle_mute: Some("Alt+Shift+F18".into()),
            toggle_pause: Some("Control+Alt+P".into()),
            skip_current: Some("Control+Alt+Right".into()),
            replay_last: Some("Control+Alt+R".into()),
        })
        .unwrap();
        assert_eq!(keys.len(), 5);
        assert!(bindings(&ShortcutSettings {
            check_and_speak: Some("Ctrl+Shift+KeyK".into()),
            toggle_mute: Some("Shift+Ctrl+KeyK".into()),
            ..Default::default()
        })
        .is_err());
        assert!(bindings(&ShortcutSettings {
            check_and_speak: Some("KeyA".into()),
            ..Default::default()
        })
        .is_err());
    }
}
