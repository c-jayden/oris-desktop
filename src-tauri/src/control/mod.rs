//! Local owner control plane, separate from source ingestion HTTP.
pub(crate) mod dispatch;
pub(crate) mod events;
mod framed_writer;
pub(crate) mod preview;
pub(crate) mod protocol;
pub(crate) mod server;

pub(crate) mod client;
#[cfg(windows)]
pub(crate) mod windows_pipe;

pub(crate) mod leases;

#[cfg(any(feature = "desktop", test))]
pub(crate) mod shared_client;

pub(crate) mod cli_routes;

#[cfg(any(unix, all(windows, feature = "isolated-release")))]
pub(crate) mod lifecycle;
