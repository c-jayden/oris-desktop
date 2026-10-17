// Windows implementation behind the platform-neutral native entry points.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::ffi::{c_char, c_void, CStr};
use std::path::PathBuf;
use std::sync::Mutex;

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
        pub fn oris_win_protect(bytes: *const u8, length: i32, decrypt: i32, output: *mut *mut u8, output_length: *mut i32) -> i32;
        pub fn oris_win_choose_script(title:*const u16) -> *mut c_char;
        pub fn oris_face_embedding(bytes: *const u8, width: i32, height: i32, detector: *const c_char, recognizer: *const c_char,
            embedding: *mut f32, metrics: *mut f32, error: *mut c_char, capacity: i32) -> i32;
    }
}

pub(crate) unsafe fn take_json(pointer: *mut c_char) -> Result<Value, String> {
    if pointer.is_null() { return Err("Windows adapter returned no data".into()); }
    let result = serde_json::from_slice(CStr::from_ptr(pointer).to_bytes()).map_err(|e| e.to_string());
    ffi::oris_win_free(pointer.cast());
    result
}

pub fn initialize() { unsafe { ffi::oris_win_initialize() }; }
pub fn blocked() -> bool { unsafe { ffi::oris_win_blocked() != 0 } }
pub fn set_block_callback(callback: extern "C" fn()) { unsafe { ffi::oris_win_set_block_callback(callback) }; }
pub fn set_activity_callback(callback: extern "C" fn()) { unsafe { ffi::oris_win_set_activity_callback(callback) }; }

pub fn snapshot() -> Value {
    let mut value = unsafe { take_json(ffi::oris_win_snapshot()) }.unwrap_or_else(|error| json!({
        "locked":true, "idle_seconds":0.0, "input_is_synthetic":false,
        "microphone_status":"unsupported", "error":error
    }));
    value["camera_permission"] = json!(super::windows_camera::permission_status());
    // Device-open failures do not prove another app is still using the camera.
    value["camera_busy"] = json!(false);
    value["camera_busy_status"] = json!("unsupported");
    value["camera_preview_active"] = json!(super::windows_camera::preview_active());
    value
}

pub struct ChildJob(usize);
impl ChildJob {
    pub fn attach(pid: u32) -> Result<Self, String> {
        let mut error = 0;
        let handle = unsafe { ffi::oris_win_attach_child_job(pid, &mut error) };
        if handle.is_null() { return Err(format!("Could not isolate the script process (Windows code {error})")); }
        Ok(Self(handle as usize))
    }
}
impl Drop for ChildJob {
    fn drop(&mut self) { unsafe { ffi::oris_win_close_child_job(self.0 as *mut c_void) }; }
}

pub fn choose_script() -> Result<Value, String> {
    let title:Vec<u16>=crate::domain::ui_language::text(crate::domain::ui_language::current(),"选择要运行的脚本或程序",&[]).encode_utf16().chain(Some(0)).collect();
    std::thread::spawn(move || {
        let value = unsafe { take_json(ffi::oris_win_choose_script(title.as_ptr())) }?;
        if let Some(error) = value["error"].as_str() { return Err(error.to_owned()); }
        Ok(value)
    }).join().map_err(|_| "File chooser thread stopped".to_string())?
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
    if !output.status.success() { return Err("Windows Start menu inventory is unavailable".into()); }
    let apps: Value = serde_json::from_slice(&output.stdout).map_err(|_| "Windows returned an invalid app inventory".to_string())?;
    let items = match apps { Value::Array(items) => items, Value::Null => vec![], item => vec![item] };
    Ok(Value::Array(items.into_iter().filter_map(|item| {
        let id = item["AppID"].as_str()?;
        let name = item["Name"].as_str()?;
        Some(json!({"bundle_id":id,"name":name,"aliases":[name],"icon":null}))
    }).collect()))
}

static SECRET_IO: Mutex<()> = Mutex::new(());
fn secret_path(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
        return Err("Invalid credential name".into());
    }
    let base = std::env::var_os("LOCALAPPDATA").ok_or("Windows local application data is unavailable")?;
    let root = PathBuf::from(base);
    if !root.is_absolute() { return Err("Windows local application data path is invalid".into()); }
    Ok(root.join("com.jaydenh.oris").join("credentials").join(format!("{}.dpapi", hex::encode(Sha256::digest(name.as_bytes())))))
}
fn protect(bytes: &[u8], decrypt: bool) -> Result<Vec<u8>, String> {
    if bytes.is_empty() || bytes.len() > 65536 { return Err("Credential data size is invalid".into()); }
    let mut pointer = std::ptr::null_mut();
    let mut size = 0;
    let code = unsafe { ffi::oris_win_protect(bytes.as_ptr(), bytes.len() as i32, i32::from(decrypt), &mut pointer, &mut size) };
    if code != 0 { return Err(format!("Windows credential protection failed (code {code})")); }
    if pointer.is_null() { return Err("Windows returned an empty protected credential".into()); }
    let result = if (1..=65536).contains(&size) {
        Ok(unsafe { std::slice::from_raw_parts(pointer, size as usize) }.to_vec())
    } else { Err("Windows returned invalid credential data".into()) };
    unsafe {
        if (1..=65536).contains(&size) { std::ptr::write_bytes(pointer, 0, size as usize); }
        ffi::oris_win_free(pointer.cast());
    }
    result
}
pub fn read_protected(name: &str) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let _guard = SECRET_IO.lock().map_err(|_| "Credential storage is busy")?;
    let path = secret_path(name)?;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not read protected credential: {error}")),
    };
    let mut bytes = Vec::new();
    file.take(65537).read_to_end(&mut bytes).map_err(|error| format!("Could not read protected credential: {error}"))?;
    protect(&bytes, true).map(Some)
}
pub fn write_protected(name: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    if bytes.is_empty() || bytes.len() > 32768 { return Err("Credential must contain 1–32768 bytes".into()); }
    let _guard = SECRET_IO.lock().map_err(|_| "Credential storage is busy")?;
    let path = secret_path(name)?;
    let encrypted = protect(bytes, false)?;
    let directory = path.parent().ok_or("Invalid credential directory")?;
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let temporary = directory.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new().create_new(true).write(true).open(&temporary).map_err(|e| e.to_string())?;
        file.write_all(&encrypted).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        std::fs::rename(&temporary, &path).map_err(|e| e.to_string())
    })();
    if result.is_err() { let _ = std::fs::remove_file(&temporary); }
    result
}
pub fn delete_protected(name: &str) -> Result<(), String> {
    let _guard = SECRET_IO.lock().map_err(|_| "Credential storage is busy")?;
    match std::fs::remove_file(secret_path(name)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}
