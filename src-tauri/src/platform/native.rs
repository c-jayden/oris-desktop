// Safe Rust entry points for macOS features implemented in Bridge.swift.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub use crate::platform::face::{
    forget_identity, identity_profile_status, unlock_identity, verify_identity,
};

#[cfg(target_os = "macos")]
// These C-style functions cross the Rust/Swift/C++ boundary. Keep raw pointers inside this layer.
pub(crate) mod ffi {
    use std::ffi::{c_char, c_void};
    extern "C" {
        pub fn oris_native_initialize();
        pub fn oris_session_run();
        pub fn oris_session_stop();
        pub fn oris_user_session_blocked() -> i32;
        pub fn oris_session_set_actions(callback: Option<extern "C" fn(i32)>);
        pub fn oris_session_dispatch(callback: extern "C" fn(*mut c_void), context: *mut c_void);
        pub fn oris_set_activity_callback(callback: Option<extern "C" fn()>);
        pub fn oris_set_block_callback(callback: Option<extern "C" fn()>);
        #[cfg(feature = "desktop")]
        pub fn oris_choose_script() -> *mut c_char;
        pub fn oris_installed_applications() -> *mut c_char;
        pub fn oris_package_signer(path: *const c_char) -> *mut c_char;
        pub fn oris_native_snapshot() -> *mut c_char;
        pub fn oris_permissions_snapshot() -> *mut c_char;
        pub fn oris_native_free(pointer: *mut c_void);
        pub fn oris_request_camera_permission();
        pub fn oris_request_accessibility_permission();
        pub fn oris_request_input_monitoring_permission();
        pub fn oris_notifications_enable(enabled: i32);
        pub fn oris_notifications_drain() -> *mut c_char;
        pub fn oris_camera_devices() -> *mut c_char;
        pub fn oris_camera_preview_start(device_id: *const c_char) -> *mut c_char;
        pub fn oris_camera_preview_frame(session_id: *const c_char) -> *mut c_char;
        pub fn oris_camera_preview_stop(session_id: *const c_char);
        pub fn oris_camera_burst(
            device_id: *const c_char,
            bytes: *mut *mut c_void,
            width: *mut i32,
            height: *mut i32,
            count: *mut i32,
        ) -> i32;
        pub fn oris_identity_read(bytes: *mut *mut c_void, size: *mut i32, allow_ui: i32) -> i32;
        pub fn oris_secret_read(
            name: *const c_char,
            bytes: *mut *mut c_void,
            size: *mut i32,
            allow_ui: i32,
        ) -> i32;
        #[cfg(not(feature = "isolated-release"))]
        pub fn oris_secret_write(name: *const c_char, bytes: *const c_void, size: i32) -> i32;
        #[cfg(not(feature = "isolated-release"))]
        pub fn oris_secret_delete(name: *const c_char) -> i32;
        #[cfg(not(feature = "isolated-release"))]
        pub fn oris_identity_write(bytes: *const c_void, size: i32) -> i32;
        #[cfg(not(feature = "isolated-release"))]
        pub fn oris_identity_forget() -> i32;
        pub fn oris_face_embedding(
            bytes: *const u8,
            width: i32,
            height: i32,
            detector: *const c_char,
            recognizer: *const c_char,
            embedding: *mut f32,
            metrics: *mut f32,
            error: *mut c_char,
            capacity: i32,
        ) -> i32;
    }

