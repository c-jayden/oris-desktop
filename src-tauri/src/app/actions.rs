// Shared Service actions used by local control clients. Keep app rules in Core.
use crate::{
    app::core::{invalidate, Core},
    domain::model::*,
    platform::{native, speech},
    storage::secrets,
};
use serde_json::{json, Value};
use std::sync::Arc;
pub struct App<'a>(&'a Arc<Core>);
impl<'a> App<'a> {
    pub fn new(core: &'a Arc<Core>) -> Self {
        Self(core)
    }
    pub fn inner(&self) -> &'a Arc<Core> {
        self.0
    }
}
impl std::ops::Deref for App<'_> {
    type Target = Arc<Core>;
    fn deref(&self) -> &Self::Target {
        self.0
    }
}

pub async fn set_muted(core: App<'_>, muted: bool) -> Result<(), String> {
    core.set_muted(muted).await
}
pub async fn check_and_speak(core: App<'_>) -> Result<(), String> {
    core.inner().check_and_speak().await
}
pub async fn configure_history_password(core: App<'_>, password: String) -> Result<(), String> {
    core.configure_history_password(password).await
}
pub async fn unlock_history(core: App<'_>, password: String) -> Result<(), String> {
    core.unlock_history(password).await
}
pub async fn lock_history(core: App<'_>) -> Result<(), String> {
    core.lock_history().await;
    Ok(())
}
pub async fn unlock_history_face(core: App<'_>) -> Result<(), String> {
    core.inner().unlock_history_face().await
}

