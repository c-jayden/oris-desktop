// Camera preview data stays in memory and is never part of the saved snapshot.
use serde_json::Value;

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
    #[cfg(target_os = "macos")]
    unsafe {
        return super::native::ffi::take_json(super::native::ffi::oris_camera_devices());
    }
    #[cfg(not(target_os = "macos"))]
    Err("摄像头功能仅支持 macOS".into())
}

pub fn start_preview(device_id: &str) -> Result<Value, String> {
    #[cfg(target_os = "macos")]
    {
        let id = identifier(device_id)?;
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
    #[cfg(not(target_os = "macos"))]
    {
        let _ = device_id;
        Err("摄像头功能仅支持 macOS".into())
    }
}

pub fn frame(session_id: &str) -> Result<Value, String> {
    #[cfg(target_os = "macos")]
    {
        let id = identifier(session_id)?;
        unsafe {
            super::native::ffi::take_json(super::native::ffi::oris_camera_preview_frame(
                id.as_ptr(),
            ))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = session_id;
        Err("摄像头功能仅支持 macOS".into())
    }
}

// A token stops only its own preview. None is used for lock, hide, or permission loss.
pub fn stop_preview(session_id: Option<&str>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let id = session_id.map(identifier).transpose()?;
        unsafe {
            super::native::ffi::oris_camera_preview_stop(
                id.as_ref().map_or(std::ptr::null(), |id| id.as_ptr()),
            );
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = session_id;
    Ok(())
}