    // Copy and parse the native JSON, then release the memory created by Swift.
    pub unsafe fn take_json(pointer: *mut c_char) -> Result<serde_json::Value, String> {
        if pointer.is_null() {
            return Err("Native bridge returned no data".into());
        }
        let value = serde_json::from_slice(std::ffi::CStr::from_ptr(pointer).to_bytes())
            .map_err(|error| error.to_string());
        oris_native_free(pointer.cast());
        value
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
// A permission can be unknown. Do not treat an unknown check as approval.
pub struct PermissionReport {
    pub camera: String,
    pub accessibility: bool,
    pub input_monitoring: bool,
    pub full_disk_access: String,
    pub full_disk_detail: String,
}

/// Query the current process, without requesting permissions or collecting data.
pub fn permissions() -> PermissionReport {
    #[cfg(target_os = "macos")]
    {
        let permission = unsafe { ffi::take_json(ffi::oris_permissions_snapshot()) };
        let (full_disk_access, full_disk_detail) = full_disk_access_probe();
        match permission {
            Ok(value) => PermissionReport {
                camera: value
                    .get("camera")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .into(),
                accessibility: value
                    .get("accessibility")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                input_monitoring: value
                    .get("input_monitoring")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                full_disk_access,
                full_disk_detail,
            },
            Err(error) => PermissionReport {
                camera: "unknown".into(),
                accessibility: false,
                input_monitoring: false,
                full_disk_access,
                full_disk_detail: format!("{full_disk_detail} 原生权限检查失败：{error}"),
            },
        }
    }
    #[cfg(target_os = "windows")]
    {
        return PermissionReport {
            camera: super::windows_camera::permission_status().into(),
            accessibility: true,
            input_monitoring: true,
            full_disk_access: "not_required".into(),
            full_disk_detail:
                "Windows notification access is requested separately when that source is enabled."
                    .into(),
        };
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    PermissionReport {
        camera: "unavailable".into(),
        accessibility: false,
        input_monitoring: false,
        full_disk_access: "unavailable".into(),
        full_disk_detail: "这些权限检查仅适用于 macOS。".into(),
    }
}

#[cfg(target_os = "macos")]
// Test protected file access without reading its contents or changing system permissions.
fn full_disk_access_probe() -> (String, String) {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::PathBuf;

    let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) else {
        return (
            "unavailable".into(),
            "无法获取当前用户的主目录，暂时不能核验完全磁盘访问权限。".into(),
        );
    };
    let home = PathBuf::from(home);
    if !home.is_absolute() {
        return (
            "unavailable".into(),
            "当前用户的主目录路径无效，暂时不能核验完全磁盘访问权限。".into(),
        );
    }
    // First test the resources ORIS actually needs. open(O_RDONLY) is sufficient
    // to exercise file access checks; no bytes, schema, or notification records
    // are read. The per-user privacy database is only a fallback access probe:
    // its contents and TCC grant records are never inspected or modified.
    // Neither a missing file nor a changed notification schema proves denial.
    let targets = [
        ("通知存储", home.join("Library/Group Containers/group.com.apple.usernoted/db2/db")),
        ("通知存储", home.join("Library/Group Containers/group.com.apple.usernoted/db/db")),
        ("通知存储", home.join("Library/Containers/com.apple.notificationcenterui/Data/Library/Application Support/NotificationCenter/db2/db")),
        ("系统隐私存储", home.join("Library/Application Support/com.apple.TCC/TCC.db")),
        ("信息应用的受保护存储", home.join("Library/Messages/chat.db")),
    ];
    let mut denied = false;
    let mut unexpected = None;
    for (label, path) in targets {
        match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW)
            .open(&path)
        {
            Ok(file) => match file.metadata() {
                Ok(metadata) if metadata.is_file() => {
                    return (
                        "authorized".into(),
                        format!("已验证当前应用可只读访问{label}；检查没有读取文件内容。"),
                    );
                }
                Ok(_) => {
                    unexpected =
                        Some("系统受保护的验证目标不是常规文件，暂时无法确认访问权限。".to_string())
                }
                Err(error) => unexpected = Some(format!("无法检查受保护文件的信息：{error}")),
            },
            Err(error)
                if matches!(error.raw_os_error(), Some(libc::EPERM) | Some(libc::EACCES)) =>
            {
                denied = true
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => unexpected = Some(format!("无法核验受保护数据的访问权限：{error}")),
        }
    }
    if denied {
        ("denied".into(), "macOS 拒绝访问受保护的数据。请为 ORIS Desktop 开启“完全磁盘访问权限”，重新打开应用后刷新。文件本身的权限或设备管理策略也可能导致拒绝。".into())
    } else {
        ("unknown".into(), unexpected.unwrap_or_else(|| "尚未找到可用于验证的系统受保护文件；这不代表权限被拒绝。请在系统设置确认权限后重新打开 ORIS 并刷新；若仍无法核验，需要检查当前 macOS 的存储布局。".into()))
    }
}

pub fn initialize() {
    #[cfg(target_os = "windows")]
    super::windows::initialize();
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_native_initialize()
    }
}

/// Register a nonblocking callback for screen lock, system/display sleep, and
/// inactive sessions. The bridge invokes it outside its state lock.
pub fn set_block_callback(callback: extern "C" fn()) {
    #[cfg(target_os = "windows")]
    super::windows::set_block_callback(callback);
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_set_block_callback(Some(callback))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = callback;
}

pub fn snapshot() -> Value {
    #[cfg(target_os = "windows")]
    {
        return super::windows::snapshot();
    }
    #[cfg(target_os = "macos")]
    unsafe {
        match ffi::take_json(ffi::oris_native_snapshot()) {
            Ok(value) => value,
            Err(error) => {
                json!({"locked": true, "idle_seconds": 0.0,
                "input_source_pid": -1, "input_is_synthetic": true, "accessibility": false,
                "input_monitoring": false, "input_tap_active": false,
                "camera_permission": "unavailable", "camera_busy": false,
                "microphone_busy": false, "microphone_status": "unknown", "microphone_detail": "Native bridge unavailable", "error": error})
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    json!({"locked": true, "idle_seconds": 0.0, "input_source_pid": -1,
        "input_is_synthetic": true, "accessibility": false, "input_monitoring": false,
        "input_tap_active": false, "camera_permission": "unavailable",
        "camera_busy": false, "microphone_busy": false, "microphone_status": "unknown",
        "microphone_detail": "Input device activity requires macOS CoreAudio", "error": "Native presence sensing requires macOS"})
}

pub fn request_camera_permission() {
    #[cfg(target_os = "windows")]
    {
        let _ = open_settings("camera");
    }
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_request_camera_permission()
    }
}

pub fn request_accessibility_permission() {
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_request_accessibility_permission()
    }
}

pub fn request_input_monitoring_permission() {
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_request_input_monitoring_permission()
    }
}

pub fn set_notifications_enabled(enabled: bool) {
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_notifications_enable(i32::from(enabled))
    }
    #[cfg(not(target_os = "macos"))]
    let _ = enabled;
}

