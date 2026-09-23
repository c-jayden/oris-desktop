// Optional local hook configuration, created by the explicit installer.
use crate::{
    app::core::Core,
    domain::model::{now_ms, Source},
};
use serde::Deserialize;
use tauri::Manager;
#[derive(Deserialize)]
struct HookConfig {
    token: String,
}
pub async fn bootstrap(core: &Core) -> Result<(), String> {
    let path = core
        .app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("codex-hook.json");
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => {
            log::warn!("Codex hook configuration could not be read");
            return Ok(());
        }
    };
    let config: HookConfig = match serde_json::from_slice(&bytes) {
        Ok(c) => c,
        Err(_) => {
            log::warn!("Codex hook configuration is invalid");
            return Ok(());
        }
    };
    if config.token.len() < 32
        || config.token.len() > 256
        || config.token.chars().any(char::is_control)
    {
        log::warn!("Codex hook token is invalid");
        return Ok(());
    }
    // Preserve an existing user's enable switch and source policy.
    let mut source = core.db.source("codex-hook").await.unwrap_or(Source {
        id: "codex-hook".into(),
        name: "Codex 会话".into(),
        kind: "webhook".into(),
        enabled: true,
        sensitivity: "private".into(),
        summary_enabled: false,
        token_hint: None,
        config: serde_json::json!({}),
        created_at: now_ms(),
    });
    source.token_hint = Some(
        config
            .token
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect(),
    );
    core.db.save_source(&source, Some(&config.token)).await
}
