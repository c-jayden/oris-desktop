// Local settings, saved messages, and secret storage.
pub(crate) mod config;
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub(crate) mod config_file;
pub(crate) mod db;
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub(crate) mod env_file;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod legacy_credentials;
pub(crate) mod paths;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod private_files;
pub(crate) mod secrets;

pub(crate) mod service_log;

#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub(crate) mod replay_fence;

#[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
pub(crate) mod recovery;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) use crate::platform::windows_files as private_files;

#[cfg(all(
    any(windows, all(test, target_os = "macos")),
    feature = "isolated-release"
))]
pub(crate) mod windows_import;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) mod windows_migrate;
