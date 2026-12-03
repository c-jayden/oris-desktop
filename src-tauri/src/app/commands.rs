//! GUI compatibility commands. All business actions execute in the Service.
use super::gui_client::GuiClient;
use crate::domain::model::*;
use serde_json::Value;
use std::sync::Arc;
use tauri::State;
type App<'a> = State<'a, Arc<GuiClient>>;

#[tauri::command(rename_all = "snake_case")]
pub async fn set_muted(core: App<'_>, muted: bool) -> Result<Value, String> {
    core.call("set_muted", serde_json::json!({"muted":muted}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn check_and_speak(core: App<'_>) -> Result<Value, String> {
    core.call("check_and_speak", serde_json::json!({})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn configure_history_password(core: App<'_>, password: String) -> Result<Value, String> {
    core.call(
        "configure_history_password",
        serde_json::json!({"password":password}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn unlock_history(core: App<'_>, password: String) -> Result<Value, String> {
    core.call("unlock_history", serde_json::json!({"password":password}))
        .await
}

#[tauri::command]
pub async fn lock_history(core: App<'_>) -> Result<Value, String> {
    core.call("lock_history", serde_json::json!({})).await
}

#[tauri::command]
pub async fn unlock_history_face(core: App<'_>) -> Result<Value, String> {
    core.call("unlock_history_face", serde_json::json!({}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_snapshot(core: App<'_>) -> Result<Value, String> {
    core.call("get_snapshot", serde_json::json!({})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_permissions(core: App<'_>) -> Result<Value, String> {
    core.call("get_permissions", serde_json::json!({})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn update_settings(
    core: App<'_>,
    patch: Value,
    expected_revision: Option<u64>,
) -> Result<Value, String> {
    core.call_revision(
        "update_settings",
        serde_json::json!({"patch":patch}),
        expected_revision,
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_secret(
    core: App<'_>,
    name: String,
    value: String,
    revision: Option<u64>,
) -> Result<Value, String> {
    core.call_revision(
        "save_secret",
        serde_json::json!({"name":name, "value":value}),
        revision,
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_secret_revision(
    core: App<'_>,
    name: String,
    value: String,
    revision: u64,
    expected_origin: Option<String>,
) -> Result<Value, String> {
    let mut payload = serde_json::json!({"name":name,"value":value});
    if let Some(origin) = expected_origin {
        payload["expected_origin"] = serde_json::json!(origin);
    }
    core.call_revision("secrets.set", payload, Some(revision))
        .await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn remove_secret_revision(
    core: App<'_>,
    name: String,
    revision: u64,
    expected_origin: Option<String>,
) -> Result<Value, String> {
    core.call_revision(
        "secrets.remove",
        serde_json::json!({"name":name,"expected_origin":expected_origin}),
        Some(revision),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_secret(
    core: App<'_>,
    name: String,
    revision: Option<u64>,
    expected_origin: Option<String>,
) -> Result<Value, String> {
    core.call_revision(
        "remove_secret",
        serde_json::json!({"name":name,"expected_origin":expected_origin}),
        revision,
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn create_source(core: App<'_>, name: String, kind: String) -> Result<Value, String> {
    core.call(
        "create_source",
        serde_json::json!({"name":name, "kind":kind}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_source(core: App<'_>, source: Source) -> Result<Value, String> {
    core.call("save_source", serde_json::json!({"source":source}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_source_token(core: App<'_>, id: String) -> Result<Value, String> {
    core.call("get_source_token", serde_json::json!({"id":id}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn rotate_source_token(
    core: App<'_>,
    id: String,
    revision: Option<u64>,
) -> Result<Value, String> {
    core.call_revision(
        "rotate_source_token",
        serde_json::json!({"id":id}),
        revision,
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_source(
    core: App<'_>,
    id: String,
    revision: Option<u64>,
) -> Result<Value, String> {
    core.call_revision("delete_source", serde_json::json!({"id":id}), revision)
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn create_reminder(core: App<'_>, text: String, at: i64) -> Result<Value, String> {
    core.call("create_reminder", serde_json::json!({"text":text,"at":at}))
        .await
}
#[tauri::command]
pub async fn get_reminders(core: App<'_>) -> Result<Value, String> {
    core.call("get_reminders", serde_json::json!({})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn submit_speech(core: App<'_>, text: String) -> Result<Value, String> {
    core.call("submit_speech", serde_json::json!({"text":text}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn job_action(
    core: App<'_>,
    id: String,
    action: String,
    confirm_private: Option<bool>,
) -> Result<Value, String> {
    core.call(
        "job_action",
        serde_json::json!({"id":id, "action":action, "confirm_private":confirm_private}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn player_action(core: App<'_>, action: String) -> Result<Value, String> {
    core.call("player_action", serde_json::json!({"action":action}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn presence_action(core: App<'_>, action: String) -> Result<Value, String> {
    core.call("presence_action", serde_json::json!({"action":action}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn test_connection(
    core: App<'_>,
    kind: String,
    source_id: Option<String>,
) -> Result<Value, String> {
    core.call(
        "test_connection",
        serde_json::json!({"kind":kind, "source_id":source_id}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_automation(core: App<'_>, rule: AutomationRule) -> Result<Value, String> {
    core.call("save_automation", serde_json::json!({"rule":rule}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_automation(
    core: App<'_>,
    id: String,
    revision: Option<u64>,
) -> Result<Value, String> {
    core.call_revision("delete_automation", serde_json::json!({"id":id}), revision)
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clear_history(core: App<'_>) -> Result<Value, String> {
    core.call("clear_history", serde_json::json!({})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_output_devices(core: App<'_>) -> Result<Value, String> {
    core.call("get_output_devices", serde_json::json!({})).await
}

#[tauri::command]
pub async fn get_available_voices(core: App<'_>, refresh: Option<bool>) -> Result<Value, String> {
    core.call(
        "get_available_voices",
        serde_json::json!({"refresh":refresh}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_camera_devices(core: App<'_>) -> Result<Value, String> {
    core.call("get_camera_devices", serde_json::json!({})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn start_camera_preview(core: App<'_>) -> Result<Value, String> {
    core.call("start_camera_preview", serde_json::json!({}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_camera_frame(core: App<'_>, session_id: String) -> Result<Value, String> {
    core.call(
        "get_camera_frame",
        serde_json::json!({"session_id":session_id}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn stop_camera_preview(core: App<'_>, session_id: String) -> Result<Value, String> {
    core.call(
        "stop_camera_preview",
        serde_json::json!({"session_id":session_id}),
    )
    .await
}

#[tauri::command]
pub async fn get_notification_apps(core: App<'_>) -> Result<Value, String> {
    core.call("get_notification_apps", serde_json::json!({}))
        .await
}

#[tauri::command]
pub async fn submit_sample(core: App<'_>, text: String) -> Result<Value, String> {
    core.call("submit_sample", serde_json::json!({"text":text}))
        .await
}

#[tauri::command]
pub async fn authorize_secret(core: App<'_>, name: String) -> Result<Value, String> {
    core.call("authorize_secret", serde_json::json!({"name":name}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clear_environment_override(
    core: App<'_>,
    variable: String,
    expected_revision: Option<u64>,
) -> Result<Value, String> {
    core.call_revision(
        "clear_environment_override",
        serde_json::json!({"variable":variable}),
        expected_revision,
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn adopt_legacy_theme(
    core: App<'_>,
    theme: String,
    expected_revision: Option<u64>,
) -> Result<Value, String> {
    core.call_revision(
        "adopt_legacy_theme",
        serde_json::json!({"theme":theme}),
        expected_revision,
    )
    .await
}

#[tauri::command]
pub async fn migrate_legacy_credentials(core: App<'_>) -> Result<Value, String> {
    core.call("migrate_legacy_credentials", serde_json::json!({}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_notification_apps(
    core: App<'_>,
    bundle_ids: Vec<String>,
    source_id: Option<String>,
    revision: Option<u64>,
    options: Option<crate::domain::notification_policy::NotificationOptions>,
) -> Result<Value, String> {
    core.call_revision(
        "save_notification_apps",
        serde_json::json!({"bundle_ids":bundle_ids, "source_id":source_id,"options":options}),
        revision,
    )
    .await
}

#[tauri::command]
pub async fn recheck_notifications(core: App<'_>) -> Result<Value, String> {
    core.call("recheck_notifications", serde_json::json!({}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_automation_runs(
    core: App<'_>,
    cursor: Option<(i64, String)>,
) -> Result<Value, String> {
    core.call("get_automation_runs", serde_json::json!({"cursor":cursor}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn mail_setup(
    core: App<'_>,
    draft: Source,
    password: String,
    save: bool,
) -> Result<Value, String> {
    core.call(
        "mail_setup",
        serde_json::json!({"draft":draft, "password":password, "save":save}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn plan_mail_review(
    core: App<'_>,
    source_id: String,
    from: String,
    through: String,
) -> Result<Value, String> {
    core.call(
        "plan_mail_review",
        serde_json::json!({"source_id":source_id, "from":from, "through":through}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn start_mail_review(core: App<'_>, id: String) -> Result<Value, String> {
    core.call("start_mail_review", serde_json::json!({"id":id}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_mail_reviews(core: App<'_>) -> Result<Value, String> {
    core.call("get_mail_reviews", serde_json::json!({})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_mail_review_items(
    core: App<'_>,
    id: String,
    before: Option<u32>,
    category: Option<String>,
) -> Result<Value, String> {
    core.call(
        "get_mail_review_items",
        serde_json::json!({"id":id, "before":before, "category":category}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_mail_review(core: App<'_>, id: String) -> Result<Value, String> {
    core.call("cancel_mail_review", serde_json::json!({"id":id}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_mail_review_body(core: App<'_>, id: String, uid: u32) -> Result<Value, String> {
    core.call(
        "get_mail_review_body",
        serde_json::json!({"id":id, "uid":uid}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn enqueue_mail_review_summary(core: App<'_>, id: String) -> Result<Value, String> {
    core.call("enqueue_mail_review_summary", serde_json::json!({"id":id}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn replay_mail_review_summary(
    core: App<'_>,
    id: String,
    request_id: String,
) -> Result<Value, String> {
    core.call(
        "replay_mail_review_summary",
        serde_json::json!({"id":id, "request_id":request_id}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reuse_mail_review_results(core: App<'_>, id: String) -> Result<Value, String> {
    core.call("reuse_mail_review_results", serde_json::json!({"id":id}))
        .await
}

#[tauri::command]
pub async fn recheck_sms(core: App<'_>) -> Result<Value, String> {
    core.call("recheck_sms", serde_json::json!({})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_sms_topics(
    core: App<'_>,
    source_id: String,
    topics: Vec<String>,
    revision: Option<u64>,
) -> Result<Value, String> {
    core.call_revision(
        "save_sms_topics",
        serde_json::json!({"source_id":source_id, "topics":topics}),
        revision,
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_mail_original(
    core: App<'_>,
    job_id: String,
    event_id: String,
) -> Result<Value, String> {
    core.call(
        "get_mail_original",
        serde_json::json!({"job_id":job_id, "event_id":event_id}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn recover_mail_summary(
    core: App<'_>,
    job_id: String,
    event_id: String,
) -> Result<Value, String> {
    core.call(
        "recover_mail_summary",
        serde_json::json!({"job_id":job_id, "event_id":event_id}),
    )
    .await
}

#[tauri::command]
pub async fn retry_full_translation(core: App<'_>, id: String) -> Result<Value, String> {
    core.call("retry_full_translation", serde_json::json!({"id":id}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_summary_evidence(
    core: App<'_>,
    id: String,
    event_id: String,
) -> Result<Value, String> {
    core.call(
        "get_summary_evidence",
        serde_json::json!({"id":id, "event_id":event_id}),
    )
    .await
}

#[tauri::command]
pub async fn prepare_reading_points(
    core: App<'_>,
    id: String,
    retry: bool,
) -> Result<Value, String> {
    core.call(
        "prepare_reading_points",
        serde_json::json!({"id":id, "retry":retry}),
    )
    .await
}

#[tauri::command]
pub async fn choose_script(core: App<'_>) -> Result<Value, String> {
    core.guard().await?;
    tokio::task::spawn_blocking(crate::platform::native::choose_script)
        .await
        .map_err(|_| "File selection failed")?
}
#[tauri::command]
pub async fn open_logs_folder(core: App<'_>) -> Result<(), String> {
    core.guard().await?;
    open_folder(core.data_dir.join("logs"))
}
#[tauri::command]
pub async fn open_config_folder(core: App<'_>) -> Result<(), String> {
    core.guard().await?;
    open_folder(core.data_dir.clone())
}
#[tauri::command]
pub async fn open_minimax_console(core: App<'_>) -> Result<(), String> {
    core.guard().await?;
    crate::platform::native::open_minimax_console()
}
#[tauri::command(rename_all = "snake_case")]
pub async fn open_external_link(core: App<'_>, url: String) -> Result<(), String> {
    core.guard().await?;
    crate::platform::native::open_external_link(&url)
}
fn open_folder(path: std::path::PathBuf) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(path)
            .spawn()
            .map_err(|_| "Cannot open local folder")?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(path)
            .spawn()
            .map_err(|_| "Cannot open local folder")?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = path;
        Err("Folder navigation unsupported".into())
    }
}
#[tauri::command(rename_all = "snake_case")]
pub fn report_operation_failure(operation: String, category: String) {
    super::actions::report_operation_failure(operation, category)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_messages(core: App<'_>, query: Value) -> Result<Value, String> {
    core.call("messages.list", query).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn get_message_detail(core: App<'_>, id: String) -> Result<Value, String> {
    core.call("messages.detail", serde_json::json!({"id":id}))
        .await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn get_message_events(
    core: App<'_>,
    id: String,
    offset: usize,
    revision: i64,
) -> Result<Value, String> {
    core.call(
        "messages.events",
        serde_json::json!({"id":id,"offset":offset,"revision":revision}),
    )
    .await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn get_message_text(
    core: App<'_>,
    id: String,
    offset: usize,
    revision: i64,
) -> Result<Value, String> {
    core.call(
        "messages.text",
        serde_json::json!({"id":id,"offset":offset,"revision":revision}),
    )
    .await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn get_automation_run(core: App<'_>, id: String) -> Result<Value, String> {
    core.call("automations.run", serde_json::json!({"id":id}))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_reminder_plans(core: App<'_>) -> Result<Value, String> {
    core.call("get_reminder_plans", serde_json::json!({})).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn preview_reminder_batch(core: App<'_>, batch: Value) -> Result<Value, String> {
    core.call("preview_reminder_batch", serde_json::json!({"batch":batch}))
        .await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn create_reminder_batch(core: App<'_>, batch: Value) -> Result<Value, String> {
    core.call("create_reminder_batch", serde_json::json!({"batch":batch}))
        .await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn reminder_plan_action(
    core: App<'_>,
    id: String,
    action: String,
) -> Result<Value, String> {
    core.call(
        "reminder_plan_action",
        serde_json::json!({"id":id,"action":action}),
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn preview_reminders_from_text(
    core: App<'_>,
    text: String,
    clarification: String,
    timezone: String,
    batch_id: String,
) -> Result<Value, String> {
    core.call("preview_reminders_from_text",serde_json::json!({"text":text,"clarification":clarification,"timezone":timezone,"batch_id":batch_id})).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn update_reminder_plan(
    core: App<'_>,
    id: String,
    plan: Value,
    revision: u64,
) -> Result<Value, String> {
    core.call(
        "update_reminder_plan",
        serde_json::json!({"id":id,"plan":plan,"revision":revision}),
    )
    .await
}

#[tauri::command]
pub async fn paste_into_key_field(window: tauri::WebviewWindow) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn oris_paste_into_webview(view: *mut std::ffi::c_void) -> bool;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        window
            .with_webview(move |webview| {
                let pasted = unsafe { oris_paste_into_webview(webview.inner().cast()) };
                let _ = tx.send(pasted);
            })
            .map_err(|_| "Editor unavailable")?;
        if rx.await.unwrap_or(false) {
            return Ok(());
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;
    Err("Paste unavailable".into())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_dock_preference(app: tauri::AppHandle, show_in_dock: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        if let Some(policy) = app.try_state::<Arc<crate::desktop::DockPolicy>>() {
            policy.set_show_when_closed(show_in_dock, &app);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, show_in_dock);
    Ok(())
}
