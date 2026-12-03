// Service modules compile independently of the optional desktop adapter.
mod app;
mod control;
mod domain;
mod instance;
mod integrations;
mod platform;
mod storage;

#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
pub use desktop::identity as client_runtime_identity;
#[cfg(feature = "desktop")]
pub use desktop::run;

mod service;
pub use service::run as run_service;

mod cli;
pub use cli::run as run_cli;
mod mcp;

/// Build tooling can identify each executable without initializing user storage.
pub fn runtime_identity(role: &str) -> serde_json::Value {
    oris_native_sys::link_anchor();
    serde_json::json!({"product":"ORIS","role":role,"contract":1,"installation_contract":u8::from(cfg!(all(target_os="macos",feature="isolated-release"))),"package_version":env!("CARGO_PKG_VERSION"),"build_id":option_env!("ORIS_BUILD_ID").unwrap_or("development"),"standalone":cfg!(feature="isolated-release"),"desktop":cfg!(feature="desktop")})
}
