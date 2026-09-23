// These functions are the bridge from React to Rust. Keep app rules in Core.
use crate::{
    app::core::{invalidate, Core},
    domain::model::*,
    platform::{native, speech},
    storage::secrets,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;
type App<'a> = State<'a, Arc<Core>>;

#[tauri::command(rename_all = "snake_case")]
pub async fn get_snapshot(core: App<'_>) -> Result<Value, String> {
    core.snapshot().await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn get_permissions() -> Result<native::PermissionReport, String> {
    tokio::task::spawn_blocking(native::permissions)
        .await
        .map_err(|error| error.to_string())
}
#[tauri::command(rename_all = "snake_case")]
pub async fn update_settings(core: App<'_>, patch: Value) -> Result<Value, String> {
    core.update_settings(patch)
        .await
        .map(|settings| settings.api_value())
}
#[tauri::command(rename_all = "snake_case")]
pub async fn save_secret(core: App<'_>, name: String, value: String) -> Result<(), String> {
    if name != "minimax" && name != "summary" && !name.starts_with("mail:") {
        return Err("未知凭据类型".into());
    }
    if let Some(id) = name.strip_prefix("mail:") {
        let source = core.db.source(id).await?;
        if source.kind != "mail" {
            return Err("此来源不是邮箱".into());
        }
        let env = source
            .config
            .get("secret_env")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !env.is_empty() && secrets::environment_secret(env).is_some() {
            return Err("此凭据由 .env 提供，请修改 .env 并重启应用".into());
        }
    }
    if secrets::get_secret_origin(&name) == "env" {
        return Err("此凭据由 .env 提供，请修改 .env 并重启应用".into());
    }
    tokio::task::spawn_blocking(move || {
        if value.is_empty() {
            secrets::delete_secret(&name)
        } else {
            secrets::set_secret(&name, &value)
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    core.changed();
    Ok(())
}
#[tauri::command(rename_all = "snake_case")]
pub async fn create_source(core: App<'_>, name: String, kind: String) -> Result<Value, String> {
    core.create_source(name, kind).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn save_source(core: App<'_>, source: Source) -> Result<Source, String> {
    core.save_source(source).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn rotate_source_token(core: App<'_>, id: String) -> Result<Value, String> {
    core.rotate_token(&id).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_source(core: App<'_>, id: String) -> Result<(), String> {
    if id == "local-ui" {
        return Err("不能删除本机播报来源".into());
    }
    core.db.delete_source(&id).await?;
    core.revoke_source_output(&id).await?;
    let _ = secrets::delete_secret(&format!("mail:{id}"));
    core.changed();
    Ok(())
}
#[tauri::command(rename_all = "snake_case")]
pub async fn submit_speech(core: App<'_>, text: String) -> Result<Job, String> {
    core.inner().submit_speech(text).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn job_action(
    core: App<'_>,
    id: String,
    action: String,
    confirm_private: Option<bool>,
) -> Result<(), String> {
    core.inner()
        .job_action(id, action, confirm_private.unwrap_or(false))
        .await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn player_action(core: App<'_>, action: String) -> Result<(), String> {
    core.player_action(&action).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn presence_action(core: App<'_>, action: String) -> Result<Value, String> {
    match action.as_str() {
        "enroll" | "verify" | "enroll_add" => core.inner().verify(&action).await,
        "unlock_identity" => {
            let result = tokio::task::spawn_blocking(native::unlock_identity)
                .await
                .map_err(|e| e.to_string())?;
            let mut rt = core.runtime.lock().await;
            match &result {
                Ok(count) => {
                    rt.presence.enrolled = *count > 0;
                    rt.presence.identity_samples = *count;
                    rt.presence.identity_storage_error = None;
                    invalidate(&mut rt, "unknown", "档案访问已恢复，等待本人核验");
                }
                Err(error) => rt.presence.identity_storage_error = Some(error.clone()),
            }
            drop(rt);
            core.changed();
            result.map(|count| json!({"samples":count}))
        }
        "forget" => {
            native::forget_identity()?;
            let mut rt = core.runtime.lock().await;
            invalidate(&mut rt, "unknown", "身份档案已删除");
            rt.presence.enrolled = false;
            rt.presence.identity_samples = 0;
            let _ = core.player.pause();
            drop(rt);
            core.changed();
            Ok(json!({"outcome":"forgotten"}))
        }
        "request_camera" => {
            native::request_camera_permission();
            Ok(json!({"outcome":"requested"}))
        }
        "request_accessibility" => {
            native::request_accessibility_permission();
            Ok(json!({"outcome":"requested"}))
        }
        "request_input_monitoring" => {
            native::request_input_monitoring_permission();
            Ok(json!({"outcome":"requested"}))
        }
        "open_camera_settings"
        | "open_accessibility_settings"
        | "open_input_monitoring_settings"
        | "open_full_disk_settings" => {
            let pane = match action.as_str() {
                "open_camera_settings" => "Privacy_Camera",
                "open_accessibility_settings" => "Privacy_Accessibility",
                "open_input_monitoring_settings" => "Privacy_ListenEvent",
                _ => "Privacy_AllFiles",
            };
            std::process::Command::new("/usr/bin/open")
                .arg(format!(
                    "x-apple.systempreferences:com.apple.preference.security?{pane}"
                ))
                .spawn()
                .map_err(|e| e.to_string())?;
            Ok(json!({"outcome":"opened"}))
        }
        _ => Err("未知身份操作".into()),
    }
}
#[tauri::command(rename_all = "snake_case")]
pub async fn test_connection(
    core: App<'_>,
    kind: String,
    source_id: Option<String>,
) -> Result<String, String> {
    core.test_connection(&kind, source_id).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn save_automation(
    core: App<'_>,
    mut rule: AutomationRule,
) -> Result<AutomationRule, String> {
    if rule.name.trim().is_empty()
        || !matches!(
            rule.trigger.as_str(),
            "message.received" | "summary.ready" | "speech.completed" | "presence.returned"
        )
        || !std::path::Path::new(&rule.executable).is_absolute()
        || !(1..=120).contains(&rule.timeout_seconds)
    {
        return Err("请填写名称、有效事件、脚本绝对路径和 1–120 秒超时".into());
    }
    if let Some(id) = &rule.source_id {
        core.db.source(id).await?;
    }
    crate::integrations::automation::validate_script(&rule)?;
    if rule.id.is_empty() {
        rule.id = uuid::Uuid::new_v4().to_string();
    }
    core.db.save_automation(&rule).await?;
    core.changed();
    Ok(rule)
}
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_automation(core: App<'_>, id: String) -> Result<(), String> {
    core.db.delete_automation(&id).await?;
    core.changed();
    Ok(())
}
#[tauri::command(rename_all = "snake_case")]
pub async fn clear_history(core: App<'_>) -> Result<(), String> {
    core.player_action("stop").await?;
    core.db.clear_history().await?;
    core.changed();
    Ok(())
}
#[tauri::command(rename_all = "snake_case")]
pub async fn get_output_devices() -> Result<Vec<speech::AudioDevice>, String> {
    tokio::task::spawn_blocking(speech::devices)
        .await
        .map_err(|e| e.to_string())?
}

// Preview frames are requested only by the visible settings panel.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_camera_devices() -> Result<Value, String> {
    tokio::task::spawn_blocking(crate::platform::camera::devices)
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command(rename_all = "snake_case")]
pub async fn start_camera_preview(core: App<'_>) -> Result<Value, String> {
    {
        let rt = core.runtime.lock().await;
        if !rt.permissions_ready || rt.presence.locked {
            return Err("请先解锁并完成系统授权".into());
        }
        if rt.camera_checking {
            return Err("身份核验正在进行，请稍后开启预览".into());
        }
    }
    let device = core.settings.read().await.camera_device_id.clone();
    tokio::task::spawn_blocking(move || crate::platform::camera::start_preview(&device))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command(rename_all = "snake_case")]
pub async fn get_camera_frame(core: App<'_>, session_id: String) -> Result<Value, String> {
    if !core.runtime.lock().await.permissions_ready {
        crate::platform::camera::stop_preview(None)?;
        return Err("系统权限已变化，摄像头预览已停止".into());
    }
    tokio::task::spawn_blocking(move || crate::platform::camera::frame(&session_id))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command(rename_all = "snake_case")]
pub async fn stop_camera_preview(session_id: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::platform::camera::stop_preview(Some(&session_id)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_notification_apps() -> Result<Value, String> {
    tokio::task::spawn_blocking(native::installed_applications)
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn submit_sample(core: App<'_>, text: String) -> Result<Job, String> {
    let job = core.inner().submit_speech(text).await?;
    core.db.register_sample(&job.id).await?;
    core.changed();
    Ok(job)
}

#[tauri::command]
pub async fn authorize_secret(core: App<'_>, name: String) -> Result<(), String> {
    if name != "minimax" && name != "summary" {
        let id = name.strip_prefix("mail:").ok_or("未知凭据类型")?;
        if core.db.source(id).await?.kind != "mail" {
            return Err("此来源不是邮箱".into());
        }
    }
    let result = tokio::task::spawn_blocking(move || secrets::authorize_secret(&name))
        .await
        .map_err(|e| e.to_string())?;
    core.changed();
    result
}

#[tauri::command]
pub async fn choose_script() -> Result<Value, String> {
    tokio::task::spawn_blocking(native::choose_script)
        .await
        .map_err(|e| e.to_string())?
}
