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
        pub fn oris_set_activity_callback(callback: Option<extern "C" fn()>);
        pub fn oris_set_block_callback(callback: Option<extern "C" fn()>);
        pub fn oris_choose_script() -> *mut c_char;
        pub fn oris_installed_applications() -> *mut c_char;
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
        pub fn oris_secret_write(name: *const c_char, bytes: *const c_void, size: i32) -> i32;
        pub fn oris_secret_delete(name: *const c_char) -> i32;
        pub fn oris_identity_write(bytes: *const c_void, size: i32) -> i32;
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

impl PermissionReport {
    pub fn is_ready(&self) -> bool {
        self.camera == "authorized"
            && self.accessibility
            && self.input_monitoring
            && self.full_disk_access == "authorized"
    }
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
    #[cfg(not(target_os = "macos"))]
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
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_native_initialize()
    }
}

/// Register a nonblocking callback for screen lock, system/display sleep, and
/// inactive sessions. The bridge invokes it outside its state lock.
pub fn set_block_callback(callback: extern "C" fn()) {
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_set_block_callback(Some(callback))
    }
    #[cfg(not(target_os = "macos"))]
    let _ = callback;
}

pub fn snapshot() -> Value {
    #[cfg(target_os = "macos")]
    unsafe {
        match ffi::take_json(ffi::oris_native_snapshot()) {
            Ok(value) => return value,
            Err(error) => {
                return json!({"locked": true, "idle_seconds": 0.0,
                "input_source_pid": -1, "input_is_synthetic": true, "accessibility": false,
                "input_monitoring": false, "input_tap_active": false,
                "camera_permission": "unavailable", "camera_busy": false,
                "microphone_busy": false, "microphone_status": "unknown", "microphone_detail": "Native bridge unavailable", "error": error})
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    json!({"locked": true, "idle_seconds": 0.0, "input_source_pid": -1,
        "input_is_synthetic": true, "accessibility": false, "input_monitoring": false,
        "input_tap_active": false, "camera_permission": "unavailable",
        "camera_busy": false, "microphone_busy": false, "microphone_status": "unknown",
        "microphone_detail": "Input device activity requires macOS CoreAudio", "error": "Native presence sensing requires macOS"})
}

pub fn request_camera_permission() {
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
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::take_json(ffi::oris_installed_applications())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(json!([]))
    }
}

pub fn choose_script() -> Result<Value, String> {
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::take_json(ffi::oris_choose_script())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("文件选择仅支持 macOS".into())
    }
}

pub fn set_activity_callback(callback: extern "C" fn()) {
    #[cfg(target_os = "macos")]
    unsafe {
        ffi::oris_set_activity_callback(Some(callback));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = callback;
}
