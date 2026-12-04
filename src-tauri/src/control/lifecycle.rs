//! Explicit lifecycle actions; normal connections and status queries never spawn.
use crate::{
    control::client::Client,
    platform::launch::{self, LaunchSpec},
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct StartOptions {
    pub resources: Option<PathBuf>,
    pub service_binary: Option<PathBuf>,
    pub gui_app: Option<PathBuf>,
    pub no_workers: bool,
    pub platform_ui: bool,
    pub forward_process_overrides: bool,
}

#[cfg(any(unix, all(windows, feature = "isolated-release")))]
pub async fn start(directory: &Path, options: StartOptions) -> Result<Value, String> {
    #[cfg(all(windows, feature = "isolated-release"))]
    let resolved = crate::platform::windows_runtime::preflight(directory)?;
    #[cfg(all(windows, feature = "isolated-release"))]
    let directory = resolved.as_path();
    #[cfg(all(windows, feature = "isolated-release"))]
    let _installation = crate::platform::windows_files::installation_lock(directory)
        .map_err(|_| "Installation or removal is in progress; no executor was started")?;
    #[cfg(all(windows, feature = "isolated-release"))]
    let options = {
        let mut options = options;
        if options.resources.is_none() {
            if let Some(binding) = crate::platform::windows_binding::read(directory)? {
                options.no_workers |= !binding.workers;
            } else {
                let (no_workers, platform_ui) =
                    crate::platform::windows_runtime::start_flags(directory)?;
                options.no_workers |= no_workers;
                options.platform_ui |= platform_ui;
            }
        }
        options
    };
    if let Ok(mut client) = Client::connect(directory).await {
        let state = client.call("service.status", json!({}), None).await?;
        return Ok(json!({"already_running":true,"service":state}));
    }
    #[cfg(any(target_os = "macos", all(windows, feature = "isolated-release")))]
    if directory.exists() {
        match crate::instance::acquire_lock(directory){Ok(lock)=>drop(lock),Err(_)=>return Err("An executor owns storage but control is unavailable; inspect startup/recovery state before starting again".into())}
    }
    let spec = if let Some(resources) = options.resources {
        LaunchSpec {
            data_dir: directory.to_owned(),
            resources,
            service_binary: options.service_binary.unwrap_or(launch::sibling_service()?),
            gui_app: options.gui_app,
            installed: false,
        }
    } else {
        let mut spec = launch::read_spec(directory)?;
        if let Some(binary) = options.service_binary {
            spec.service_binary = binary;
        }
        if options.gui_app.is_some() {
            spec.gui_app = options.gui_app;
        }
        spec
    };
    spec.validate()?;
    #[cfg(all(windows, feature = "isolated-release"))]
    if crate::platform::windows_binding::read(directory)?.is_some() {
        let binding = crate::platform::windows_binding::load(directory)?;
        if binding.spec() != spec || options.no_workers && binding.workers || options.platform_ui {
            return Err("Installed Windows lifecycle options differ from ownership".into());
        }
        let definition = crate::platform::windows_task::Definition::for_binding(&binding)?;
        tokio::task::spawn_blocking(move || {
            crate::platform::windows_scheduler::enable(&definition)?;
            crate::platform::windows_scheduler::start(&definition)
        })
        .await
        .map_err(|_| "Windows task startup failed")??;
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            if let Ok(mut client) = Client::connect(directory).await {
                if let Ok(state) = client.call("service.status", json!({}), None).await {
                    if state["state"] != "stopping" {
                        return Ok(json!({"started":true,"supervised":true,"service":state}));
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(
                    "Bound Windows task did not become ready; inspect logs before retrying".into(),
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    let bound = if spec.installed {
        Some(crate::platform::deployment::load(directory)?)
    } else {
        None
    };
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    if let Some(binding) = &bound {
        if binding.spec() != spec || options.no_workers && binding.workers || options.platform_ui {
            return Err("Installed lifecycle options differ from its binding".into());
        }
        if binding.supervised {
            let launch = spec.clone();
            tokio::task::spawn_blocking(move || {
                crate::platform::supervisor_managed::start(&launch)
            })
            .await
            .map_err(|_| "Supervisor startup task failed")??;
            let deadline = Instant::now() + Duration::from_secs(90);
            loop {
                if let Ok(mut client) = Client::connect(directory).await {
                    if let Ok(state) = client.call("service.status", json!({}), None).await {
                        if state["state"] != "stopping" {
                            return Ok(json!({"started":true,"supervised":true,"service":state}));
                        }
                    }
                }
                if Instant::now() >= deadline {
                    return Err(
                        "Managed Service did not become ready; inspect its logs before repeating"
                            .into(),
                    );
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    crate::storage::private_files::directory(&directory.join("logs"))?;
    #[cfg(all(windows, feature = "isolated-release"))]
    let log = crate::platform::windows_files::append(&directory.join("logs/service-process.log"))?;
    #[cfg(unix)]
    let mut log_options = {
        let mut options = std::fs::OpenOptions::new();
        options.append(true).create(true);
        options
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        log_options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(unix)]
    let log = log_options
        .open(directory.join("logs/service-process.log"))
        .map_err(|_| "Cannot open private Service process log")?;
    let mut command = spec.command()?;
    if options.forward_process_overrides {
        command.envs(crate::storage::config::capture_process_overrides());
    }
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    let no_workers = options.no_workers || bound.as_ref().is_some_and(|binding| !binding.workers);
    #[cfg(not(all(target_os = "macos", feature = "isolated-release")))]
    let no_workers = options.no_workers;
    if no_workers {
        command.arg("--no-workers");
    }
    if options.platform_ui {
        command.arg("--platform-ui");
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            log.try_clone().map_err(|_| "Cannot clone Service log")?,
        ))
        .stderr(Stdio::from(log))
        .spawn()
        .map_err(|e| format!("Cannot start configured Service executable: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|_| "Cannot inspect starting Service")?
        {
            return Err(format!(
                "Service exited before ready (code {:?}); inspect its private logs",
                status.code()
            ));
        }
        if let Ok(mut client) = Client::connect(directory).await {
            if let Ok(state) = client.call("service.status", json!({}), None).await {
                if state["state"] != "stopping" {
                    return Ok(json!({"started":true,"pid":child.id(),"service":state}));
                }
            }
        }
        if Instant::now() >= deadline {
            return Err("Service startup deadline reached; inspect status/logs before requesting another start".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
#[cfg(any(unix, all(windows, feature = "isolated-release")))]
pub async fn stop(directory: &Path) -> Result<Value, String> {
    #[cfg(all(windows, feature = "isolated-release"))]
    let directory_owned = {
        crate::platform::windows_files::validate(directory)?;
        if !directory.exists() {
            return Ok(json!({"state":"stopped","already_stopped":true}));
        }
        // Stopping uses the authenticated owner channel and actual storage lock.
        // A changed package or lost OS registration must not block safe shutdown.
        if let Some(binding) = crate::platform::windows_binding::read(directory)? {
            binding.data_dir
        } else {
            crate::platform::windows_runtime::preflight(directory)?
        }
    };
    #[cfg(all(windows, feature = "isolated-release"))]
    let directory = directory_owned.as_path();
    let mut client = match Client::connect(directory).await {
        Ok(client) => client,
        Err(_) => {
            #[cfg(any(target_os = "macos", all(windows, feature = "isolated-release")))]
            if directory.exists() && crate::instance::acquire_lock(directory).is_err() {
                return Err(
                    "Executor exists but control is unavailable; stop is not confirmed".into(),
                );
            }
            return Ok(json!({"state":"stopped","already_stopped":true}));
        }
    };
    // The endpoint can close after accepting stop but before its response is
    // delivered. The storage owner lock proves the requested final state.
    let acknowledged = client.call("service.stop", json!({}), None).await.is_ok();
    drop(client);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        #[cfg(any(target_os = "macos", all(windows, feature = "isolated-release")))]
        if let Ok(lock) = crate::instance::acquire_lock(directory) {
            drop(lock);
            return Ok(json!({"state":"stopped"}));
        }
        if Instant::now() >= deadline {
            return Err(if acknowledged { "Stop requested but executor has not released storage; do not start another executor" } else { "Stop outcome is unconfirmed and storage is still owned; inspect logs before another start" }.into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[cfg(all(test, target_os = "macos", feature = "isolated-release"))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn stop_confirms_released_storage_after_the_response_is_lost() {
        use crate::{control::protocol, storage::private_files};
        let root = tempfile::tempdir().unwrap();
        let control = root.path().join("control");
        private_files::directory(&control).unwrap();
        private_files::write(
            &control.join("owner.token"),
            b"synthetic-control-token-at-least-32-bytes",
            None,
        )
        .unwrap();
        let lock = crate::instance::acquire_lock(root.path()).unwrap();
        let listener = tokio::net::UnixListener::bind(control.join("owner.sock")).unwrap();
        let peer = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let auth: Value =
                serde_json::from_slice(&protocol::read(&mut stream).await.unwrap().unwrap())
                    .unwrap();
            protocol::write(&mut stream,&json!({"jsonrpc":"2.0","id":auth["id"],"result":{"authenticated":true,"protocol":1}})).await.unwrap();
            let request: Value =
                serde_json::from_slice(&protocol::read(&mut stream).await.unwrap().unwrap())
                    .unwrap();
            assert_eq!(request["method"], "service.stop");
            drop(stream);
            drop(lock);
        });
        let result = stop(root.path()).await.unwrap();
        peer.await.unwrap();
        assert_eq!(result["state"], "stopped");
        assert_ne!(result["already_stopped"], true);
    }
}
