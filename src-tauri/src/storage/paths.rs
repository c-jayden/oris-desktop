// One location for app-owned state; bundled resources and OS credentials stay separate.
use std::path::PathBuf;

pub fn home() -> Result<PathBuf, String> {
    let path = std::env::var_os("HOME").map(PathBuf::from).ok_or("Home directory is unavailable")?;
    if !path.is_absolute() { return Err("Home directory must be absolute".into()); }
    Ok(path)
}

pub fn mac_data_dir() -> Result<PathBuf, String> {
    let home = home()?;
    if cfg!(feature = "isolated-release") {
        Ok(home.join(".oris"))
    } else {
        Ok(home.join("Library/Application Support").join(crate::instance::IDENTIFIER))
    }
}

pub fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    { let _ = app; mac_data_dir() }
    #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
    { use tauri::Manager; app.path().app_data_dir().map_err(|e| e.to_string()) }
}
