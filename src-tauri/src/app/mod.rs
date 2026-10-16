// App workflows and shared state. Connect UI actions to storage and device services.
pub(crate) mod commands;
pub(crate) mod core;
pub(crate) mod scheduler;
pub(crate) mod history;
pub(crate) mod shortcuts;

#[cfg(test)]
mod gate_tests;
pub(crate) mod diagnostics;

pub(crate) mod notification_sources;

pub(crate) mod mail_setup;
pub(crate) mod mail_review;
pub(crate) mod live_mail;

pub(crate) mod live_sms;
