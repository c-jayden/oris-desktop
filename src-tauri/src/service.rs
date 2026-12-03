//! Independent user-session entry point. Installation/supervision is separate
//! from connecting clients; a query never starts a stopped executor.
#[cfg(all(target_os = "macos", feature = "isolated-release"))]
mod mac {
    use crate::{
        app::{
            core::{register_system_callback, Core},
            host::CoreOptions,
            scheduler,
        },
        control::{events::Events, server::Server},
        integrations::api,
        platform::{launch::LaunchSpec, native, session::NativeHost},
        storage,
    };
    use std::{path::PathBuf, sync::Arc};
    use tokio::sync::watch;

    pub fn run(arguments: Vec<String>) -> Result<(), String> {
        if arguments.is_empty() {
            let data = crate::platform::deployment::default_directory()?;
            let binding = crate::platform::deployment::load(&data)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot initialize application launcher")?;
            runtime.block_on(crate::control::lifecycle::start(&data, Default::default()))?;
            binding.spec().open_gui()?;
            return Ok(());
        }
        let mut data = None;
        let mut resources = None;
        let mut workers = true;
        let mut gui = None;
        let mut background = false;
        let mut platform_ui = false;
        let mut args = arguments.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--data-dir"=>data=args.next().map(PathBuf::from),
                "--resources"=>resources=args.next().map(PathBuf::from),
                "--no-workers"=>workers=false,
                "--gui-app"=>gui=args.next().map(PathBuf::from),
                "--background"=>background=true,
                "--platform-ui"=>platform_ui=true,
                _=>return Err("Usage: oris-service --data-dir ABSOLUTE --resources ABSOLUTE [--gui-app ABSOLUTE] [--background] [--no-workers] [--platform-ui]".into()),
            }
        }
        let (data, resources) = (
            data.ok_or("Explicit data directory required")?,
            resources.ok_or("Explicit resources directory required")?,
        );
        if !data.is_absolute() || !resources.is_absolute() {
            return Err("Service paths must be absolute".into());
        }
        let data = if data.exists() {
            data.canonicalize()
                .map_err(|_| "Cannot resolve service directory")?
        } else {
            data
        };
        unsafe {
            libc::umask(0o077);
        }
        storage::private_files::directory(&data)?;
        let _lock = crate::instance::acquire_lock(&data)
            .map_err(|_| "Another executor owns this data directory")?;
        let executable =
            std::env::current_exe().map_err(|_| "Service executable location unavailable")?;
        let bound = if crate::platform::deployment::read(&data)?.is_some() {
            Some(crate::platform::deployment::load(&data)?)
        } else {
            None
        };
        if let Some(binding) = &bound {
            let spec = binding.spec();
            if executable != spec.service_binary
                || resources != spec.resources
                || gui != spec.gui_app
                || workers != binding.workers
                || platform_ui
            {
                return Err(
                    "Service arguments or executable differ from the installed binding".into(),
                );
            }
            if binding.supervised && unsafe { libc::getppid() } != 1 {
                return Err("Start the installed Service through its bound supervisor".into());
            }
        } else if crate::platform::deployment::production_data(&data)? {
            return Err("Production cutover requires a prepared installed Service binding".into());
        }
        let _legacy_lock = if storage::recovery::receipt(&data)?.is_some() {
            storage::recovery::legacy_lock(&data)?
        } else {
            None
        };
        let logger = storage::service_log::install(&data.join("logs"))?;
        crate::app::diagnostics::install_panic_logging();
        log::info!(
            "SERVICE_STORAGE_START version={}",
            env!("CARGO_PKG_VERSION")
        );
        storage::paths::install_service_data(data.clone())?;
        storage::env_file::install(storage::env_file::EnvStore::open(
            &data,
            storage::env_file::EnvStore::capture_process_overrides(),
        )?)?;
        let control = data.join("control");
        storage::private_files::directory(&control)?;
        let import_legacy_credentials = bound
            .as_ref()
            .is_some_and(|binding| binding.imports_legacy_credentials());
        let launch = bound.map(|binding| binding.spec()).unwrap_or(LaunchSpec {
            data_dir: data.clone(),
            resources: resources.clone(),
            service_binary: executable,
            gui_app: gui,
            installed: false,
        });
        launch.validate()?;
        storage::private_files::put(
            &control.join("launch.json"),
            &serde_json::to_vec_pretty(&launch).map_err(|_| "Cannot encode launch metadata")?,
        )?;
        let credential = control.join("owner.token");
        let token = match storage::private_files::read(&credential, 512)? {
            Some(bytes) => String::from_utf8(bytes).map_err(|_| "Invalid local credential")?,
            None => {
                let token = crate::storage::db::new_token();
                storage::private_files::write(&credential, token.as_bytes(), None)?;
                token
            }
        };
        if token.len() < 32 || token.len() > 256 || token.chars().any(char::is_control) {
            return Err("Invalid local credential".into());
        }
        let socket = control.join("owner.sock");
        // The held data lock proves no live executor owns this stale endpoint.
        if let Ok(metadata) = std::fs::symlink_metadata(&socket) {
            use std::os::unix::fs::FileTypeExt;
            if !metadata.file_type().is_socket() {
                return Err("Refusing to replace a non-socket control path".into());
            }
            std::fs::remove_file(&socket).map_err(|_| "Cannot remove stale control endpoint")?;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|_| "Cannot create service runtime")?;
        let _entered = runtime.enter();
        let listener = tokio::net::UnixListener::bind(&socket)
            .map_err(|_| "Cannot bind private control endpoint")?;
        let events = Arc::new(Events::new(128));
        let leases = Arc::new(crate::control::leases::Leases::default());
        let (stop, mut stopped) = watch::channel(false);
        let host = NativeHost::new(
            events.clone(),
            leases.clone(),
            launch.clone(),
            workers || platform_ui,
            stop.clone(),
        );
        let core = runtime.block_on(Core::new(CoreOptions {
            data_dir: data.clone(),
            resources,
            log_dir: data.join("logs"),
            env_path: Some(data.join(".env")),
            host: host.clone(),
            import_legacy_credentials,
        }))?;
        runtime.block_on(core.db.recover_operations())?;
        host.attach(&core);
        let server = Arc::new(Server {
            core: core.clone(),
            events,
            token,
            stop,
            workers_enabled: workers,
            leases: leases.clone(),
            preview_control: tokio::sync::Mutex::new(()),
            request_slots: Arc::new(tokio::sync::Semaphore::new(64)),
            safety_slots: Arc::new(tokio::sync::Semaphore::new(16)),
            requests: Default::default(),
            preview_slots: Arc::new(tokio::sync::Semaphore::new(1)),
        });
        host.start(&core);
        let mut workers_running = if workers {
            native::initialize();
            register_system_callback(&core);
            let mut group = scheduler::start(core.clone());
            group.push(core.spawn_background(api::supervise(core.clone())));
            Some(group)
        } else {
            None
        };
        if !background && launch.gui_app.is_some() {
            let launch = launch.clone();
            runtime.spawn(async move {
                if tokio::task::spawn_blocking(move || launch.open_gui())
                    .await
                    .is_err()
                {
                    log::warn!("GUI_LAUNCH_FAILED; detail=redacted");
                }
            });
        }
        let cleanup_host = host.clone();
        log::info!("SERVICE_CONTROL_READY workers={workers}");
        let worker=runtime.spawn(async move {
            let slots=Arc::new(tokio::sync::Semaphore::new(16));
            let mut connections=tokio::task::JoinSet::new();
            let mut lease_timer=tokio::time::interval(std::time::Duration::from_secs(1));
            let mut credential_cleanup=tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                tokio::select! {
                    _=stopped.changed()=>break,
                    _=credential_cleanup.tick()=>{if core.db.cleanup_mail_credentials().await.is_err(){log::warn!("MAIL_CREDENTIAL_CLEANUP_PENDING; detail=redacted");}},
                    _=lease_timer.tick()=>{
                        logger.trim_process_logs();
                        let (owners,expired)=leases.expire(std::time::Instant::now());
                        let mut rt=core.runtime.lock().await;
                        for owner in owners {rt.history.revoke_connection(owner);}
                        let locked=rt.presence.locked;drop(rt);
                        let preview=if locked{leases.revoke_preview().or(expired)}else{expired};
                        if let Some(session)=preview{let _=crate::platform::camera::stop_preview(Some(&session));}
                    }
                    Some(_)=connections.join_next(), if !connections.is_empty()=>{},
                    incoming=listener.accept()=>{
                        let Ok((stream,_))=incoming else {break;};
                        use std::os::fd::AsRawFd;
                        let (mut uid,mut gid)=(0,0);
                        if unsafe{libc::getpeereid(stream.as_raw_fd(),&mut uid,&mut gid)}!=0 || uid!=unsafe{libc::geteuid()} {continue;}
                        let Ok(permit)=slots.clone().try_acquire_owned() else {continue;};
                        let server=server.clone();
                        connections.spawn(async move {let _permit=permit;server.connection(stream).await;});
                    }
                }
            }
            core.begin_shutdown().await;
            if let Some(group)=workers_running.as_mut(){group.abort();}
            connections.abort_all();
            while connections.join_next().await.is_some() {}
            server.requests.stop();
            if tokio::time::timeout(std::time::Duration::from_secs(3),server.requests.drained()).await.is_err(){log::warn!("CONTROL_DRAIN_DEADLINE; effect=unknown");}
            if tokio::time::timeout(std::time::Duration::from_secs(3),core.tasks.drained()).await.is_err(){log::warn!("WORKER_DRAIN_DEADLINE; effect=unknown");}
            let _=core.db.call(|_|Ok(())).await;
            core.player.stop_now();
            let _=tokio::time::timeout(std::time::Duration::from_secs(2),tokio::task::spawn_blocking(||crate::platform::camera::stop_preview(None))).await;
            cleanup_host.shutdown();
            unsafe { native::ffi::oris_session_stop(); }
        });
        unsafe {
            native::ffi::oris_session_run();
        }
        let _ = runtime.block_on(worker);
        drop(_entered);
        runtime.shutdown_timeout(std::time::Duration::from_secs(5));
        let _ = std::fs::remove_file(socket);
        log::info!("SERVICE_STOP_COMPLETE");
        Ok(())
    }
}

pub fn run(arguments: Vec<String>) -> Result<(), String> {
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    {
        mac::run(arguments)
    }
    #[cfg(all(windows, feature = "isolated-release"))]
    {
        crate::platform::windows_service::run(arguments)
    }
    #[cfg(not(all(any(target_os = "macos", windows), feature = "isolated-release")))]
    {
        let _ = arguments;
        Err("Native service host is not implemented for this build yet".into())
    }
}