pub fn installed_applications() -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        return super::windows::installed_applications();
    }
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::take_json(ffi::oris_installed_applications())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Ok(json!([]))
    }
}

#[cfg(feature = "desktop")]
pub fn choose_script() -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        return super::windows::choose_script();
    }
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::take_json(ffi::oris_choose_script())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("文件选择仅支持 macOS".into())
    }
}

pub fn set_activity_callback(callback: extern "C" fn()) {
    #[cfg(target_os = "windows")]
    super::windows::set_activity_callback(callback);
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_set_activity_callback(Some(callback));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = callback;
}

// Only fixed OS settings destinations are accepted, never arbitrary commands.
pub fn open_settings(pane: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use ::windows::core::PCWSTR;
        use ::windows::Win32::UI::Shell::ShellExecuteW;
        use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let uri = match pane {
            "camera" => {
                super::windows_camera::retry_permission();
                "ms-settings:privacy-webcam"
            }
            "notifications" | "notification" | "full_disk_access" => {
                "ms-settings:privacy-notifications"
            }
            "microphone" => "ms-settings:privacy-microphone",
            "focus" => "ms-settings:quiethours",
            "calendar" => "ms-settings:privacy-calendar",
            "accessibility" | "input_monitoring" => "ms-settings:easeofaccess",
            _ => return Err("Unknown Windows settings pane".into()),
        };
        let value: Vec<u16> = uri.encode_utf16().chain(Some(0)).collect();
        let operation: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
        let handle = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(operation.as_ptr()),
                PCWSTR(value.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if handle.0 as isize <= 32 {
            return Err("Could not open Windows Settings".into());
        }
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let suffix = match pane {
            "camera" => "Privacy_Camera",
            "calendar" => "Privacy_Calendars",
            "microphone" => "Privacy_Microphone",
            "accessibility" => "Privacy_Accessibility",
            "input_monitoring" => "Privacy_ListenEvent",
            "full_disk_access" | "notifications" | "notification" => "Privacy_AllFiles",
            _ => return Err("Unknown macOS settings pane".into()),
        };
        std::process::Command::new("/usr/bin/open")
            .arg(format!(
                "x-apple.systempreferences:com.apple.preference.security?{suffix}"
            ))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = pane;
        Err("System settings are unsupported on this platform".into())
    }
}