pub async fn get_snapshot(core: App<'_>) -> Result<Value, String> {
    core.snapshot().await
}
pub async fn get_permissions() -> Result<native::PermissionReport, String> {
    tokio::task::spawn_blocking(native::permissions)
        .await
        .map_err(|error| error.to_string())
}
pub async fn update_settings(core: App<'_>, patch: Value) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let verify_listener = patch.get("server").is_some();
    let settings = core.update_settings(patch).await?;
    if verify_listener {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(22);
        loop {
            let (running, bound, error) = {
                let rt = core.runtime.lock().await;
                (rt.api_running, rt.api_bound.clone(), rt.api_error.clone())
            };
            if !settings.server.enabled && bound.is_none() {
                break;
            }
            if running
                && bound.as_ref().is_some_and(|b| {
                    b.host == settings.server.host && b.port == settings.server.port
                })
                && tokio::time::timeout(
                    std::time::Duration::from_millis(500),
                    tokio::net::TcpStream::connect(("127.0.0.1", settings.server.port)),
                )
                .await
                .is_ok_and(|r| r.is_ok())
            {
                break;
            }
            if std::time::Instant::now() > deadline {
                return Err(format!(
                    "设置已保存，但监听尚未生效：{}",
                    error.unwrap_or_else(|| "切换等待超时，请重新检测连接状态".into())
                ));
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    Ok(settings.api_value())
}
pub async fn provider_write(
    core: App<'_>,
    name: String,
    value: Option<String>,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    if !matches!(
        name.as_str(),
        "minimax"
            | "minimax_cn"
            | "minimax_global"
            | "minimax_custom"
            | "tts_openai"
            | "summary"
            | "summary_fallback"
    ) {
        return Err("未知凭据类型".into());
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    {
        let expected = super::context::expected_configuration("credential", &name);
        let status = core.db.write_provider(&name, value, expected).await?;
        // File assignments, including empty tombstones, already suppress legacy import.
        core.credentials_changed(status.mail_changed);
        core.runtime.lock().await.tts_billing_blocked = None;
        serde_json::to_value(status).map_err(|_| "Credential status unavailable".into())
    }
    #[cfg(not(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    )))]
    {
        let _ = value;
        Err("Versioned provider storage is not available in this host yet".into())
    }
}
pub async fn save_secret(core: App<'_>, name: String, value: String) -> Result<(), String> {
    provider_write(core, name, Some(value)).await.map(|_| ())
}
pub async fn remove_secret(core: App<'_>, name: String) -> Result<(), String> {
    provider_write(core, name, None).await.map(|_| ())
}

pub async fn create_source(core: App<'_>, name: String, kind: String) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    core.create_source(name, kind).await
}
pub async fn save_source(core: App<'_>, source: Source) -> Result<Source, String> {
    core.require_history_unlocked().await?;
    core.save_source(source).await
}
pub async fn get_source_token(core: App<'_>, id: String) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    core.source_token(&id).await
}
pub async fn rotate_source_token(core: App<'_>, id: String) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    core.rotate_token(&id).await
}
pub async fn delete_source(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    if id == "local-ui" {
        return Err("不能删除本机播报来源".into());
    }
    let kind = core.db.source(&id).await?.kind;
    let is_sms = kind == "sms";
    let _sms_guard = if is_sms {
        Some(core.sms_policy.lock().await)
    } else {
        None
    };
    if is_sms {
        native::set_sms_codes_allowed(false);
    }
    if id == "mail-env" && crate::storage::config::environment_value("ORIS_IMAP_HOST").is_some() {
        return Err("此邮箱由环境配置管理，请移除对应 ORIS_IMAP_* 变量后重启".into());
    }
    core.db.delete_source(&id).await?;
    core.revoke_source_output(&id).await?;
    if kind == "mail" {
        core.credentials_changed(true);
    }
    if core.db.cleanup_mail_credentials().await.is_err() {
        log::warn!("SOURCE_CREDENTIAL_CLEANUP_PENDING; detail=redacted");
    }
    core.changed();
    Ok(())
}
pub async fn preview_reminders_from_text(
    core: App<'_>,
    text: String,
    clarification: String,
    timezone: String,
    batch_id: String,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let settings = core.settings.read().await.clone();
    let result = crate::integrations::services::draft_reminders(
        &settings.summary,
        &settings.output_language,
        text,
        clarification,
        timezone,
        batch_id,
    )
    .await;
    core.require_history_unlocked().await?;
    Ok(match result {
        Ok(value) => value,
        Err(error) => json!({"validation_error":error}),
    })
}
pub async fn preview_reminder_batch(
    core: App<'_>,
    batch: crate::domain::reminders::Batch,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let now = now_ms();
    let batch = match batch.validate(now) {
        Ok(batch) => batch,
        Err(error) => return Ok(json!({"validation_error": error})),
    };
    let preview = batch
        .plans
        .iter()
        .map(|plan| Ok(json!({"plan":plan,"next_at":plan.next(now,0)?})))
        .collect::<Result<Vec<Value>, String>>()?;
    Ok(json!({"batch":batch,"preview":preview}))
}
pub async fn create_reminder_batch(
    core: App<'_>,
    batch: crate::domain::reminders::Batch,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let plans = core
        .db
        .create_reminder_batch("local-ui".into(), batch, now_ms())
        .await?;
    core.changed();
    Ok(json!(plans))
}
pub async fn get_reminder_plans(core: App<'_>) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    Ok(json!(core.db.reminder_plans(None).await?))
}
pub async fn update_reminder_plan(
    core: App<'_>,
    id: String,
    plan: crate::domain::reminders::PlanInput,
    revision: u64,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    match core
        .db
        .update_reminder_plan(id, plan, revision, None, now_ms())
        .await
    {
        Ok(plan) => {
            core.changed();
            Ok(json!(plan))
        }
        Err(error) => Ok(json!({"validation_error":error})),
    }
}
pub async fn reminder_plan_action(
    core: App<'_>,
    id: String,
    action: String,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let plan = core
        .db
        .reminder_plan_action(id, action, None, now_ms())
        .await?;
    core.changed();
    Ok(json!(plan))
}

pub async fn create_reminder(core: App<'_>, text: String, at: i64) -> Result<Job, String> {
    core.require_history_unlocked().await?;
    let text = text.trim().to_owned();
    if text.is_empty() || text.chars().count() > 1000 {
        return Err("请输入 1 到 1000 字的提醒内容".into());
    }
    if at <= now_ms() || at > now_ms() + 366 * 86_400_000_i64 {
        return Err("请选择未来一年内的提醒时间".into());
    }
    let source = core.db.source("local-ui").await?;
    core.inner()
        .ingest(
            source,
            Incoming {
                title: text.chars().take(80).collect(),
                text,
                reminder_at: Some(at),
                ttl_seconds: None,
                ..Default::default()
            },
            "reminder",
            None,
        )
        .await
}

pub async fn get_reminders(core: App<'_>) -> Result<Vec<Job>, String> {
    core.require_history_unlocked().await?;
    core.db.reminders().await
}

pub async fn submit_speech(core: App<'_>, text: String) -> Result<Job, String> {
    core.inner().submit_speech(text).await
}
pub async fn job_action(
    core: App<'_>,
    id: String,
    action: String,
    confirm_private: Option<bool>,
) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.inner()
        .job_action(id, action, confirm_private.unwrap_or(false))
        .await
}
pub async fn player_action(core: App<'_>, action: String) -> Result<(), String> {
    core.player_action(&action).await
}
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
            core.require_history_unlocked().await?;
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
        "request_notifications" => {
            let (sender, receiver) = tokio::sync::oneshot::channel();
            core.host.dispatch(Box::new(move || {
                let _ = sender.send(native::request_notification_permission());
            }))?;
            receiver.await.map_err(|error| error.to_string())??;
            Ok(json!({"outcome":"requested"}))
        }
        "open_notifications_settings"
        | "open_camera_settings"
        | "open_accessibility_settings"
        | "open_input_monitoring_settings"
        | "open_full_disk_settings" => {
            let pane = match action.as_str() {
                "open_camera_settings" => "camera",
                "open_accessibility_settings" => "accessibility",
                "open_input_monitoring_settings" => "input_monitoring",
                "open_notifications_settings" => "notifications",
                _ => "full_disk_access",
            };
            native::open_settings(pane)?;
            Ok(json!({"outcome":"opened"}))
        }
        _ => Err("未知身份操作".into()),
    }
}
pub async fn test_connection(
    core: App<'_>,
    kind: String,
    source_id: Option<String>,
) -> Result<String, String> {
    core.require_history_unlocked().await?;
    core.test_connection(&kind, source_id).await
}
pub async fn save_automation(
    core: App<'_>,
    mut rule: AutomationRule,
) -> Result<AutomationRule, String> {
    core.require_history_unlocked().await?;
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
    rule = core.db.save_automation(&rule).await?;
    core.changed();
    Ok(rule)
}
pub async fn delete_automation(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.db.delete_automation(&id).await?;
    core.changed();
    Ok(())
}
pub async fn clear_history(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.player_action("stop").await?;
    core.db.clear_history().await?;
    core.changed();
    Ok(())
}
pub async fn get_output_devices() -> Result<Vec<speech::AudioDevice>, String> {
    tokio::task::spawn_blocking(speech::devices)
        .await
        .map_err(|e| e.to_string())?
}

// Only saved provider settings and backend-held credentials are used for discovery.
pub async fn get_available_voices(
    core: App<'_>,
    refresh: Option<bool>,
) -> Result<Vec<crate::integrations::services::Voice>, String> {
    core.require_history_unlocked().await?;
    let settings = core.settings.read().await.clone();
    let config = settings.speech.clone();
    let voices =
        crate::integrations::services::available_voices(&config, refresh.unwrap_or(false)).await?;
    core.require_history_unlocked().await?;
    let res = {
        let current = core.settings.read().await;
        current.speech.base_url != config.base_url
            || current.output_language != settings.output_language
    };
    if res {
        return Err("服务地址已更改，请刷新音色列表".into());
    }
    Ok(voices
        .into_iter()
        .filter(|voice| voice.language == settings.output_language)
        .collect())
}

// Preview frames are requested only by the visible settings panel.
pub async fn get_camera_devices() -> Result<Value, String> {
    tokio::task::spawn_blocking(crate::platform::camera::devices)
        .await
        .map_err(|e| e.to_string())?
}
pub async fn start_camera_preview(core: App<'_>) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    {
        let mut rt = core.runtime.lock().await;
        if rt.presence.locked {
            return Err("请先解锁电脑".into());
        }
        if rt.camera.checking {
            return Err("身份核验正在进行，请稍后开启预览".into());
        }
        rt.camera.manual_preview_pending = true;
        rt.camera.preview_active = true;
    }
    let device = core.settings.read().await.camera_device_id.clone();
    let result =
        tokio::task::spawn_blocking(move || crate::platform::camera::start_preview(&device))
            .await
            .map_err(|e| e.to_string())
            .and_then(|result| result);
    let mut rt = core.runtime.lock().await;
    rt.camera.manual_preview_pending = false;
    rt.camera.preview_active = result.is_ok();
    drop(rt);
    core.changed();
    result
}
pub async fn get_camera_frame(core: App<'_>, session_id: String) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    if core.runtime.lock().await.presence.locked {
        crate::platform::camera::stop_preview(None)?;
        return Err("电脑已锁屏，摄像头预览已停止".into());
    }
    tokio::task::spawn_blocking(move || crate::platform::camera::frame(&session_id))
        .await
        .map_err(|e| e.to_string())?
}
pub async fn stop_camera_preview(session_id: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::platform::camera::stop_preview(Some(&session_id)))
        .await
        .map_err(|e| e.to_string())?
}

