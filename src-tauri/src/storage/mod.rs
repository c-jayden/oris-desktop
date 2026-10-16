// Local settings, saved messages, and secret storage.
pub(crate) mod config;
pub(crate) mod db;
pub(crate) mod secrets;
pub(crate) mod paths;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod private_files;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod env_file;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod config_file;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod legacy_credentials;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod migration;
