//! CLI reads only local connection metadata; all business actions run in Service.
use serde_json::{json, Value};
use std::{io::Read, path::PathBuf};

fn option_value(args: &mut impl Iterator<Item = String>, option: &str) -> Result<String, String> {
    match args.next() {
        Some(value) if !value.is_empty() && !value.starts_with('-') => Ok(value),
        _ => Err(format!("{option} requires a value")),
    }
}

pub fn run(arguments: Vec<String>) -> Result<(), String> {
    #[cfg(any(unix, all(windows, feature = "isolated-release")))]
    {
        let mut args = arguments.into_iter();
        let mut start_options = crate::control::lifecycle::StartOptions::default();
        let mut data = None;
        let mut legacy = None;
        let mut legacy_executable = None;
        let mut legacy_credentials = None;
        let mut package = None;
        let mut target_app = None;
        let mut no_start = false;
        let mut no_supervisor = false;
        let mut development_package = false;
        let mut retry_identity = false;
        let mut retry_removal = false;
        let mut launcher_pid = None;
        let mut key = None;
        let mut revision = None;
        let mut count = None;
        let mut stdin = false;
        let mut unlock = false;
        let mut words = Vec::new();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--data-dir" => data = Some(PathBuf::from(option_value(&mut args, &arg)?)),
                "--legacy-data-dir" => legacy = Some(PathBuf::from(option_value(&mut args, &arg)?)),
                "--legacy-executable" => {
                    legacy_executable = Some(PathBuf::from(option_value(&mut args, &arg)?))
                }
                "--legacy-credentials-dir" => {
                    legacy_credentials = Some(PathBuf::from(option_value(&mut args, &arg)?))
                }
                "--package" => package = Some(PathBuf::from(option_value(&mut args, &arg)?)),
                "--target-app" => target_app = Some(PathBuf::from(option_value(&mut args, &arg)?)),
                "--no-start" => no_start = true,
                "--no-supervisor" => no_supervisor = true,
                "--allow-development-package" => development_package = true,
                "--retry-identity-registration" => retry_identity = true,
                "--retry-identity-removal" => retry_removal = true,
                "--launcher-pid" => {
                    launcher_pid = Some(
                        option_value(&mut args, &arg)?
                            .parse::<u32>()
                            .map_err(|_| "Invalid launcher PID")?,
                    )
                }
                "--resources" => {
                    start_options.resources = Some(PathBuf::from(option_value(&mut args, &arg)?))
                }
                "--service-binary" => {
                    start_options.service_binary =
                        Some(PathBuf::from(option_value(&mut args, &arg)?))
                }
                "--gui-app" => {
                    start_options.gui_app = Some(PathBuf::from(option_value(&mut args, &arg)?))
                }
                "--no-workers" => start_options.no_workers = true,
                "--platform-ui" => start_options.platform_ui = true,
                "--request-key" => key = Some(option_value(&mut args, &arg)?),
                "--expected-revision" => {
                    revision = Some(
                        option_value(&mut args, &arg)?
                            .parse::<u64>()
                            .map_err(|_| "Invalid expected revision")?,
                    )
                }
                "--count" => {
                    count = Some(
                        option_value(&mut args, &arg)?
                            .parse::<usize>()
                            .map_err(|_| "Invalid event count")?,
                    )
                }
                "--params-stdin" => stdin = true,
                "--unlock-stdin" => {
                    stdin = true;
                    unlock = true;
                }
                "--help" | "-h" => {
                    println!("{}", crate::control::cli_routes::help());
                    return Ok(());
                }
                _ if arg.starts_with('-') => return Err("Unknown CLI option; use --help".into()),
                _ => words.push(arg),
            }
        }
        if launcher_pid.is_some()
            && (!cfg!(windows) || words.as_slice() != ["service", "uninstall-ui"])
        {
            return Err("Launcher PID applies only to Windows interactive uninstall".into());
        }
        if retry_removal
            && (!cfg!(windows) || words.as_slice() != ["service", "reconcile-uninstall"])
        {
            return Err(
                "Identity removal retry applies only to Windows service reconcile-uninstall".into(),
            );
        }
        if retry_identity
            && (!cfg!(windows) || words.as_slice() != ["service", "reconcile-install"])
        {
            return Err(
                "Identity registration retry applies only to Windows service reconcile-install"
                    .into(),
            );
        }
        #[cfg(all(windows, feature = "isolated-release"))]
        if words.as_slice() == ["service", "package-check"] {
            if target_app.is_some() || no_start || no_supervisor || legacy.is_some() {
                return Err(
                    "Installation options do not apply to read-only package inspection".into(),
                );
            }
            let path = package.ok_or("Package check requires --package")?;
            let verified = crate::platform::windows_package::inspect(&path, development_package)?;
            println!("{}",serde_json::to_string_pretty(&json!({"package":verified,"installed":false,"workers_started":false,"native_runtime_accepted":false})).map_err(|_|"Cannot encode package inspection")?);
            return Ok(());
        }
        #[cfg(not(windows))]
        if legacy_executable.is_some() || legacy_credentials.is_some() {
            return Err(
                "Legacy executable/credential-directory options apply only to Windows migration"
                    .into(),
            );
        }
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        if words.as_slice() == ["service", "package-check"] {
            if target_app.is_some() || no_start || no_supervisor {
                return Err("Installation options do not apply to package inspection".into());
            }
            let manifest = crate::platform::package::inspect(
                &package.ok_or("Package check requires --package")?,
                development_package,
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &json!({"package":manifest,"installed":false,"workers_started":false})
                )
                .map_err(|_| "Cannot encode package result")?
            );
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        let installation = words.len() == 2
            && words[0] == "service"
            && matches!(
                words[1].as_str(),
                "install"
                    | "rollback"
                    | "reconcile-install"
                    | "installation-status"
                    | "archive-previous"
            );
        #[cfg(all(windows, feature = "isolated-release"))]
        let installation = words.len() == 2
            && words[0] == "service"
            && matches!(
                words[1].as_str(),
                "install"
                    | "rollback"
                    | "reconcile-install"
                    | "installation-status"
                    | "uninstall"
                    | "uninstall-ui"
                    | "reconcile-uninstall"
                    | "cleanup-package"
            );
        #[cfg(not(all(any(target_os = "macos", windows), feature = "isolated-release")))]
        let installation = false;
        if !installation
            && (package.is_some()
                || development_package
                || target_app.is_some()
                || no_start
                || no_supervisor)
        {
            return Err(
                "Package/install options apply only to Service installation commands".into(),
            );
        }
        let data = match data {
            Some(data) => data,
            None => {
                #[cfg(all(target_os = "macos", feature = "isolated-release"))]
                {
                    if installation {
                        crate::storage::paths::home()?.join(".oris")
                    } else {
                        crate::platform::deployment::default_directory()?
                    }
                }
                #[cfg(all(windows, feature = "isolated-release"))]
                {
                    if words.as_slice() == ["service", "install"] && !development_package {
                        match crate::platform::windows_discovery::registered_directory()? {
                            Some(data) => data,
                            None => crate::platform::windows_runtime::user_data_directory()?,
                        }
                    } else {
                        crate::platform::windows_discovery::default_directory("cli")?
                    }
                }
                #[cfg(not(all(any(target_os = "macos", windows), feature = "isolated-release")))]
                {
                    return Err("Explicit --data-dir required".into());
                }
            }
        };
        if !data.is_absolute() {
            return Err("Data directory must be absolute".into());
        }
        if (legacy.is_some() || legacy_executable.is_some() || legacy_credentials.is_some())
            && words.as_slice() != ["service", "migrate"]
            && !(cfg!(windows) && words.as_slice() == ["service", "install"])
        {
            return Err("--legacy-data-dir applies only to service migrate".into());
        }
        #[cfg(all(windows, feature = "isolated-release"))]
        if words.len() == 2
            && words[0] == "service"
            && matches!(
                words[1].as_str(),
                "uninstall" | "uninstall-ui" | "reconcile-uninstall" | "cleanup-package"
            )
        {
            if no_start || no_supervisor || development_package || target_app.is_some() {
                return Err("Installation flags do not apply to exact-owner removal".into());
            }
            if words[1] != "cleanup-package" && package.is_some() {
                return Err("Only cleanup-package accepts --package during removal".into());
            }
            if start_options.resources.is_some()
                || start_options.service_binary.is_some()
                || start_options.gui_app.is_some()
                || start_options.no_workers
                || start_options.platform_ui
            {
                return Err("Launch options do not apply to exact-owner removal".into());
            }
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot initialize removal controller")?;
            let result = match words[1].as_str() {
                "uninstall" => {
                    runtime.block_on(crate::platform::windows_uninstall::apply(&data))?
                }
                "uninstall-ui" => runtime.block_on(
                    crate::platform::windows_uninstall::uninstall_ui(&data, launcher_pid),
                )?,
                "reconcile-uninstall" => runtime.block_on(
                    crate::platform::windows_uninstall::reconcile(&data, retry_removal),
                )?,
                _ => crate::platform::windows_uninstall::cleanup(
                    &data,
                    &package.ok_or("Code cleanup requires explicit --package")?,
                )?,
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&result)
                    .map_err(|_| "Cannot encode removal result")?
            );
            return Ok(());
        }
        #[cfg(all(windows, feature = "isolated-release"))]
        if words.len() == 2
            && words[0] == "service"
            && matches!(
                words[1].as_str(),
                "install" | "rollback" | "reconcile-install"
            )
        {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot initialize Windows installer")?;
            if start_options.resources.is_some()
                || start_options.service_binary.is_some()
                || start_options.gui_app.is_some()
                || start_options.platform_ui
            {
                return Err(
                    "Installed executables/resources come only from the verified package".into(),
                );
            }
            let result = if words[1] == "reconcile-install" {
                runtime.block_on(crate::platform::windows_install::reconcile(
                    &data,
                    !no_start,
                    retry_identity,
                ))?
            } else {
                if words[1] == "rollback"
                    && crate::platform::windows_binding::read(&data)?.is_none()
                {
                    return Err("No Windows installed owner to roll back".into());
                }
                let source = package.ok_or("Windows install requires --package")?;
                let target =
                    target_app.ok_or("Windows install requires explicit --target-app directory")?;
                if no_supervisor {
                    return Err("Windows installed owners require their scoped supervisor".into());
                }
                runtime.block_on(crate::platform::windows_install::apply(
                    &data,
                    &source,
                    &target,
                    crate::platform::windows_install::Options {
                        development: development_package,
                        workers: !start_options.no_workers,
                        activate: !no_start,
                        rollback: words[1] == "rollback",
                        legacy: if legacy.is_some()
                            || legacy_executable.is_some()
                            || legacy_credentials.is_some()
                        {
                            Some(crate::platform::windows_install::Legacy {
                                data: legacy.ok_or("First migration requires --legacy-data-dir")?,
                                executable: legacy_executable
                                    .ok_or("First migration requires --legacy-executable")?,
                                credentials: legacy_credentials
                                    .ok_or("First migration requires --legacy-credentials-dir")?,
                            })
                        } else {
                            None
                        },
                    },
                ))?
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&result)
                    .map_err(|_| "Cannot encode Windows install result")?
            );
            return Ok(());
        }
        #[cfg(all(windows, feature = "isolated-release"))]
        if words.as_slice() == ["service", "installation-status"] {
            println!(
                "{}",
                serde_json::to_string_pretty(&crate::platform::windows_binding::status(&data)?)
                    .map_err(|_| "Cannot encode Windows owner status")?
            );
            return Ok(());
        }
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        if installation {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot initialize installation tool")?;
            let value = if words[1] == "installation-status" {
                crate::platform::install::status(&data)?
            } else if words[1] == "archive-previous" {
                crate::platform::install::archive_previous(&data)?
            } else if words[1] == "reconcile-install" {
                runtime.block_on(crate::platform::install::reconcile(&data, !no_start))?
            } else {
                if words[1] == "rollback" && crate::platform::deployment::read(&data)?.is_none() {
                    return Err("No installed owner to roll back".into());
                }
                let source = package.ok_or("Installation requires --package")?;
                let target = target_app.ok_or("Installation requires explicit --target-app")?;
                let options = crate::platform::install::Options {
                    development: development_package,
                    supervised: !no_supervisor,
                    workers: !start_options.no_workers,
                    activate: !no_start,
                    login_home: crate::storage::paths::home()?
                        .canonicalize()
                        .map_err(|_| "Installation home must exist")?,
                };
                runtime.block_on(crate::platform::install::apply(
                    &data, &source, &target, options,
                ))?
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&value)
                    .map_err(|_| "Cannot encode installation result")?
            );
            return Ok(());
        }
        #[cfg(all(windows, feature = "isolated-release"))]
        if words.as_slice() == ["service", "migrate"] {
            let source = legacy.ok_or("Windows migration requires --legacy-data-dir")?;
            let executable = legacy_executable
                .ok_or("Windows migration requires explicit --legacy-executable")?;
            let credentials=legacy_credentials.ok_or("Windows migration requires explicit --legacy-credentials-dir (which may be absent)")?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot initialize Windows migration")?;
            let report = runtime.block_on(crate::storage::windows_migrate::migrate(
                &source,
                &data,
                &executable,
                &credentials,
            ))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report)
                    .map_err(|_| "Cannot encode migration result")?
            );
            return Ok(());
        }
        #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
        if words.len() == 2
            && words[0] == "service"
            && matches!(
                words[1].as_str(),
                "backup" | "prepare" | "reconcile" | "recovery-status" | "migrate"
            )
        {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot initialize recovery tool")?;
            let result = match words[1].as_str() {
                "backup" => json!({"backup":crate::storage::recovery::backup(&data)?}),
                #[cfg(target_os = "macos")]
                "migrate" => {
                    serde_json::to_value(runtime.block_on(crate::storage::recovery::migrate(
                        &legacy.ok_or("Migration requires --legacy-data-dir")?,
                        &data,
                    ))?)
                    .map_err(|_| "Cannot encode migration result")?
                }
                "prepare" | "reconcile" => serde_json::to_value(
                    runtime.block_on(crate::storage::recovery::prepare(&data))?,
                )
                .map_err(|_| "Cannot encode recovery result")?,
                _ => json!(crate::storage::recovery::status(&data)?),
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&result)
                    .map_err(|_| "Cannot encode recovery result")?
            );
            return Ok(());
        }
        if words.as_slice() == ["mcp"] {
            return crate::mcp::serve_stdio(&data);
        }
        if words.len() == 2
            && words[0] == "service"
            && matches!(words[1].as_str(), "start" | "restart" | "stop")
        {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot initialize lifecycle client")?;
            let result = runtime.block_on(async {
                if words[1] == "stop" {
                    crate::control::lifecycle::stop(&data).await
                } else {
                    if words[1] == "restart" {
                        crate::control::lifecycle::stop(&data).await?;
                    }
                    start_options.forward_process_overrides = true;
                    crate::control::lifecycle::start(&data, start_options).await
                }
            })?;
            println!(
                "{}",
                serde_json::to_string_pretty(&result)
                    .map_err(|_| "Cannot encode lifecycle result")?
            );
            return Ok(());
        }
        let mut params = json!({});
        let mut password = None;
        if stdin {
            let mut input = Vec::new();
            std::io::stdin()
                .take((crate::control::protocol::MAX_FRAME + 1) as u64)
                .read_to_end(&mut input)
                .map_err(|_| "Cannot read stdin")?;
            if input.len() > crate::control::protocol::MAX_FRAME {
                return Err("Input exceeds control limit".into());
            }
            let value: Value = serde_json::from_slice(&input)
                .map_err(|_| "Invalid input JSON; contents hidden")?;
            if unlock {
                password = Some(
                    value["password"]
                        .as_str()
                        .ok_or("Unlock input requires password")?
                        .to_owned(),
                );
                params = value.get("params").cloned().unwrap_or_else(|| json!({}));
            } else {
                params = value;
            }
        }
        let (method, params) = crate::control::cli_routes::resolve(&words, params)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Cannot initialize client")?;
        let value=runtime.block_on(async {
            let mut client=crate::control::client::Client::connect(&data).await?;
            if let Some(password)=password{client.call("unlock_history",json!({"password":password}),None).await?;}
            if method=="preview.watch" {
                if count==Some(0){return Err("Frame count must be positive".into());}
                client.call("gui.heartbeat",json!({"visible":true,"focused":false,"minimized":false}),None).await?;
                let started=client.call("preview.start",json!({}),None).await?;
                let session=started["session"]["session_id"].as_str().ok_or("Preview returned no session")?.to_owned();
                let capability=started["capability"].as_str().ok_or("Preview returned no capability")?.to_owned();
                let observed=async {
                    let mut frames=crate::control::client::Client::connect(&data).await?;
                    println!("{}",serde_json::to_string(&json!({"preview":started["session"]})).map_err(|_|"Cannot serialize preview")?);
                    let mut renewed=std::time::Instant::now();let mut last_frame=renewed;let mut sequence=None;let mut delivered=0;
                    loop {
                        if renewed.elapsed()>std::time::Duration::from_secs(3){client.call("gui.heartbeat",json!({"visible":true,"focused":false,"minimized":false}),None).await?;renewed=std::time::Instant::now();}
                        let frame=frames.call("preview.frame",json!({"session_id":session,"capability":capability}),None).await?;
                        if frame["active"]!=true||!frame["error"].is_null(){return Err("Preview stopped; inspect the device or owner session".into());}
                        if frame["image"].is_string()&&frame["sequence"].as_u64()!=sequence{sequence=frame["sequence"].as_u64();last_frame=std::time::Instant::now();println!("{}",serde_json::to_string(&frame).map_err(|_|"Cannot serialize frame")?);delivered+=1;if count.is_some_and(|count|delivered>=count){break Ok(json!({"frames":delivered}));}}
                        if last_frame.elapsed()>std::time::Duration::from_secs(5){return Err("Preview did not produce fresh frames".into());}
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    }
                }.await;
                let _=client.call("stop_camera_preview",json!({"session_id":session}),None).await;
                observed
            }else if method=="events.watch" {
                let watermark=client.call("events.subscribe",json!({}),None).await?;
                println!("{}",serde_json::to_string(&json!({"watermark":watermark})).map_err(|_|"Cannot serialize watermark")?);
                if count==Some(0){return Err("Event count must be positive".into());}
                let mut delivered=0;
                loop {
                    let value=client.call("events.next",json!({}),None).await?;
                    if value["resync_required"]==true{return Err("Event buffer overflowed; resubscribe and query current state".into());}
                    if !value["event"].is_null(){println!("{}",serde_json::to_string(&value).map_err(|_|"Cannot serialize event")?);delivered+=1;if count.is_some_and(|count|delivered>=count){break;}}
                }
                Ok(json!({"events":delivered}))
            }else if method=="operations.follow" {
                let id=params["id"].as_str().ok_or("Operation ID required")?;
                if count==Some(0){return Err("Observation count must be positive".into());}
                let mut previous=Value::Null;let mut delivered=0;
                loop {
                    let value=client.call("operations.get",json!({"id":id}),None).await?;
                    if value.is_null(){return Err("Operation not found".into());}
                    if value!=previous{println!("{}",serde_json::to_string(&value).map_err(|_|"Cannot serialize operation")?);delivered+=1;previous=value.clone();}
                    let terminal=crate::domain::operation::terminal(value["state"].as_str().unwrap_or(""));
                    if terminal||count.is_some_and(|count|delivered>=count){break Ok(json!({"operation_id":id,"terminal":terminal,"state":value["state"],"observations":delivered}));}
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
            }else{client.call_expected(&method,params,key.as_deref(),revision).await}
        })?;
        let output = if matches!(
            method.as_str(),
            "events.watch" | "operations.follow" | "preview.watch"
        ) {
            serde_json::to_string(&value)
        } else {
            serde_json::to_string_pretty(&value)
        }
        .map_err(|_| "Cannot serialize result")?;
        println!("{output}");
        Ok(())
    }
    #[cfg(not(any(unix, all(windows, feature = "isolated-release"))))]
    {
        let _ = arguments;
        Err("Windows Service lifecycle integration is not available in this build yet".into())
    }
}
