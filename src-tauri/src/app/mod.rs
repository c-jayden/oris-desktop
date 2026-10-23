// App workflows and shared state. Connect UI actions to storage and device services.
pub(crate) mod actions;
#[cfg(feature = "desktop")]
pub(crate) mod commands;
pub(crate) mod context;
pub(crate) mod core;
pub(crate) mod health;
pub(crate) mod history;
pub(crate) mod host;
pub(crate) mod scheduler;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod shortcuts;

pub(crate) mod diagnostics;
#[cfg(test)]
mod gate_tests;

pub(crate) mod notification_sources;

pub(crate) mod live_mail;
pub(crate) mod mail_review;
pub(crate) mod mail_setup;

pub(crate) mod live_sms;

pub(crate) mod automation;

#[cfg(feature = "desktop")]
pub(crate) mod gui_client;

pub(crate) mod tasks;
