//! Bounded private diagnostics. Call sites log stable stages/categories, never
//! provider bodies or credentials; non-ORIS library logs are excluded.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};
const LIMIT: u64 = 2 * 1024 * 1024;
pub struct ServiceLog {
    directory: PathBuf,
    writer: Mutex<()>,
}
impl ServiceLog {
    pub fn new(directory: &Path) -> Result<Self, String> {
        #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
        super::private_files::directory(directory)?;
        #[cfg(not(all(any(target_os = "macos", windows), feature = "isolated-release")))]
        fs::create_dir_all(directory).map_err(|_| "Cannot create Service log directory")?;
        Ok(Self {
            directory: directory.into(),
            writer: Mutex::new(()),
        })
    }
    fn record(&self, level: log::Level, message: &str) -> std::io::Result<()> {
        let _guard = self
            .writer
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let path = self.directory.join("oris-service.log");
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(std::io::Error::other("Unsafe log path"));
        }
        if path
            .metadata()
            .is_ok_and(|metadata| metadata.len() >= LIMIT)
        {
            let _ = fs::remove_file(self.directory.join("oris-service.3.log"));
            for index in (1..=2).rev() {
                let old = self.directory.join(format!("oris-service.{index}.log"));
                if old.exists() {
                    fs::rename(
                        old,
                        self.directory
                            .join(format!("oris-service.{}.log", index + 1)),
                    )?;
                }
            }
            fs::rename(&path, self.directory.join("oris-service.1.log"))?;
        }
        #[cfg(all(windows, feature = "isolated-release"))]
        let mut file = super::private_files::append(&path).map_err(std::io::Error::other)?;
        #[cfg(not(all(windows, feature = "isolated-release")))]
        let mut file = {
            let mut options = fs::OpenOptions::new();
            options.append(true).create(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
            }
            options.open(path)?
        };
        let lower = message.to_ascii_lowercase();
        let sensitive = [
            "authorization:",
            "bearer ",
            "api_key=",
            "api-key=",
            "token=",
        ]
        .iter()
        .any(|marker| lower.contains(marker));
        let message = if sensitive {
            "SENSITIVE_DIAGNOSTIC_REDACTED".to_string()
        } else {
            message
                .chars()
                .take(2048)
                .collect::<String>()
                .replace(['\n', '\r'], " ")
        };
        writeln!(
            file,
            "[{}][{}] {}",
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            level,
            message
        )
    }
    pub fn trim_process_logs(&self) {
        for name in [
            "service-process.log",
            "service-stdout.log",
            "service-stderr.log",
        ] {
            let path = self.directory.join(name);
            if fs::symlink_metadata(&path).is_ok_and(|metadata| {
                metadata.is_file() && !metadata.file_type().is_symlink() && metadata.len() > LIMIT
            }) {
                #[cfg(all(windows, feature = "isolated-release"))]
                {
                    let _ = super::private_files::truncate_log(&path);
                }
                #[cfg(not(all(windows, feature = "isolated-release")))]
                {
                    let mut options = fs::OpenOptions::new();
                    options.write(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        options.custom_flags(libc::O_NOFOLLOW);
                    }
                    if let Ok(file) = options.open(path) {
                        let _ = file.set_len(0);
                    }
                }
            }
        }
    }
}
impl log::Log for ServiceLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info && metadata.target().starts_with("oris_desktop_lib")
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let _ = self.record(record.level(), &record.args().to_string());
        }
    }
    fn flush(&self) {}
}
pub fn install(directory: &Path) -> Result<&'static ServiceLog, String> {
    let logger = Box::leak(Box::new(ServiceLog::new(directory)?));
    log::set_logger(logger).map_err(|_| "Service logger already initialized")?;
    log::set_max_level(log::LevelFilter::Info);
    Ok(logger)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_redacts_credentials_and_keeps_rotation_bounded() {
        let root = tempfile::tempdir().unwrap();
        let log = ServiceLog::new(root.path()).unwrap();
        log.record(log::Level::Warn, "authorization: Bearer fixture-secret")
            .unwrap();
        assert!(!fs::read_to_string(root.path().join("oris-service.log"))
            .unwrap()
            .contains("fixture-secret"));
        for _ in 0..5 {
            fs::write(
                root.path().join("oris-service.log"),
                vec![b'x'; LIMIT as usize],
            )
            .unwrap();
            log.record(log::Level::Info, "SERVICE_STAGE_READY").unwrap();
        }
        assert!(root.path().join("oris-service.3.log").exists());
        assert!(!root.path().join("oris-service.4.log").exists());
    }
}
