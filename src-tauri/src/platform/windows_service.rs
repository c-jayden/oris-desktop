//! Independent interactive Windows executor. Installed cutover remains gated.
use crate::{
    app::{
        core::{register_system_callback, Core},
        host::CoreOptions,
        scheduler,
    },
    control::{events::Events, server::Server, windows_pipe},
    integrations::api,
    platform::{
        launch::LaunchSpec, native, session::NativeHost, windows_credentials, windows_runtime,
        windows_session,
    },
    storage,
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::watch;

pub fn run(arguments: Vec<String>) -> Result<(), String> {
    if arguments == ["--uninstall"] {
        return crate::platform::windows_uninstall::launch_ui();
    }
    if arguments.is_empty() || arguments == ["--launch-beta"] {
        let result = launch_client(!arguments.is_empty());
        if result.is_err() {
            use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
            let title: Vec<u16> = "ORIS".encode_utf16().chain(Some(0)).collect();
            let text: Vec<u16> =
                "ORIS could not open. Check the installation and Service logs, then try again."
                    .encode_utf16()
                    .chain(Some(0))
                    .collect();
            // Only an explicit primary app launch shows UI. Background task
            // failures retain diagnostics and never open this dialog.
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    text.as_ptr(),
                    title.as_ptr(),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
        return result;
    }
    let (mut data, mut resources, mut gui) = (None, None, None);
    let (mut workers, mut platform_ui, mut background) = (true, false, false);
    let mut seen = std::collections::HashSet::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if !seen.insert(argument.clone()) {
            return Err("Duplicate Service option".into());
        }
        match argument.as_str() {
            "--data-dir" | "--resources" | "--gui-app" => {
                let value = arguments
                    .next()
                    .filter(|value| !value.starts_with('-'))
                    .ok_or("Service option requires an absolute path")?;
                let value = Some(PathBuf::from(value));
                match argument.as_str() {
                    "--data-dir" => data = value,
                    "--resources" => resources = value,
                    _ => gui = value,
                }
            }
            "--no-workers" => workers = false,
            "--platform-ui" => platform_ui = true,
            "--background" => background = true,
            _ => return Err("Unknown Windows Service option".into()),
        }
    }
    let data = data.ok_or("Explicit --data-dir required for executor arguments")?;
    let resources = resources.ok_or("Explicit --resources required")?;
    crate::platform::windows_files::validate(&resources)?;
    crate::platform::windows_files::inspect_directory(&resources)?;
    if !resources.is_absolute() {
        return Err("Resources must be absolute".into());
    }
    let resources = resources
        .canonicalize()
        .map_err(|_| "Resources directory unavailable")?;
    if !resources.is_dir() {
        return Err("Resources must be a directory".into());
    }
    let data = windows_runtime::preflight(&data)?;
    let _lock = crate::instance::acquire_lock(&data)
        .map_err(|_| "Another executor owns this data directory")?;
    let bound = crate::platform::windows_binding::read(&data)?
        .map(|_| crate::platform::windows_binding::load(&data))
        .transpose()?;
    if let Some(binding) = &bound {
        let spec = binding.spec();
        if std::env::current_exe()
            .and_then(|path| path.canonicalize())
            .map_err(|_| "Service executable unavailable")?
            != spec.service_binary
            || resources != spec.resources
            || gui != spec.gui_app
            || workers != binding.workers
            || platform_ui
        {
            return Err("Windows host arguments/executable differ from installed binding".into());
        }
        let checked =
            crate::platform::windows_package::inspect(&binding.package, binding.development)?;
        if checked.manifest.installation_contract
            != crate::runtime_identity("service")["installation_contract"]
        {
            return Err("This Windows binary cannot activate that installation contract".into());
        }
        if !binding.development {
            crate::platform::windows_identity::require_host(&binding.package, &checked)?;
        }
    } else {
        windows_runtime::claim(&data)?;
    }

    let _legacy = if storage::recovery::receipt(&data)?.is_some() {
        storage::recovery::legacy_lock(&data)?
    } else {
        None
    };
    if bound.is_none() {
        windows_runtime::record_start(&data, !workers, platform_ui)?;
    }
    let logger = storage::service_log::install(&data.join("logs"))?;
    crate::app::diagnostics::install_panic_logging();
    storage::paths::install_service_data(data.clone())?;
    let environment =
        storage::env_file::EnvStore::open(&data, storage::config::capture_process_overrides())?;
    let env_path = environment.data_path().to_owned();
    storage::env_file::install(environment)?;
    let control = data.join("control");
    storage::private_files::directory(&control)?;
    let launch = bound.map(|binding| binding.spec()).unwrap_or(LaunchSpec {
        data_dir: data.clone(),
        resources: resources.clone(),
        service_binary: std::env::current_exe().map_err(|_| "Executable location unavailable")?,
        gui_app: gui,
        installed: false,
    });
    launch.validate()?;
    storage::private_files::put(
        &control.join("launch.json"),
        &serde_json::to_vec_pretty(&launch).map_err(|_| "Cannot encode launch metadata")?,
    )?;
    let token = windows_credentials::ensure_control(&data)?;
    if token.len() < 32 || token.len() > 256 || token.chars().any(char::is_control) {
        return Err("Invalid protected control credential".into());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| "Cannot create Service runtime")?;
    let entered = runtime.enter();
    let mut listener = windows_pipe::Listener::bind(&data)?;
    let (events, leases) = (
        Arc::new(Events::new(128)),
        Arc::new(crate::control::leases::Leases::default()),
    );
    let (stop, mut stopped) = watch::channel(false);
    let early_stop = stop.clone();
    let event_loop = windows_session::EventLoop::prepare(Arc::new(move || {
        let _ = early_stop.send(true);
    }))?;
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
        env_path: Some(env_path),
        host: host.clone(),
        import_legacy_credentials: false,
    }))?;
    runtime.block_on(core.db.recover_operations())?;
    host.attach(&core);
    let server = Arc::new(Server {
        core: core.clone(),
        events,
        token,
        stop: stop.clone(),
        workers_enabled: workers,
        leases: leases.clone(),
        preview_control: tokio::sync::Mutex::new(()),
        request_slots: Arc::new(tokio::sync::Semaphore::new(64)),
        safety_slots: Arc::new(tokio::sync::Semaphore::new(16)),
        requests: Default::default(),
        preview_slots: Arc::new(tokio::sync::Semaphore::new(1)),
    });
    host.start(&core);
    if workers || platform_ui || launch.gui_app.is_some() {
        native::initialize();
        register_system_callback(&core);
    }
    let mut group = if workers {
        let mut group = scheduler::start(core.clone());
        group.push(core.spawn_background(api::supervise(core.clone())));
        Some(group)
    } else {
        None
    };
    if !background && launch.gui_app.is_some() {
        let launch = launch.clone();
        runtime.spawn(async move {
            if !matches!(
                tokio::task::spawn_blocking(move || launch.open_gui()).await,
                Ok(Ok(()))
            ) {
                log::warn!("GUI_LAUNCH_FAILED; detail=redacted");
            }
        });
    }
    let cleanup_host = host.clone();
    log::info!("SERVICE_CONTROL_READY workers={workers}");
    let worker=runtime.spawn(async move{
        struct StopLoop(Arc<NativeHost>);impl Drop for StopLoop{fn drop(&mut self){self.0.shutdown();}}
        let _finish_loop=StopLoop(cleanup_host);let mut control_failed=false;
        let slots=Arc::new(tokio::sync::Semaphore::new(16));let mut connections=tokio::task::JoinSet::new();let mut timer=tokio::time::interval(Duration::from_secs(1));let mut credential_cleanup=tokio::time::interval(Duration::from_secs(60));
        loop{if *stopped.borrow(){break;}tokio::select!{
            _=stopped.changed()=>break,
            _=credential_cleanup.tick()=>{if core.db.cleanup_mail_credentials().await.is_err(){log::warn!("MAIL_CREDENTIAL_CLEANUP_PENDING; detail=redacted");}},
            _=timer.tick()=>{logger.trim_process_logs();let(owners,expired)=leases.expire(std::time::Instant::now());let mut state=core.runtime.lock().await;for owner in owners{state.history.revoke_connection(owner);}let locked=state.presence.locked;drop(state);let preview=if locked{leases.revoke_preview().or(expired)}else{expired};if let Some(session)=preview{let _=crate::platform::camera::stop_preview(Some(&session));}},
            Some(_)=connections.join_next(),if !connections.is_empty()=>{},
            incoming=listener.accept()=>{let stream=match incoming{Ok(stream)=>stream,Err(_)=>{log::error!("PIPE_ACCEPT_FAILED; detail=redacted");control_failed=true;break;}};let Ok(permit)=slots.clone().try_acquire_owned()else{continue;};let server=server.clone();connections.spawn(async move{let _permit=permit;server.connection(stream).await;});}
        }}
        core.begin_shutdown().await;if let Some(group)=group.as_mut(){group.abort();}connections.abort_all();while connections.join_next().await.is_some(){}server.requests.stop();
        if tokio::time::timeout(Duration::from_secs(3),server.requests.drained()).await.is_err(){log::warn!("CONTROL_DRAIN_DEADLINE; effect=unknown");}
        if tokio::time::timeout(Duration::from_secs(3),core.tasks.drained()).await.is_err(){log::warn!("WORKER_DRAIN_DEADLINE; effect=unknown");}
        let _=core.db.call(|_|Ok(())).await;core.player.stop_now();let _=tokio::time::timeout(Duration::from_secs(2),tokio::task::spawn_blocking(||crate::platform::camera::stop_preview(None))).await;
        let database=core.db.clone();drop(server);drop(core);(database,control_failed)

    });
    let outcome = event_loop.run();
    let _ = stop.send(true);
    let joined = runtime.block_on(worker);
    drop(event_loop);
    let (closed, control_failed) = match joined {
        Ok((database, failed)) => (runtime.block_on(database.close()), failed),
        Err(_) => (
            Err("Service shutdown task failed; inspect recovery state".into()),
            true,
        ),
    };
    drop(entered);
    runtime.shutdown_timeout(Duration::from_secs(5));
    if let Err(error) = closed {
        std::mem::forget(_lock);
        log::error!("SERVICE_STORAGE_SHUTDOWN_UNCONFIRMED; lock_retained_until_process_exit");
        return Err(error);
    }
    if control_failed {
        return Err(
            "Private control endpoint failed; storage is closed, inspect logs before restart"
                .into(),
        );
    }
    if outcome.is_ok() {
        log::info!("SERVICE_STOP_COMPLETE");
    }
    outcome
}