pub async fn get_notification_apps() -> Result<Value, String> {
    tokio::task::spawn_blocking(native::installed_applications)
        .await
        .map_err(|e| e.to_string())?
}
pub async fn submit_sample(core: App<'_>, text: String) -> Result<Job, String> {
    let job = core.inner().submit_speech(text).await?;
    core.db.register_sample(&job.id).await?;
    core.changed();
    Ok(job)
}

pub async fn authorize_secret(core: App<'_>, name: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    if name != "minimax" && name != "summary" {
        let id = name.strip_prefix("mail:").ok_or("未知凭据类型")?;
        if core.db.source(id).await?.kind != "mail" {
            return Err("此来源不是邮箱".into());
        }
    }
    let mail = name.starts_with("mail:");
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    let reference = if let Some(id) = name.strip_prefix("mail:") {
        core.db
            .source(id)
            .await?
            .config
            .get("secret_env")
            .and_then(Value::as_str)
            .map(str::to_owned)
    } else {
        None
    };
    let result = tokio::task::spawn_blocking(move || {
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        {
            crate::storage::legacy_credentials::retry_with_reference(&name, reference.as_deref())
        }
        #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
        {
            secrets::authorize_secret(&name)
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    let imported_mail_changed = {
        let changed = core.db.refresh_credential_bindings().await?;
        core.provider_status().await?;
        changed
    };
    #[cfg(not(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    )))]
    let imported_mail_changed = false;
    if result.is_ok() || imported_mail_changed {
        core.credentials_changed(mail || imported_mail_changed);
    } else {
        core.changed();
    }
    result
}

pub async fn clear_environment_override(core: App<'_>, variable: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.clear_override(&variable).await
}

pub async fn adopt_legacy_theme(core: App<'_>, theme: String) -> Result<(), String> {
    core.adopt_legacy_theme(theme).await
}

pub async fn migrate_legacy_credentials(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    {
        let sources = core.db.sources().await?;
        let result = tokio::task::spawn_blocking(move || {
            crate::storage::legacy_credentials::migrate_once(&sources, true)
        })
        .await
        .map_err(|_| "旧凭据迁移任务异常")?;
        crate::platform::face::refresh_file_identity()?;
        core.db.refresh_credential_bindings().await?;
        core.provider_status().await?;
        core.credentials_changed(true);
        result
    }
    #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
    {
        Err("开发版仍使用原有凭据存储".into())
    }
}

#[cfg(feature = "desktop")]
pub fn report_operation_failure(operation: String, category: String) {
    let operation = if operation.len() <= 64
        && operation
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        operation.as_str()
    } else {
        "unknown"
    };
    let category = if matches!(
        category.as_str(),
        "timeout"
            | "permission"
            | "authentication"
            | "protocol"
            | "configuration"
            | "network"
            | "unknown"
    ) {
        category.as_str()
    } else {
        "unknown"
    };
    log::warn!("UI_OPERATION_FAILED operation={operation} category={category}; detail=redacted");
}

pub async fn save_notification_apps(
    core: App<'_>,
    bundle_ids: Vec<String>,
    source_id: Option<String>,
    options: Option<crate::domain::notification_policy::NotificationOptions>,
) -> Result<(), String> {
    core.require_history_unlocked().await?;
    let catalog = tokio::task::spawn_blocking(native::installed_applications)
        .await
        .map_err(|_| "无法读取系统应用列表")??;
    let existing = core.db.sources().await?;
    let planned = super::notification_sources::plan(
        &existing,
        &bundle_ids,
        source_id.as_deref(),
        catalog.as_array().ok_or("系统应用列表格式无效")?,
        options.as_ref(),
    )?;
    let mut runtime = core.runtime.lock().await;
    let changed = planned
        .iter()
        .filter(|new| {
            existing.iter().any(|old| {
                old.id == new.id && crate::domain::notification_policy::policy_changed(old, new)
            })
        })
        .map(|source| source.id.clone())
        .collect::<Vec<_>>();
    core.db.save_notification_sources(planned).await?;
    for id in changed {
        core.revoke_source_locked(&mut runtime, &id).await?;
        core.db.consolidate_notifications(Some(&id)).await?;
    }
    drop(runtime);
    core.changed();
    // Adding a selection does not silently enable notification collection.
    Ok(())
}

pub async fn recheck_notifications(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    let status = tokio::task::spawn_blocking(crate::platform::notifications::refresh_access_status)
        .await
        .map_err(|_| "通知能力检查失败，请重试")?;
    core.runtime.lock().await.notification_access = status;
    core.changed();
    Ok(())
}

pub async fn get_automation_runs(
    core: App<'_>,
    cursor: Option<(i64, String)>,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let mut items = core.db.runs_page(cursor).await?;
    let more = items.len() > 50;
    items.truncate(50);
    let next = if more {
        items.last().map(|r| (r.started_at, r.id.clone()))
    } else {
        None
    };
    core.require_history_unlocked().await?;
    Ok(json!({"items":items,"next_cursor":next}))
}

pub async fn mail_setup(
    core: App<'_>,
    draft: Source,
    password: String,
    save: bool,
) -> Result<super::mail_setup::Outcome, String> {
    core.require_history_unlocked().await?;
    super::mail_setup::authorize_mode(
        &draft.id,
        save,
        crate::storage::config::environment_value("ORIS_IMAP_HOST"),
    )?;
    if save && !password.trim().is_empty() {
        if let Some(old) = core
            .db
            .sources()
            .await?
            .into_iter()
            .find(|s| s.id == draft.id)
        {
            let c: MailConfig =
                serde_json::from_value(old.config).map_err(|_| "现有邮箱配置无效")?;
            #[cfg(all(target_os = "macos", feature = "isolated-release"))]
            if crate::storage::env_file::global()?.origin(&c.secret_env) == Some("process_env") {
                return Err("授权码由启动环境提供，请在启动环境中修改".into());
            }
        }
    }
    let id = draft.id.clone();
    let enabled = draft.enabled;
    let result = super::mail_setup::run(
        &core.db,
        draft,
        password,
        save,
        crate::integrations::mail::password,
        secrets::set_secret,
        |config, secret| async move {
            crate::integrations::mail::test_with_secret(&config, secret).await
        },
        || core.credentials_changed(true),
    )
    .await?;
    if result.activated {
        core.runtime.lock().await.mail.insert(
            id.clone(),
            if enabled {
                "配置已验证，等待新连接"
            } else {
                "已停用"
            }
            .into(),
        );
    }
    if result.activated && !enabled && core.revoke_source_output(&id).await.is_err() {
        log::warn!("MAIL_DISABLE_OUTPUT_PENDING; details redacted");
    }
    if result.saved {
        core.changed();
    }
    Ok(result)
}

pub async fn plan_mail_review(
    core: App<'_>,
    source_id: String,
    from: String,
    through: String,
) -> Result<super::mail_review::PlanOutcome, String> {
    super::mail_review::plan(&core, source_id, from, through).await
}
pub async fn start_mail_review(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    let config = core.settings.read().await.summary.clone();
    if !crate::integrations::services::review_missing(
        &config,
        secrets::get_secret("summary").ok().flatten().is_some(),
    )
    .is_empty()
    {
        return Err("请先在AI摘要设置中填写有效服务地址、模型与可用密钥".into());
    }
    core.db.queue_review(&id).await?;
    core.changed();
    let owned = core.inner().clone();
    core.spawn_background(async move {
        super::mail_review::execute(owned, id).await;
    });
    Ok(())
}
pub async fn get_mail_reviews(core: App<'_>) -> Result<Vec<Value>, String> {
    core.require_history_unlocked().await?;
    let mut rows = core.db.review_history().await?;
    let mut output = Vec::new();
    for row in &mut rows {
        let (total, done, failed) = core.db.review_counts(&row.id).await?;
        row.total = total;
        row.completed = done;
        row.failed = failed;
        if row.state == "completed" && done < total {
            row.state = if done + failed < total {
                "interrupted"
            } else {
                "partial"
            }
            .into();
        }
        let mut value = serde_json::to_value(&row).map_err(|_| "回顾状态无法读取")?;
        let delivery = core.db.review_delivery_view(&row.id).await?;
        value["analysis_started"] = json!(true);
        value["scope_id"] = json!(core.db.review_scope(&row.id).await?);
        value["summary_job"] = json!(delivery.as_ref().map(|(id, _)| id));
        value["summary_status"] = json!(delivery.as_ref().map(|(_, status)| status));
        value["header_only"] = json!(core.db.review_limited_count(&row.id).await?);
        value["can_summarize"] = json!(core.db.review_can_summarize(&row.id).await?);
        output.push(value);
    }
    core.require_history_unlocked().await?;
    Ok(output)
}
pub async fn get_mail_review_items(
    core: App<'_>,
    id: String,
    before: Option<u32>,
    category: Option<String>,
) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let mut items = core.db.review_page(&id, before, category.clone()).await?;
    let missing: Vec<_> = items
        .iter()
        .take(50)
        .filter(|i| i.header.is_none() && i.body_state != "missing")
        .map(|i| i.uid)
        .collect();
    if !missing.is_empty() {
        let run = core.db.review(&id).await?;
        if let Err(error) = super::mail_review::ensure_headers(&core, &run, missing.clone()).await {
            for uid in missing {
                let key = crate::domain::mail_review::identity(
                    &run.account,
                    &run.mailbox,
                    run.uid_validity,
                    uid,
                );
                core.db
                    .set_review_body(&id, &key, Err(format!("标题读取失败：{error}")))
                    .await?;
            }
        }
        items = core.db.review_page(&id, before, category).await?;
    }
    let more = items.len() > 50;
    items.truncate(50);
    let next = if more {
        items.last().map(|i| i.uid)
    } else {
        None
    };
    for item in &mut items {
        item.message = None;
    }
    core.require_history_unlocked().await?;
    Ok(json!({"items":items,"next":next}))
}
pub async fn cancel_mail_review(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.db.cancel_review(&id).await?;
    core.changed();
    Ok(())
}

