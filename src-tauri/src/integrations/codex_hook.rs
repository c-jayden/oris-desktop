// Optional local hook configuration, created by the explicit installer.
use crate::{
    app::core::Core,
    domain::model::{now_ms, Source},
};
use serde::Deserialize;
#[derive(Deserialize)]
struct HookConfig {
    token: String,
}
pub async fn bootstrap(core: &Core) -> Result<(), String> {
    #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
    let config = match crate::storage::secrets::environment_secret("ORIS_CODEX_HOOK_TOKEN") {
        Some(token) => HookConfig { token },
        None => return Ok(()),
    };
    #[cfg(not(all(any(target_os = "macos", windows), feature = "isolated-release")))]
    let config = {
        let path = core.data_dir.join("codex-hook.json");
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
        config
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
        revision: 0,
        id: "codex-hook".into(),
        name: "Codex 会话".into(),
        kind: "webhook".into(),
        enabled: true,
        sensitivity: "normal".into(),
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
    #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
    {
        source.config["token_env"] = serde_json::json!("ORIS_CODEX_HOOK_TOKEN");
        source.config["token_mode"] = serde_json::json!("reference");
    }
    core.db
        .save_source(&source, Some(&config.token))
        .await
        .map(|_| ())
}
