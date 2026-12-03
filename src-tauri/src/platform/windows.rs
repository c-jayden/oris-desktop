// Windows implementation behind the platform-neutral native entry points.
use serde_json::{json, Value};
use std::ffi::{c_char, c_void, CStr};

pub(crate) mod ffi {
    use super::{c_char, c_void};
    extern "C" {
        pub fn oris_win_initialize();
        pub fn oris_win_snapshot() -> *mut c_char;
        pub fn oris_win_free(value: *mut c_void);
        pub fn oris_win_blocked() -> i32;
        pub fn oris_win_device_generation() -> u64;
        pub fn oris_win_attach_child_job(pid: u32, error: *mut i32) -> *mut c_void;
        pub fn oris_win_close_child_job(handle: *mut c_void);
        pub fn oris_win_set_block_callback(callback: extern "C" fn());
        pub fn oris_win_set_activity_callback(callback: extern "C" fn());
        pub fn oris_win_choose_script(title: *const u16) -> *mut c_char;
        pub fn oris_win_output_device_builtin_state(name: *const c_char) -> i32;
        pub fn oris_win_begin_media_duck() -> u32;
        pub fn oris_win_end_media_duck(token: u32);
        pub fn oris_win_restore_all_media_ducks();
        pub fn oris_win_caption_present(
            id: *const c_char,
            source: *const c_char,
            text: *const c_char,
            subtitle_only: i32,
            notice: *const c_char,
            is_reminder: i32,
            duration_ms: u64,
        ) -> i32;
        pub fn oris_win_caption_hide();
        pub fn oris_win_caption_set_action_callback(
            callback: Option<extern "C" fn(*const c_char, *const c_char)>,
        );
        pub fn oris_win_code_alert_present(
            id: *const c_char,
            source: *const c_char,
            subject: *const c_char,
            code: *const c_char,
            expires_at_ms: i64,
        ) -> i32;
        pub fn oris_win_code_alert_hide();
        pub fn oris_win_code_alert_set_sms_allowed(allowed: i32);
        pub fn oris_win_overlay_set_labels(
            skip: *const c_char,
            handled: *const c_char,
            snooze: *const c_char,
            close_tip: *const c_char,
            copy_btn: *const c_char,
            copied_status: *const c_char,
            copy_failed_status: *const c_char,
            code_from_prefix: *const c_char,
            code_from_suffix: *const c_char,
            default_source: *const c_char,
            default_purpose: *const c_char,
        );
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
}

pub(crate) unsafe fn take_json(pointer: *mut c_char) -> Result<Value, String> {
    if pointer.is_null() {
        return Err("Windows adapter returned no data".into());
    }
    let result =
        serde_json::from_slice(CStr::from_ptr(pointer).to_bytes()).map_err(|e| e.to_string());
    ffi::oris_win_free(pointer.cast());
    result
}

pub fn initialize() {
    unsafe { ffi::oris_win_initialize() };
}
pub fn blocked() -> bool {
    unsafe { ffi::oris_win_blocked() != 0 }
}
pub fn set_block_callback(callback: extern "C" fn()) {
    unsafe { ffi::oris_win_set_block_callback(callback) };
}
pub fn set_activity_callback(callback: extern "C" fn()) {
    unsafe { ffi::oris_win_set_activity_callback(callback) };
}

pub fn snapshot() -> Value {
    let mut value = unsafe { take_json(ffi::oris_win_snapshot()) }.unwrap_or_else(|error| {
        json!({
            "locked":true, "idle_seconds":0.0, "input_is_synthetic":false,
            "microphone_status":"unsupported", "error":error
        })
    });
    value["camera_permission"] = json!(super::windows_camera::permission_status());
    if value.get("camera_busy").is_none() {
        value["camera_busy"] = json!(false);
    }
    if value.get("camera_busy_status").is_none() {
        value["camera_busy_status"] = json!("unsupported");
    }
    value["camera_preview_active"] = json!(super::windows_camera::preview_active());
    value
}

pub struct ChildJob(usize);
impl ChildJob {
    pub fn attach(pid: u32) -> Result<Self, String> {
        let mut error = 0;
        let handle = unsafe { ffi::oris_win_attach_child_job(pid, &mut error) };
        if handle.is_null() {
            return Err(format!(
                "Could not isolate the script process (Windows code {error})"
            ));
        }
        Ok(Self(handle as usize))
    }
}
impl Drop for ChildJob {
    fn drop(&mut self) {
        unsafe { ffi::oris_win_close_child_job(self.0 as *mut c_void) };
    }
}

pub fn choose_script() -> Result<Value, String> {
    let title: Vec<u16> = crate::domain::ui_language::text(
        crate::domain::ui_language::current(),
        "选择要运行的脚本或程序",
        &[],
    )
    .encode_utf16()
    .chain(Some(0))
    .collect();
    std::thread::spawn(move || {
        let value = unsafe { take_json(ffi::oris_win_choose_script(title.as_ptr())) }?;
        if let Some(error) = value["error"].as_str() {
            return Err(error.to_owned());
        }
        Ok(value)
    })
    .join()
    .map_err(|_| "File chooser thread stopped".to_string())?
}

pub fn installed_applications() -> Result<Value, String> {
    use std::os::windows::process::CommandExt;
    // This documented Start menu inventory includes the AUMID used by notifications.
    // No notification body, running process command line, or account data is queried.
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
            "[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new(); @(Get-StartApps | Select-Object Name,AppID) | ConvertTo-Json -Compress"])
        .creation_flags(0x08000000)
        .output().map_err(|error| format!("Could not list installed applications: {error}"))?;
    if !output.status.success() {
        return Err("Windows Start menu inventory is unavailable".into());
    }
    let apps: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Windows returned an invalid app inventory".to_string())?;
    let items = match apps {
        Value::Array(items) => items,
        Value::Null => vec![],
        item => vec![item],
    };
    Ok(Value::Array(
        items
            .into_iter()
            .filter_map(|item| {
                let id = item["AppID"].as_str()?;
                let name = item["Name"].as_str()?;
                Some(json!({"bundle_id":id,"name":name,"aliases":[name],"icon":null}))
            })
            .collect(),
    ))
}

// Shared with the independent clients; no C++ or WebView initialization needed.
#[cfg(not(feature = "isolated-release"))]
pub use super::windows_credentials::{delete_protected, read_protected, write_protected};