pub async fn get_mail_review_body(
    core: App<'_>,
    id: String,
    uid: u32,
) -> Result<crate::domain::mail_review::ReviewItem, String> {
    super::mail_review::load_body(&core, id, uid).await
}

pub async fn enqueue_mail_review_summary(core: App<'_>, id: String) -> Result<String, String> {
    core.require_history_unlocked().await?;
    if let Some(job) = core.db.review_delivery(&id).await? {
        if let Some(operation) = super::context::operation_id() {
            core.db
                .link_operation(&operation, "job", &job, "result")
                .await?;
        }
        return Ok(job);
    }
    if !core.db.review_can_summarize(&id).await? {
        return Err("仍有未完成项或没有可用结果，暂不能生成汇总".into());
    }
    let run = core.db.review(&id).await?;
    let source = core
        .db
        .source(&run.source_id)
        .await
        .map_err(|_| "原邮箱来源已删除，不能补入队列")?;
    core.require_history_unlocked().await?;
    core.db.finalize_review(run, source.sensitivity).await?;
    let job = core
        .db
        .review_delivery(&id)
        .await?
        .ok_or("汇总未生成，请检查回顾状态")?;
    core.changed();
    Ok(job)
}

pub async fn replay_mail_review_summary(
    core: App<'_>,
    id: String,
    request_id: String,
) -> Result<String, String> {
    core.require_history_unlocked().await?;
    let settings = core.settings.read().await;
    if core.db.review(&id).await?.output_language != settings.output_language {
        return Err("这次回顾使用其他语言，请按当前语言重新检查日期范围".into());
    }
    if core.runtime.lock().await.presence.locked {
        return Err("请先解锁电脑".into());
    }
    let job = core.db.replay_review_summary(&id, &request_id).await?;
    let mut rt = core.runtime.lock().await;
    rt.manual_grant = Some(job.clone());
    rt.user_paused = false;
    drop(rt);
    core.changed();
    Ok(job)
}