// Fixed external destination; never accept a credential or arbitrary URL from the webview.
#[cfg(any(feature = "desktop", test))]
pub const MINIMAX_CONSOLE_URL: &str = "https://platform.minimax.cn/console/keys";
#[cfg(feature = "desktop")]
pub fn open_minimax_console() -> Result<(), String> {
    open_external_link(MINIMAX_CONSOLE_URL)
}
#[cfg(feature = "desktop")]
pub fn open_external_link(value: &str) -> Result<(), String> {
    let url = reqwest::Url::parse(value).map_err(|_| "链接地址无效")?;
    if !matches!(url.scheme(), "https" | "http" | "mailto")
        || !url.username().is_empty()
        || url.password().is_some()
        || value.chars().any(char::is_control)
    {
        return Err("仅支持网页与邮件链接".into());
    }
    let destination = url.as_str();
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(destination)
            .spawn()
            .map(|_| ())
            .map_err(|_| "无法打开默认浏览器".into())
    }
    #[cfg(target_os = "windows")]
    {
        use ::windows::{
            core::PCWSTR,
            Win32::{UI::Shell::ShellExecuteW, UI::WindowsAndMessaging::SW_SHOWNORMAL},
        };
        let operation: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
        let url: Vec<u16> = destination.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(operation.as_ptr()),
                PCWSTR(url.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        return if handle.0 as isize > 32 {
            Ok(())
        } else {
            Err("无法打开默认浏览器".into())
        };
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("当前平台不支持打开默认浏览器".into())
    }
}

pub fn capabilities() -> Value {
    #[cfg(target_os = "windows")]
    {
        let notifications = super::windows_notifications::access_status();
        return json!({"platform":"windows", "camera_assist":true,
            "notifications":notifications["available"].as_bool().unwrap_or(false),
            "notification_status":notifications["status"].as_str().unwrap_or("unknown"),
            "input_activity":true,"history_face_unlock":true});
    }
    #[cfg(target_os = "macos")]
    {
        let notifications = super::notifications::access_status();
        json!({"platform":"macos", "camera_assist":true,
            "notifications":notifications["available"].as_bool().unwrap_or(false),
            "notification_status":notifications["status"].as_str().unwrap_or("unknown"),
            "input_activity":true,"history_face_unlock":true})
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    json!({"platform":std::env::consts::OS,"camera_assist":false,"notifications":false,
        "notification_status":"unsupported","input_activity":false,"history_face_unlock":false})
}

/// Invoke on the Tauri UI thread. The Windows consent operation is asynchronous;
/// refresh capabilities afterward to observe approval, dismissal or denial.
pub fn request_notification_permission() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        return super::windows_notifications::request_permission();
    }
    #[cfg(target_os = "macos")]
    {
        open_settings("notifications")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    Err("Notification listening is unsupported on this platform".into())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn show_code_alert(
    id: &str,
    source: &str,
    subject: &str,
    code: &str,
    expires_at: i64,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn oris_code_alert_present(payload: *const std::ffi::c_char) -> i32;
        }
        let payload = serde_json::json!({"id":id,"source":source,"subject":subject,"code":code,"expires_at":expires_at}).to_string();
        let payload = std::ffi::CString::new(payload).map_err(|_| "验证码提醒格式无效")?;
        if unsafe { oris_code_alert_present(payload.as_ptr()) } == 1 {
            Ok(())
        } else {
            Err("验证码提醒未展示".into())
        }
    }
    #[cfg(target_os = "windows")]
    {
        let id = std::ffi::CString::new(id).map_err(|_| "验证码提醒格式无效")?;
        let source = std::ffi::CString::new(source).map_err(|_| "验证码提醒格式无效")?;
        let subject = std::ffi::CString::new(subject).map_err(|_| "验证码提醒格式无效")?;
        let code = std::ffi::CString::new(code).map_err(|_| "验证码提醒格式无效")?;
        if unsafe {
            super::windows::ffi::oris_win_code_alert_present(
                id.as_ptr(),
                source.as_ptr(),
                subject.as_ptr(),
                code.as_ptr(),
                expires_at,
            )
        } == 1
        {
            Ok(())
        } else {
            Err("验证码提醒未展示".into())
        }
    }
}

