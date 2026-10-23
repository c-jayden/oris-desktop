// Camera preview data stays in memory and is never part of the saved snapshot.
use serde_json::Value;
use std::sync::Mutex;

static DEFAULT_BINDING: Mutex<()> = Mutex::new(());

fn binding_path() -> Result<std::path::PathBuf, String> {
    #[cfg(target_os = "windows")]
    let directory = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .map(|path| path.join(crate::instance::IDENTIFIER));
    #[cfg(target_os = "macos")]
    let directory = Some(crate::storage::paths::mac_data_dir()?);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let directory: Option<std::path::PathBuf> = None;
    let directory = directory.ok_or("Camera settings directory is unavailable")?;
    if !directory.is_absolute() {
        return Err("Camera settings directory is invalid".into());
    }
    Ok(directory.join("camera-default.json"))
}

fn valid_device(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
}

// Resolve the default only once, including across restarts. A disconnected camera
// must never make presence checks silently start using a different physical device.
pub fn resolve_device(device_id: &str) -> Result<String, String> {
    use std::io::{Read, Write};
    if !valid_device(device_id) {
        return Err("Camera identifier is invalid".into());
    }
    if device_id != "default" {
        return Ok(device_id.to_owned());
    }
    let _guard = DEFAULT_BINDING
        .lock()
        .map_err(|_| "Camera settings are unavailable")?;
    let path = binding_path()?;
    match std::fs::File::open(&path) {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take(4097)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            let id: String = serde_json::from_slice(&bytes)
                .map_err(|_| "Saved camera selection is invalid; select a camera again")?;
            if id == "default" || !valid_device(&id) {
                return Err("Saved camera selection is invalid; select a camera again".into());
            }
            return Ok(id);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Could not read saved camera selection: {error}")),
    }
    let value = devices()?;
    let devices = value.as_array().ok_or("Could not list cameras")?;
    let device = devices
        .iter()
        .find(|device| device["is_default"].as_bool() == Some(true))
        .or_else(|| devices.first())
        .ok_or_else(|| error_text(-3).to_owned())?;
    let id = device["id"]
        .as_str()
        .filter(|id| *id != "default" && valid_device(id))
        .ok_or("Camera returned an invalid identifier")?
        .to_owned();
    let directory = path
        .parent()
        .ok_or("Camera settings directory is invalid")?;
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let temporary = directory.join(format!(".camera-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|e| e.to_string())?;
        file.write_all(&serde_json::to_vec(&id).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        std::fs::rename(&temporary, &path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result?;
    Ok(id)
}

// Only call after an explicit device selection change in Settings.
pub fn reset_default_binding() -> Result<(), String> {
    let _guard = DEFAULT_BINDING
        .lock()
        .map_err(|_| "Camera settings are unavailable")?;
    match std::fs::remove_file(binding_path()?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not reset saved camera selection: {error}")),
    }
}

pub fn error_text(status: i32) -> &'static str {
    match status {
        -1 => "尚未获得摄像头权限，请先在系统设置中授权",
        -2 => "摄像头正被其他应用使用，请关闭占用它的应用后重试",
        -3 => "未发现可用摄像头，请连接设备后刷新列表",
        -4 => "摄像头无法启动，请检查设备连接或更换摄像头",
        -5 => "摄像头采样超时，请检查预览画面后重试",
        -7 => "摄像头任务无法在当前线程执行，请重试",
        -8 => "电脑已锁屏或休眠，摄像头操作已停止",
        -9 => "所选摄像头已断开，请重新选择；不会自动切换到其他设备",
        _ => "摄像头暂时不可用，请稍后重试",
    }
}

#[cfg(target_os = "macos")]
fn identifier(value: &str) -> Result<std::ffi::CString, String> {
    if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err("摄像头或预览标识无效".into());
    }
    std::ffi::CString::new(value).map_err(|_| "摄像头或预览标识无效".into())
}

pub fn devices() -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        return super::windows_camera::devices();
    }
    #[cfg(target_os = "macos")]
    unsafe {
        return super::native::ffi::take_json(super::native::ffi::oris_camera_devices());
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    Err("摄像头功能仅支持 macOS".into())
}

pub fn start_preview(device_id: &str) -> Result<Value, String> {
    let device_id = resolve_device(device_id)?;
    #[cfg(target_os = "windows")]
    {
        return super::windows_camera::start_preview(&device_id);
    }
    #[cfg(target_os = "macos")]
    {
        let id = identifier(&device_id)?;
        let result = unsafe {
            super::native::ffi::take_json(super::native::ffi::oris_camera_preview_start(
                id.as_ptr(),
            ))
        }?;
        let status = result["status"].as_i64().unwrap_or(-4) as i32;
        if status != 0 {
            return Err(error_text(status).into());
        }
        Ok(result)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = device_id;
        Err("摄像头功能仅支持 macOS".into())
    }
}

pub fn frame(session_id: &str) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        return super::windows_camera::frame(session_id);
    }
    #[cfg(target_os = "macos")]
    {
        let id = identifier(session_id)?;
        unsafe {
            super::native::ffi::take_json(super::native::ffi::oris_camera_preview_frame(
                id.as_ptr(),
            ))
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = session_id;
        Err("摄像头功能仅支持 macOS".into())
    }
}

// A token stops only its own preview. None is used for lock, hide, or permission loss.
pub fn stop_preview(session_id: Option<&str>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        return super::windows_camera::stop_preview(session_id);
    }
    #[cfg(target_os = "macos")]
    {
        let id = session_id.map(identifier).transpose()?;
        unsafe {
            super::native::ffi::oris_camera_preview_stop(
                id.as_ref().map_or(std::ptr::null(), |id| id.as_ptr()),
            );
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = session_id;
    Ok(())
}