fn launch_client(beta: bool) -> Result<(), String> {
    let (data, options) = if beta {
        let exe = std::env::current_exe().map_err(|_| "Cannot locate beta installation")?;
        let app = exe
            .parent()
            .ok_or("Beta installation directory unavailable")?;
        (
            crate::platform::windows_discovery::local_data_directory()?.join("ORIS Beta Data"),
            crate::control::lifecycle::StartOptions {
                resources: Some(app.join("resources")),
                gui_app: Some(app.join("oris-desktop.exe")),
                service_binary: Some(exe),
                ..Default::default()
            },
        )
    } else {
        (
            crate::platform::windows_discovery::default_directory("service")?,
            Default::default(),
        )
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot initialize installed application launcher")?;
    runtime.block_on(async {
        crate::control::lifecycle::start(&data, options).await?;
        let mut client = crate::control::client::Client::connect(&data).await?;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let state = tokio::time::timeout(
                Duration::from_secs(3),
                client.call("service.status", serde_json::json!({}), None),
            )
            .await
            .map_err(|_| "Session observation timed out; GUI was not requested")??;
            if state["host"]["session_observer_active"] == true {
                if state["host"]["session_blocked"] != false {
                    return Err("User session is locked or inactive".into());
                }
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err("Session observer is unavailable; GUI was not requested".into());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        tokio::time::timeout(
            Duration::from_secs(10),
            client.call("service.open_gui", serde_json::json!({}), None),
        )
        .await
        .map_err(|_| {
            "GUI request outcome unknown; inspect the existing client before retrying"
        })??;
        Ok(())
    })
}
