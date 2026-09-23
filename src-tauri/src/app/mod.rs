// App workflows and shared state. Connect UI actions to storage and device services.
pub(crate) mod commands;
pub(crate) mod core;
pub(crate) mod scheduler;

#[cfg(test)]
mod gate_tests;
