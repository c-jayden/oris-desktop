// Adapt native Windows notification results into the shared capture model.
use super::notifications::CapturedNotification;
use serde_json::{json, Value};
use std::ffi::c_char;
use std::sync::Mutex;

extern "C" {
    fn oris_win_notifications_status() -> *mut c_char;
    fn oris_win_notifications_request() -> i32;
    fn oris_win_notifications_collect(since: i64) -> *mut c_char;
}
static COLLECTING: Mutex<()> = Mutex::new(());

pub fn access_status() -> Value {
    unsafe { super::windows::take_json(oris_win_notifications_status()) }.unwrap_or_else(|error| {
        json!({
            "available":false,"status":"unknown","state":"unknown","detail":error,"apps":[]
        })
    })
}

// Dispatch this function onto the Tauri UI thread; it starts an asynchronous OS prompt.
pub fn request_permission() -> Result<(), String> {
    let code = unsafe { oris_win_notifications_request() };
    match code {
        0 => Ok(()),
        15700 => Err("Notification listening requires the signed Windows identity package".into()),
        code => Err(format!(
            "Could not request notification access (code {code})"
        )),
    }
}

pub fn collect_since(since: i64) -> Result<Vec<CapturedNotification>, String> {
    let _guard = COLLECTING
        .try_lock()
        .map_err(|_| "Notification synchronization is already running")?;
    // The WinRT async result is awaited on an MTA worker, never on the UI thread.
    std::thread::spawn(move || {
        let value = unsafe { super::windows::take_json(oris_win_notifications_collect(since)) }?;
        if let Some(error) = value["error"].as_str() {
            return Err(error.to_owned());
        }
        serde_json::from_value(value)
            .map_err(|error| format!("Invalid Windows notification data: {error}"))
    })
    .join()
    .map_err(|_| "Windows notification worker stopped".to_string())?
}
