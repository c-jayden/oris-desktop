// Audio and macOS features, including camera, identity, and system notifications.
pub(crate) mod camera;
pub(crate) mod face;
pub(crate) mod native;
pub(crate) mod notifications;
pub(crate) mod speech;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod tray;
#[cfg(target_os = "windows")]
pub(crate) mod windows;
#[cfg(target_os = "windows")]
pub(crate) mod windows_camera;
#[cfg(target_os = "windows")]
pub(crate) mod windows_notifications;

pub(crate) mod network;

pub(crate) mod sms;

mod sms_body;

#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod deployment;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod install;
pub(crate) mod launch;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod package;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod session;
pub(crate) mod supervisor;
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub(crate) mod supervisor_managed;

#[cfg(windows)]
pub(crate) mod windows_credentials;
#[cfg(windows)]
pub(crate) mod windows_files;
#[cfg(windows)]
pub(crate) mod windows_security;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) mod windows_runtime;
#[cfg(windows)]
pub(crate) mod windows_session;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) mod windows_service;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) mod windows_catalog;
#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_package;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) mod windows_msix;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) mod windows_legacy;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_binding;
#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_task;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) mod windows_scheduler;

#[cfg(all(windows, feature = "isolated-release"))]
pub(crate) mod windows_install;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_startup;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_identity;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_discovery;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_uninstall;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_preparation;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_publication;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_shortcuts;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_programs;

#[cfg(any(
    all(windows, feature = "isolated-release"),
    all(test, target_os = "macos", feature = "isolated-release")
))]
pub(crate) mod windows_legacy_helper;