pub async fn reuse_mail_review_results(core: App<'_>, id: String) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let run = core.db.reuse_review_results(&id).await?;
    let mut value = serde_json::to_value(run).map_err(|_| "结果暂不可读")?;
    value["analysis_started"] = json!(true);
    value["reused"] = json!(true);
    value["scope_id"] = json!(core.db.review_scope(&id).await?);
    core.changed();
    Ok(value)
}

pub async fn recheck_sms(core: App<'_>) -> Result<(), String> {
    // Metadata-only capability checks must also work before unlocking history.
    let status = tokio::task::spawn_blocking(crate::platform::sms::cached_access_status)
        .await
        .map_err(|_| "短信权限检查失败")?;
    let mut rt = core.runtime.lock().await;
    let status = crate::platform::sms::merge_probe_status(&rt.sms_access, status);
    if status["available"] != true {
        native::set_sms_codes_allowed(false);
    }
    rt.sms_access = status;
    drop(rt);
    core.changed();
    Ok(())
}

pub async fn save_sms_topics(
    core: App<'_>,
    source_id: String,
    topics: Vec<String>,
) -> Result<Source, String> {
    core.require_history_unlocked().await?;
    core.save_sms_topics(&source_id, topics).await
}

pub async fn get_mail_original(
    core: App<'_>,
    job_id: String,
    event_id: String,
) -> Result<crate::integrations::mail::MailMessage, String> {
    super::mail_review::load_original(&core, job_id, event_id).await
}

