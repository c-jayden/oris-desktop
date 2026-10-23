// Keep the opt-in standalone build separate from the existing development install.
#[cfg(feature = "isolated-release")]
pub const IDENTIFIER: &str = "com.jaydenh.oris.release";
#[cfg(not(feature = "isolated-release"))]
pub const IDENTIFIER: &str = "com.jaydenh.oris";

pub const API_PORT: u16 = if cfg!(feature = "isolated-release") {
    17654
} else {
    17653
};

#[cfg(unix)]
pub fn acquire_lock(directory: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    std::fs::create_dir_all(directory)?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(directory.join("instance.lock"))?;
    // Hold the descriptor for the app lifetime. Never unlink a live lock file.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(file)
}

#[cfg(all(test, target_os = "macos", feature = "isolated-release"))]
mod tests {
    #[test]
    fn lock_rejects_duplicate_and_releases_on_exit() {
        let directory = tempfile::tempdir().unwrap();
        let first = super::acquire_lock(directory.path()).unwrap();
        assert!(super::acquire_lock(directory.path()).is_err());
        drop(first);
        assert!(super::acquire_lock(directory.path()).is_ok());
    }
}

#[cfg(all(windows, feature = "isolated-release"))]
pub fn acquire_lock(
    directory: &std::path::Path,
) -> std::io::Result<crate::platform::windows_files::DataLock> {
    crate::platform::windows_files::exclusive_lock(directory).map_err(std::io::Error::other)
}