// The native gate also protects already queued SMS alerts and manual retry.
pub fn set_sms_codes_allowed(allowed: bool) {
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" {
            fn oris_code_alert_set_sms_allowed(allowed: i32);
        }
        oris_code_alert_set_sms_allowed(i32::from(allowed));
    }
    #[cfg(target_os = "windows")]
    unsafe {
        super::windows::ffi::oris_win_code_alert_set_sms_allowed(i32::from(allowed));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = allowed;
}

// Update app-owned native labels on the main queue; system permission dialogs stay OS-owned.
pub fn set_ui_language(language: &str) {
    crate::domain::ui_language::set(language);
    #[cfg(target_os = "macos")]
    if let Ok(payload) =
        std::ffi::CString::new(crate::domain::ui_language::native_catalog(language).to_string())
    {
        unsafe {
            unsafe extern "C" {
                fn oris_ui_set_language(payload: *const std::ffi::c_char);
            }
            oris_ui_set_language(payload.as_ptr());
        }
    }
    #[cfg(target_os = "windows")]
    {
        use crate::domain::ui_language::text;
        let to_c = |s: String| std::ffi::CString::new(s).unwrap_or_default();
        let skip = to_c(text(language, "跳过", &[]));
        let handled = to_c(text(language, "已处理", &[]));
        let snooze = to_c(text(language, "延后 10 分钟", &[]));
        let close_tip = to_c(text(language, "关闭", &[]));
        let copy_btn = to_c(text(language, "复制", &[]));
        let copied = to_c(text(language, "已复制到剪贴板", &[]));
        let failed = to_c(text(language, "复制失败，请重试", &[]));
        let (prefix, suffix) = if language == "en" {
            ("From ", " · Verification code")
        } else {
            ("来自 ", " · 验证码")
        };
        let prefix = to_c(prefix.into());
        let suffix = to_c(suffix.into());
        let default_source = to_c(text(language, "邮件", &[]));
        let default_purpose = to_c(text(language, "身份验证", &[]));
        unsafe {
            super::windows::ffi::oris_win_overlay_set_labels(
                skip.as_ptr(),
                handled.as_ptr(),
                snooze.as_ptr(),
                close_tip.as_ptr(),
                copy_btn.as_ptr(),
                copied.as_ptr(),
                failed.as_ptr(),
                prefix.as_ptr(),
                suffix.as_ptr(),
                default_source.as_ptr(),
                default_purpose.as_ptr(),
            );
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = language;
}

pub fn captions_supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

/// Detect whether the selected output device (`"default"` or an explicit device name)
/// is a built-in speaker. Returns `Some(true)` for built-in speakers, `Some(false)` for
/// external/headphones, or `None` when the platform or device cannot be verified.
pub fn output_device_builtin_state(device_name: &str) -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn oris_output_device_builtin_state(name: *const std::ffi::c_char) -> i32;
        }
        let Ok(cstr) = std::ffi::CString::new(device_name) else {
            return None;
        };
        match unsafe { oris_output_device_builtin_state(cstr.as_ptr()) } {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        }
    }
    #[cfg(target_os = "windows")]
    {
        let Ok(cstr) = std::ffi::CString::new(device_name) else {
            return None;
        };
        match unsafe { super::windows::ffi::oris_win_output_device_builtin_state(cstr.as_ptr()) } {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = device_name;
        None
    }
}