pub async fn recover_mail_summary(
    core: App<'_>,
    job_id: String,
    event_id: String,
) -> Result<crate::integrations::mail::MailMessage, String> {
    super::mail_review::recover_original(&core, job_id, event_id).await
}

pub async fn retry_full_translation(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.db.retry_translation(&id).await?;
    core.changed();
    Ok(())
}

pub async fn get_summary_evidence(
    core: App<'_>,
    id: String,
    event_id: String,
) -> Result<crate::domain::model::EventRecord, String> {
    core.require_history_unlocked().await?;
    let job = core.db.job(&id).await?;
    let (events, _) = core.db.summary_events(&job).await?;
    let event = events
        .into_iter()
        .find(|event| event.id == event_id)
        .ok_or("消息不属于此播报记录")?;
    core.require_history_unlocked().await?;
    Ok(event)
}

pub async fn prepare_reading_points(core: App<'_>, id: String, retry: bool) -> Result<(), String> {
    core.require_history_unlocked().await?;
    let mut job = core.db.job(&id).await?;
    let settings = core.settings.read().await.clone();
    job.content.chunk_bytes =
        crate::domain::content::model_chunk_bytes(settings.summary.context_tokens);
    let credential = secrets::get_secret("summary")?
        .map(|s| crate::storage::db::token_hash(&s))
        .unwrap_or_default();
    let key = crate::integrations::reading::key(&job, &settings, &credential);
    let Some(token) = core
        .db
        .claim_reading(&id, key.clone(), settings.output_language.clone(), retry)
        .await?
    else {
        return Ok(());
    };
    let core = core.inner().clone();
    let worker = core.clone();
    core.clone().spawn_background(async move{
        let core=worker;
        static SLOTS:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(1);
        let work=async {
            let waiting=SLOTS.acquire();tokio::pin!(waiting);
            let _permit=loop{tokio::select!{permit=&mut waiting=>break permit.map_err(|_|"要点服务不可用")?,_=tokio::time::sleep(std::time::Duration::from_secs(30))=>{if !core.db.touch_reading(&id,&key,&token).await?{return Err("要点任务已更新".to_string());}}}};
            let (events,_)=core.db.summary_events(&job).await?;
            crate::integrations::reading::derive(&core.db,&job,&key,&token,&events,&settings.output_language,|prompt,input|{
                let core=core.clone();let saved=settings.clone();let credential=credential.clone();let trace=token.clone();let reading_id=id.clone();async move{
                    while core.db.pending_summary_work().await.unwrap_or(true){tokio::time::sleep(std::time::Duration::from_secs(1)).await;}
                    let active=core.settings.read().await.clone();let now=secrets::get_secret("summary")?.map(|s|crate::storage::db::token_hash(&s)).unwrap_or_default();
                    if active.summary.base_url!=saved.summary.base_url||active.summary.model!=saved.summary.model||active.output_language!=saved.output_language||credential!=now{return Err("要点设置已改变，请重新打开要点".into());}
                    let current = core.db.job(&reading_id).await?;
                    if core.db.job_has_private_notifications(&current).await? { return Err("此应用仅播报发件人，正文整理已停止".into()); }
                    crate::integrations::services::SUMMARY_ATTEMPT.scope(trace,crate::integrations::services::CONTENT_STAGE.scope("reading_points".into(),crate::integrations::services::content_json(&saved.summary,prompt,input))).await.map_err(|e|e.message)
                }
            }).await
        };
        let result=tokio::time::timeout(std::time::Duration::from_secs(900),work).await.unwrap_or_else(|_|Err("要点整理达到本轮时间预算，成功步骤已缓存".into()));
        let latest=core.db.job(&id).await;let active=core.settings.read().await.clone();let credential=secrets::get_secret("summary").ok().flatten().map(|s|crate::storage::db::token_hash(&s)).unwrap_or_default();
        let result=if latest.is_ok_and(|job|crate::integrations::reading::key(&job,&active,&credential)==key){result}else{Err("来源或设置已改变，旧要点结果已停止".into())};
        let _=core.db.finish_reading(&id,&key,&token,result).await;core.changed();
    });
    core.changed();
    Ok(())
}
