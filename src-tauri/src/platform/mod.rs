// Audio and macOS features, including camera, identity, and system notifications.
pub(crate) mod camera;
pub(crate) mod face;
pub(crate) mod native;
pub(crate) mod notifications;
pub(crate) mod speech;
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
