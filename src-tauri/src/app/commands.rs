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
pub async fn set_muted(core: App<'_>, muted: bool) -> Result<(), String> {
    core.set_muted(muted).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn check_and_speak(core: App<'_>) -> Result<(), String> {
    core.inner().check_and_speak().await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn configure_history_password(core: App<'_>, password: String) -> Result<(), String> {
    core.configure_history_password(password).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn unlock_history(core: App<'_>, password: String) -> Result<(), String> {
    core.unlock_history(password).await
}
#[tauri::command]
pub async fn lock_history(core: App<'_>) -> Result<(), String> {
    core.lock_history().await;
    Ok(())
}
#[tauri::command]
pub async fn unlock_history_face(core: App<'_>) -> Result<(), String> {
    core.inner().unlock_history_face().await
}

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
    core.require_history_unlocked().await?;
    let verify_listener=patch.get("server").is_some();
    let settings=core.update_settings(patch).await?;
    if verify_listener {
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(22);
        loop {
            let (running,bound,error)={let rt=core.runtime.lock().await;(rt.api_running,rt.api_bound.clone(),rt.api_error.clone())};
            if !settings.server.enabled && bound.is_none() {break;}
            if running && bound.as_ref().is_some_and(|b|b.host==settings.server.host && b.port==settings.server.port) {
                if tokio::time::timeout(std::time::Duration::from_millis(500),tokio::net::TcpStream::connect(("127.0.0.1",settings.server.port))).await.is_ok_and(|r|r.is_ok()){break;}
            }
            if std::time::Instant::now()>deadline {return Err(format!("设置已保存，但监听尚未生效：{}",error.unwrap_or_else(||"切换等待超时，请重新检测连接状态".into())));}
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    Ok(settings.api_value())
}
#[tauri::command(rename_all = "snake_case")]
pub async fn save_secret(core: App<'_>, name: String, value: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    if name.starts_with("mail:") { return Err("邮箱授权码请在编辑邮箱中使用保存并测试，避免未经验证切换正在使用的连接".into()); }
    if name != "minimax" && name != "summary" { return Err("未知凭据类型".into()); }
    if secrets::get_secret_origin(&name) == "env" {
        return Err("此凭据由 .env 提供，请修改 .env 并重启应用".into());
    }
    if value.trim().is_empty() { return Ok(()); }
    let mail = name.starts_with("mail:");
    tokio::task::spawn_blocking(move || secrets::set_secret(&name, &value))
        .await.map_err(|_| "凭据保存任务异常；内容已隐藏")??;
    core.credentials_changed(mail);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_secret(core: App<'_>, name: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    if name != "minimax" && name != "summary" { return Err("未知密钥类型".into()); }
    tokio::task::spawn_blocking(move || secrets::delete_secret(&name))
        .await.map_err(|_| "密钥移除任务异常")??;
    core.changed(); Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn create_source(core: App<'_>, name: String, kind: String) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    core.create_source(name, kind).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn save_source(core: App<'_>, source: Source) -> Result<Source, String> {
    core.require_history_unlocked().await?;
    core.save_source(source).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn rotate_source_token(core: App<'_>, id: String) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    core.rotate_token(&id).await
}
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_source(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    if id == "local-ui" {
        return Err("不能删除本机播报来源".into());
    }
    let is_sms=core.db.source(&id).await?.kind=="sms";
    let _sms_guard=if is_sms {Some(core.sms_policy.lock().await)}else{None};
    if is_sms { native::set_sms_codes_allowed(false); }
    if id == "mail-env" && crate::storage::config::environment_value("ORIS_IMAP_HOST").is_some() { return Err("此邮箱由环境配置管理，请移除对应 ORIS_IMAP_* 变量后重启".into()); }
    let source = core.db.source(&id).await?;
    core.db.delete_source(&id).await?;
    core.revoke_source_output(&id).await?;
    if source.kind == "mail" {
        let revision=source.config.get("credential_id").and_then(Value::as_str).filter(|v|v.starts_with(&format!("{id}-"))).unwrap_or(&id);
        if secrets::delete_secret(&format!("mail:{revision}")).is_err() { log::warn!("SOURCE_CREDENTIAL_CLEANUP_PENDING; detail=redacted"); }
    }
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
    core.require_history_unlocked().await?;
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
            core.app.run_on_main_thread(move || {
                let _ = sender.send(native::request_notification_permission());
            }).map_err(|error| error.to_string())?;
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
#[tauri::command(rename_all = "snake_case")]
pub async fn test_connection(
    core: App<'_>,
    kind: String,
    source_id: Option<String>,
) -> Result<String, String> {
    core.require_history_unlocked().await?;
    core.test_connection(&kind, source_id).await
}
#[tauri::command(rename_all = "snake_case")]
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
    core.db.save_automation(&rule).await?;
    core.changed();
    Ok(rule)
}
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_automation(core: App<'_>, id: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    core.db.delete_automation(&id).await?;
    core.changed();
    Ok(())
}
#[tauri::command(rename_all = "snake_case")]
pub async fn clear_history(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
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

// Only saved provider settings and backend-held credentials are used for discovery.
#[tauri::command]
pub async fn get_available_voices(core: App<'_>) -> Result<Vec<crate::integrations::services::Voice>, String> {
    core.require_history_unlocked().await?;
    let settings = core.settings.read().await.clone();
    let config = settings.speech.clone();
    let voices = crate::integrations::services::available_voices(&config).await?;
    core.require_history_unlocked().await?;
    if {let current=core.settings.read().await; current.speech.base_url != config.base_url || current.output_language != settings.output_language} {
        return Err("服务地址已更改，请刷新音色列表".into());
    }
    Ok(voices.into_iter().filter(|voice| voice.language == settings.output_language).collect())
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
    core.require_history_unlocked().await?;
    {
        let rt = core.runtime.lock().await;
        if rt.presence.locked {
            return Err("请先解锁电脑".into());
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
    core.require_history_unlocked().await?;
    if core.runtime.lock().await.presence.locked {
        crate::platform::camera::stop_preview(None)?;
        return Err("电脑已锁屏，摄像头预览已停止".into());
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
        core.db.source(id).await?.config.get("secret_env").and_then(Value::as_str).map(str::to_owned)
    } else { None };
    let result = tokio::task::spawn_blocking(move || {
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        { crate::storage::legacy_credentials::retry_with_reference(&name, reference.as_deref()) }
        #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
        { secrets::authorize_secret(&name) }
    })
        .await
        .map_err(|e| e.to_string())?;
    if result.is_ok() { core.credentials_changed(mail); } else { core.changed(); }
    result
}

#[tauri::command]
pub async fn choose_script() -> Result<Value, String> {
    tokio::task::spawn_blocking(native::choose_script)
        .await
        .map_err(|e| e.to_string())?
}


#[tauri::command]
pub async fn open_logs_folder(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    let path = crate::storage::paths::data_dir(&core.app)?.join("logs");
    #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
    let path = { use tauri::Manager; core.app.path().app_log_dir().map_err(|e| e.to_string())? };
    std::fs::create_dir_all(&path).map_err(|_| "无法创建日志目录")?;
    #[cfg(target_os = "macos")]
    { std::process::Command::new("/usr/bin/open").arg(path).spawn().map_err(|_| "无法打开日志目录")?; Ok(()) }
    #[cfg(not(target_os = "macos"))]
    { let _ = path; Err("请在应用数据目录中查看日志".into()) }
}

#[tauri::command]
pub async fn open_config_folder(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    #[cfg(target_os = "macos")]
    { std::process::Command::new("/usr/bin/open").arg(crate::storage::paths::data_dir(&core.app)?).spawn().map_err(|_| "无法打开配置目录")?; Ok(()) }
    #[cfg(not(target_os = "macos"))]
    { Err("此平台暂不支持打开配置目录".into()) }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clear_environment_override(core: App<'_>, variable: String) -> Result<(), String> {
    core.require_history_unlocked().await?;
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    {
        let undo = crate::storage::config::clear_file_override(&variable)?;
        if let Err(error) = core.update_settings(json!({})).await {
            crate::storage::env_file::global()?.undo(undo).map_err(|_| "覆盖项已变更，但运行配置未生效且回退遇到外部改动；请重新启动检查")?;
            return Err(error);
        }
        core.changed(); Ok(())
    }
    #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
    { let _ = variable; Err("开发版请在启动环境中修改覆盖项".into()) }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn adopt_legacy_theme(core: App<'_>, theme: String) -> Result<(), String> {
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    if let Some(files) = core.db.files.clone() {
        if !files.theme_pending() { return Ok(()); }
        let theme_for_file = theme.clone();
        core.db.call(move |_| files.adopt_theme(&theme_for_file)).await?;
        let saved = core.db.settings().await?;
        core.update_settings(json!({"theme":saved.theme})).await?;
        core.changed();
    }
    Ok(())
}

#[tauri::command]
pub async fn migrate_legacy_credentials(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    {
        let sources = core.db.sources().await?;
        let result = tokio::task::spawn_blocking(move || crate::storage::legacy_credentials::migrate_once(&sources, true)).await.map_err(|_| "旧凭据迁移任务异常")?;
        crate::platform::face::refresh_file_identity()?;
        core.credentials_changed(true); result
    }
    #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
    { Err("开发版仍使用原有凭据存储".into()) }
}

#[tauri::command(rename_all = "snake_case")]
pub fn report_operation_failure(operation: String, category: String) {
    let operation = if operation.len() <= 64 && operation.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) { operation.as_str() } else { "unknown" };
    let category = if matches!(category.as_str(), "timeout" | "permission" | "authentication" | "protocol" | "configuration" | "network" | "unknown") { category.as_str() } else { "unknown" };
    log::warn!("UI_OPERATION_FAILED operation={operation} category={category}; detail=redacted");
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_notification_apps(core: App<'_>, bundle_ids: Vec<String>, source_id: Option<String>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    let catalog = tokio::task::spawn_blocking(native::installed_applications).await.map_err(|_| "无法读取系统应用列表")??;
    let existing = core.db.sources().await?;
    let planned = super::notification_sources::plan(&existing, &bundle_ids, source_id.as_deref(), catalog.as_array().ok_or("系统应用列表格式无效")?)?;
    for source in planned {
        let result = if source_id.is_some() { core.save_source(source).await.map(|_| ()) } else { core.db.save_source(&source, None).await };
        core.changed();
        result.map_err(|_| "通知来源保存未完成；已保存的应用会保留，重新打开选择器可继续，已有应用不会重复添加")?;
    }
    // Adding a selection does not silently enable notification collection.
    Ok(())
}

#[tauri::command]
pub async fn recheck_notifications(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    let status = tokio::task::spawn_blocking(crate::platform::notifications::refresh_access_status).await.map_err(|_| "通知能力检查失败，请重试")?;
    core.runtime.lock().await.notification_access = status;
    core.changed(); Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_automation_runs(core: App<'_>, cursor: Option<(i64, String)>) -> Result<Value, String> {
    core.require_history_unlocked().await?;
    let mut items = core.db.runs_page(cursor).await?;
    let more = items.len() > 50; items.truncate(50);
    let next = if more { items.last().map(|r| (r.started_at, r.id.clone())) } else { None };
    core.require_history_unlocked().await?;
    Ok(json!({"items":items,"next_cursor":next}))
}

#[tauri::command(rename_all="snake_case")]
pub async fn mail_setup(core:App<'_>, draft:Source, password:String, save:bool)->Result<super::mail_setup::Outcome,String>{
    core.require_history_unlocked().await?;
    super::mail_setup::authorize_mode(&draft.id,save,crate::storage::config::environment_value("ORIS_IMAP_HOST"))?;
    if save && !password.trim().is_empty() {
        if let Some(old)=core.db.sources().await?.into_iter().find(|s|s.id==draft.id) {
            let c:MailConfig=serde_json::from_value(old.config).map_err(|_|"现有邮箱配置无效")?;
            #[cfg(all(target_os="macos",feature="isolated-release"))]
            if crate::storage::env_file::global()?.origin(&c.secret_env)==Some("process_env"){return Err("授权码由启动环境提供，请在启动环境中修改".into());}
        }
    }
    let id=draft.id.clone();let enabled=draft.enabled;
    let result=super::mail_setup::run(&core.db,draft,password,save,crate::integrations::mail::password,secrets::set_secret,|config,secret|async move{crate::integrations::mail::test_with_secret(&config,secret).await},||core.credentials_changed(true)).await?;
    if result.activated {core.runtime.lock().await.mail.insert(id.clone(),if enabled {"配置已验证，等待新连接"}else{"已停用"}.into());}
    if result.activated && !enabled {if core.revoke_source_output(&id).await.is_err(){log::warn!("MAIL_DISABLE_OUTPUT_PENDING; details redacted");}}
    if result.saved {core.changed();}
    Ok(result)
}

#[tauri::command(rename_all="snake_case")]
pub async fn plan_mail_review(core:App<'_>,source_id:String,from:String,through:String)->Result<super::mail_review::PlanOutcome,String>{super::mail_review::plan(&core,source_id,from,through).await}
#[tauri::command(rename_all="snake_case")]
pub async fn start_mail_review(core:App<'_>,id:String)->Result<(),String>{
    core.require_history_unlocked().await?;
    let config=core.settings.read().await.summary.clone();
    if !crate::integrations::services::review_missing(&config,secrets::get_secret("summary").ok().flatten().is_some()).is_empty(){return Err("请先在AI摘要设置中填写有效服务地址、模型与可用密钥".into());}
    core.db.queue_review(&id).await?;core.changed();let owned=core.inner().clone();tauri::async_runtime::spawn(async move{super::mail_review::execute(owned,id).await;});Ok(())
}
#[tauri::command(rename_all="snake_case")]
pub async fn get_mail_reviews(core:App<'_>)->Result<Vec<Value>,String>{
    core.require_history_unlocked().await?;let mut rows=core.db.review_history().await?;let mut output=Vec::new();
    for row in &mut rows{let (total,done,failed)=core.db.review_counts(&row.id).await?;row.total=total;row.completed=done;row.failed=failed;
        if row.state=="completed"&&done<total {row.state=if done+failed<total{"interrupted"}else{"partial"}.into();}
        let mut value=serde_json::to_value(&row).map_err(|_|"回顾状态无法读取")?;let delivery=core.db.review_delivery_view(&row.id).await?;value["analysis_started"]=json!(true);value["scope_id"]=json!(core.db.review_scope(&row.id).await?);value["summary_job"]=json!(delivery.as_ref().map(|(id,_)|id));value["summary_status"]=json!(delivery.as_ref().map(|(_,status)|status));value["header_only"]=json!(core.db.review_limited_count(&row.id).await?);value["can_summarize"]=json!(core.db.review_can_summarize(&row.id).await?);output.push(value);
    }core.require_history_unlocked().await?;Ok(output)
}
#[tauri::command(rename_all="snake_case")]
pub async fn get_mail_review_items(core:App<'_>,id:String,before:Option<u32>,category:Option<String>)->Result<Value,String>{
    core.require_history_unlocked().await?;let mut items=core.db.review_page(&id,before,category.clone()).await?;
    let missing:Vec<_>=items.iter().take(50).filter(|i|i.header.is_none() && i.body_state!="missing").map(|i|i.uid).collect();
    if !missing.is_empty(){let run=core.db.review(&id).await?;if let Err(error)=super::mail_review::ensure_headers(&core,&run,missing.clone()).await {for uid in missing {let key=crate::domain::mail_review::identity(&run.account,&run.mailbox,run.uid_validity,uid);core.db.set_review_body(&id,&key,Err(format!("标题读取失败：{error}"))).await?;}}items=core.db.review_page(&id,before,category).await?;}
    let more=items.len()>50;items.truncate(50);let next=if more{items.last().map(|i|i.uid)}else{None};for item in &mut items {item.message=None;}core.require_history_unlocked().await?;Ok(json!({"items":items,"next":next}))
}
#[tauri::command(rename_all="snake_case")]
pub async fn cancel_mail_review(core:App<'_>,id:String)->Result<(),String>{core.require_history_unlocked().await?;core.db.cancel_review(&id).await?;core.changed();Ok(())}

#[tauri::command(rename_all="snake_case")]
pub async fn get_mail_review_body(core:App<'_>,id:String,uid:u32)->Result<crate::domain::mail_review::ReviewItem,String>{super::mail_review::load_body(&core,id,uid).await}

#[tauri::command(rename_all="snake_case")]
pub async fn enqueue_mail_review_summary(core:App<'_>,id:String)->Result<String,String>{
    core.require_history_unlocked().await?;
    if let Some(job)=core.db.review_delivery(&id).await?{return Ok(job);}
    if !core.db.review_can_summarize(&id).await?{return Err("仍有未完成项或没有可用结果，暂不能生成汇总".into());}
    let run=core.db.review(&id).await?;
    let source=core.db.source(&run.source_id).await.map_err(|_|"原邮箱来源已删除，不能补入队列")?;
    core.require_history_unlocked().await?;
    core.db.finalize_review(run,source.sensitivity).await?;
    let job=core.db.review_delivery(&id).await?.ok_or("汇总未生成，请检查回顾状态")?;
    core.changed();Ok(job)
}

#[tauri::command(rename_all="snake_case")]
pub async fn replay_mail_review_summary(core:App<'_>,id:String,request_id:String)->Result<String,String>{core.require_history_unlocked().await?;let settings=core.settings.read().await;if core.db.review(&id).await?.output_language!=settings.output_language{return Err("这次回顾使用其他语言，请按当前语言重新检查日期范围".into());}let job=core.db.replay_review_summary(&id,&request_id).await?;core.changed();Ok(job)}

#[tauri::command(rename_all="snake_case")]
pub async fn reuse_mail_review_results(core:App<'_>,id:String)->Result<Value,String>{
    core.require_history_unlocked().await?;let run=core.db.reuse_review_results(&id).await?;
    let mut value=serde_json::to_value(run).map_err(|_|"结果暂不可读")?;value["analysis_started"]=json!(true);value["reused"]=json!(true);value["scope_id"]=json!(core.db.review_scope(&id).await?);core.changed();Ok(value)
}

#[tauri::command]
pub async fn recheck_sms(core: App<'_>) -> Result<(), String> {
    // Metadata-only capability checks must also work before unlocking history.
    let status=tokio::task::spawn_blocking(crate::platform::sms::cached_access_status).await.map_err(|_|"短信权限检查失败")?;
    let mut rt=core.runtime.lock().await;
    let status=crate::platform::sms::merge_probe_status(&rt.sms_access,status);
    if status["available"]!=true {native::set_sms_codes_allowed(false);}
    rt.sms_access=status;drop(rt);
    core.changed();Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_sms_topics(core: App<'_>, source_id:String, topics:Vec<String>) -> Result<Source,String> {
    core.require_history_unlocked().await?;
    core.save_sms_topics(&source_id,topics).await
}

#[tauri::command]
pub async fn open_minimax_console(core: App<'_>) -> Result<(), String> {
    core.require_history_unlocked().await?;
    native::open_minimax_console()
}
