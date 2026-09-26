// App workflows and shared state. Connect UI actions to storage and device services.
pub(crate) mod commands;
pub(crate) mod core;
pub(crate) mod scheduler;
pub(crate) mod history;
pub(crate) mod shortcuts;

#[cfg(test)]
mod gate_tests;