pub fn show_caption(
    id: &str,
    source: &str,
    text: &str,
    subtitle_only: bool,
    notice: Option<&str>,
    is_reminder: bool,
    duration_ms: u64,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn oris_caption_present(payload: *const std::ffi::c_char) -> i32;
        }
        let payload = serde_json::json!({
            "id": id,
            "source": source,
            "text": text,
            "subtitle_only": subtitle_only,
            "notice": notice,
            "is_reminder": is_reminder,
            "duration_ms": duration_ms,
        })
        .to_string();
        if let Ok(cstr) = std::ffi::CString::new(payload) {
            return unsafe { oris_caption_present(cstr.as_ptr()) == 1 };
        }
        false
    }
    #[cfg(target_os = "windows")]
    {
        let Ok(id) = std::ffi::CString::new(id) else {
            return false;
        };
        let Ok(source) = std::ffi::CString::new(source) else {
            return false;
        };
        let Ok(text) = std::ffi::CString::new(text) else {
            return false;
        };
        let notice_c = notice.and_then(|v| std::ffi::CString::new(v).ok());
        let notice_ptr = notice_c.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
        unsafe {
            super::windows::ffi::oris_win_caption_present(
                id.as_ptr(),
                source.as_ptr(),
                text.as_ptr(),
                i32::from(subtitle_only),
                notice_ptr,
                i32::from(is_reminder),
                duration_ms,
            ) == 1
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (
            id,
            source,
            text,
            subtitle_only,
            notice,
            is_reminder,
            duration_ms,
        );
        false
    }
}

pub fn finish_caption(id: &str) {
    #[cfg(any(target_os = "macos", windows))]
    if let Ok(id) = std::ffi::CString::new(id) {
        unsafe extern "C" {
            fn oris_caption_finished(id: *const std::ffi::c_char);
        }
        unsafe {
            oris_caption_finished(id.as_ptr());
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = id;
}

pub fn hide_caption() {
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" {
            fn oris_caption_hide();
        }
        oris_caption_hide();
    }
    #[cfg(target_os = "windows")]
    unsafe {
        super::windows::ffi::oris_win_caption_hide();
    }
}

#[cfg(target_os = "windows")]
pub fn hide_code_alert() {
    unsafe {
        super::windows::ffi::oris_win_code_alert_hide();
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn set_caption_action_callback(
    callback: Option<extern "C" fn(*const std::ffi::c_char, *const std::ffi::c_char)>,
) {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn oris_caption_set_action_callback(
                callback: Option<extern "C" fn(*const std::ffi::c_char, *const std::ffi::c_char)>,
            );
        }
        unsafe {
            oris_caption_set_action_callback(callback);
        }
    }
    #[cfg(target_os = "windows")]
    unsafe {
        super::windows::ffi::oris_win_caption_set_action_callback(callback);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub all_day: bool,
    pub in_progress: bool,
    pub calendar: String,
}

pub fn calendar_permission() -> String {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn oris_calendar_permission() -> *mut std::ffi::c_char;
        }
        unsafe { ffi::take_json(oris_calendar_permission()) }
            .ok()
            .and_then(|v| v.get("status").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| "denied".into())
    }
    #[cfg(not(target_os = "macos"))]
    {
        "unsupported".into()
    }
}

pub fn request_calendar_permission() {
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" {
            fn oris_request_calendar_permission();
        }
        oris_request_calendar_permission();
    }
}

pub fn calendar_today_events() -> Vec<CalendarEvent> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn oris_calendar_today_events() -> *mut std::ffi::c_char;
        }
        unsafe { ffi::take_json(oris_calendar_today_events()) }
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

pub fn session_blocked() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe { ffi::oris_user_session_blocked() != 0 }
    }
    #[cfg(not(target_os = "macos"))]
    {
        snapshot()["locked"].as_bool().unwrap_or(true)
    }
}
#[cfg(test)]
mod console_link_tests {
    #[test]
    fn only_the_requested_https_destination_is_exposed() {
        let url = reqwest::Url::parse(super::MINIMAX_CONSOLE_URL).unwrap();
        assert_eq!(url.as_str(), "https://platform.minimax.cn/console/keys");
        assert!(
            url.query().is_none()
                && url.fragment().is_none()
                && url.username().is_empty()
                && url.password().is_none()
        );
    }
}
