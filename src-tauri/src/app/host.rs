//! Narrow user-session host boundary; business state never owns a GUI handle.
use crate::domain::model::ShortcutSettings;
use std::{path::PathBuf, sync::Arc};

pub trait SessionHost: Send + Sync {
    fn changed(&self);
    fn screen_locked(&self) -> bool {
        crate::platform::native::snapshot()["locked"]
            .as_bool()
            .unwrap_or(true)
    }
    fn runtime_changed(&self) {
        self.changed();
    }
    fn status(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn open_gui(&self) -> Result<(), String> {
        Err("GUI launcher unavailable".into())
    }
    fn dispatch(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String>;
    fn replace_shortcuts(
        &self,
        old: &ShortcutSettings,
        new: &ShortcutSettings,
    ) -> Result<(), String>;
    fn set_autostart(&self, enabled: bool) -> Result<(), String>;
    fn main_window_focused(&self) -> bool;
}

/// Resolved by the launcher before opening storage. Never discover paths from cwd.
pub struct CoreOptions {
    pub data_dir: PathBuf,
    pub resources: PathBuf,
    pub log_dir: PathBuf,
    pub env_path: Option<PathBuf>,
    pub host: Arc<dyn SessionHost>,
    pub import_legacy_credentials: bool,
}

impl CoreOptions {
    pub fn validate(&self) -> Result<(), String> {
        for path in [&self.data_dir, &self.resources, &self.log_dir] {
            if !path.is_absolute() {
                return Err("Runtime paths must be absolute".into());
            }
        }
        if self
            .env_path
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            return Err("Environment path must be absolute".into());
        }
        Ok(())
    }
}
