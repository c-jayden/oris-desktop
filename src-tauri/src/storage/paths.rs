// One location for app-owned state; bundled resources and OS credentials stay separate.
use std::path::PathBuf;

#[cfg(not(windows))]
pub fn home() -> Result<PathBuf, String> {
    let path = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("Home directory is unavailable")?;
    if !path.is_absolute() {
        return Err("Home directory must be absolute".into());
    }
    Ok(path)
}

#[cfg(unix)]
pub fn account_home() -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStrExt;
    let mut buffer = vec![0u8; 65536];
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found = std::ptr::null_mut();
    if unsafe {
        libc::getpwuid_r(
            libc::geteuid(),
            &mut entry,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut found,
        )
    } != 0
        || found.is_null()
        || entry.pw_dir.is_null()
    {
        return Err("Account home directory unavailable".into());
    }
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(
        unsafe { std::ffi::CStr::from_ptr(entry.pw_dir) }.to_bytes(),
    ));
    if !path.is_absolute() {
        return Err("Account home directory is invalid".into());
    }
    Ok(path)
}

static SERVICE_DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
pub fn install_service_data(path: PathBuf) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Service data path must be absolute".into());
    }
    SERVICE_DATA
        .set(path)
        .map_err(|_| "Service paths already initialized".into())
}

#[cfg(windows)]
pub fn service_data_dir() -> Result<PathBuf, String> {
    SERVICE_DATA
        .get()
        .cloned()
        .ok_or("Explicit Service data directory is not initialized".into())
}

#[cfg(not(windows))]
pub fn mac_data_dir() -> Result<PathBuf, String> {
    if let Some(path) = SERVICE_DATA.get() {
        return Ok(path.clone());
    }
    let home = home()?;
    if cfg!(feature = "isolated-release") {
        Ok(home.join(".oris"))
    } else {
        Ok(home
            .join("Library/Application Support")
            .join(crate::instance::IDENTIFIER))
    }
}

#[cfg(all(feature = "desktop", not(all(windows, feature = "isolated-release"))))]
pub fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    {
        let _ = app;
        mac_data_dir()
    }
    #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
    {
        use tauri::Manager;
        app.path().app_data_dir().map_err(|e| e.to_string())
    }
}
