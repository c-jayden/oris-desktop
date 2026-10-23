//! Installed-job control uses a durable installation UUID. No diagnostic output
//! parsing, broad enumeration, kill-by-name, or kickstart -k is used.
use super::{
    deployment::{self, Binding},
    launch::{self, LaunchSpec},
    supervisor::mac,
};
use crate::storage::private_files;
use std::{
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(crate) trait Controller {
    fn command(&mut self, arguments: &[OsString]) -> Result<bool, String>;
}
pub(crate) struct System;
impl Controller for System {
    fn command(&mut self, arguments: &[OsString]) -> Result<bool, String> {
        let mut command = Command::new("/bin/launchctl");
        launch::clean_environment(&mut command);
        let mut child = command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Cannot start the per-user supervisor controller")?;
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status.success()),
                Ok(None) => {}
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Supervisor controller status unavailable".into());
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    "Supervisor request timed out; inspect lifecycle before repeating".into(),
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
fn target(binding: &Binding) -> String {
    format!("gui/{}/{}", unsafe { libc::geteuid() }, binding.label())
}
pub(crate) fn agent(binding: &Binding) -> PathBuf {
    binding.data_dir.join("control/service-agent.plist")
}
pub(crate) fn bytes(binding: &Binding) -> Result<Vec<u8>, String> {
    mac::definition_named(&binding.spec(), &binding.label(), binding.workers)
}
pub(crate) fn prepare(binding: &Binding) -> Result<(), String> {
    let bytes = bytes(binding)?;
    let path = agent(binding);
    let old = private_files::read(&path, 65536)?;
    if old.as_deref().is_some_and(|old| old != bytes) {
        return Err(
            "Supervisor definition changed; use offline installation reconciliation".into(),
        );
    }
    if old.is_none() {
        private_files::write(&path, &bytes, None)?;
    }
    Ok(())
}
pub(crate) fn start_with(
    binding: &Binding,
    controller: &mut impl Controller,
) -> Result<(), String> {
    if !binding.supervised {
        return Err("This development installation has no registered supervisor".into());
    }
    prepare(binding)?;
    let domain = format!("gui/{}", unsafe { libc::geteuid() });
    // Bootstrap may report an already-loaded bound UUID. Kickstart never kills
    // an existing instance; the Service still enforces the storage owner lock.
    let _loaded = controller.command(&[
        "bootstrap".into(),
        domain.into(),
        agent(binding).into_os_string(),
    ])?;
    if !controller.command(&["kickstart".into(), target(binding).into()])? {
        return Err("Cannot start the bound supervisor job; inspect status before retrying".into());
    }
    Ok(())
}
pub(crate) fn start(spec: &LaunchSpec) -> Result<(), String> {
    let binding = deployment::load(&spec.data_dir)?;
    if binding.spec() != *spec {
        return Err("Launch configuration differs from the installed owner".into());
    }
    start_with(&binding, &mut System)
}
/// Only the offline installer calls this, after holding both executor locks and
/// publishing a changing binding. A failed bootout keeps the cutover stopped.
pub(crate) fn unload_with(
    binding: &Binding,
    controller: &mut impl Controller,
) -> Result<(), String> {
    let expected = bytes(binding)?;
    if private_files::read(&agent(binding), 65536)?.as_deref() != Some(expected.as_slice()) {
        return Err("Cannot identify the exact managed job for cutover".into());
    }
    if controller.command(&["bootout".into(), target(binding).into()])? {
        return Ok(());
    }
    // A retry can find an already-unloaded UUID. Re-register only this bound
    // definition while the changing binding prevents either host from running
    // Core, then require a confirmed bootout. Do not infer absence from errors.
    let domain = format!("gui/{}", unsafe { libc::geteuid() });
    let _ = controller.command(&[
        "bootstrap".into(),
        domain.into(),
        agent(binding).into_os_string(),
    ])?;
    if !controller.command(&["bootout".into(), target(binding).into()])? {
        return Err("Supervisor unload was not confirmed; installation remains stopped".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake {
        results: std::collections::VecDeque<bool>,
        calls: Vec<Vec<OsString>>,
    }
    impl Controller for Fake {
        fn command(&mut self, args: &[OsString]) -> Result<bool, String> {
            self.calls.push(args.to_vec());
            Ok(self.results.pop_front().unwrap())
        }
    }
    fn binding(data: PathBuf) -> Binding {
        Binding {
            schema: 1,
            installation_id: uuid::Uuid::new_v4().to_string(),
            phase: "ready".into(),
            data_dir: data,
            app: "/fixture/ORIS.app".into(),
            login_home: "/fixture/home".into(),
            database_id: uuid::Uuid::new_v4().to_string(),
            build_id: "fixture".into(),
            version: "0.1.0".into(),
            team_id: None,
            code_hash: "a".repeat(40),
            development: true,
            supervised: true,
            workers: false,
        }
    }
    #[test]
    fn starting_a_loaded_owner_never_kills_or_targets_another_installation() {
        let root = tempfile::tempdir().unwrap();
        let binding = binding(root.path().to_owned());
        let mut controller = Fake {
            results: [false, true].into(),
            calls: vec![],
        };
        start_with(&binding, &mut controller).unwrap();
        assert_eq!(controller.calls[0][0], "bootstrap");
        assert_eq!(
            controller.calls[1],
            vec![OsString::from("kickstart"), target(&binding).into()]
        );
        assert!(controller.calls.iter().flatten().all(|arg| arg != "-k"));
        let saved = std::fs::read(agent(&binding)).unwrap();
        let mut other = binding.clone();
        other.installation_id = uuid::Uuid::new_v4().to_string();
        assert!(start_with(&other, &mut controller).is_err());
        assert_eq!(std::fs::read(agent(&binding)).unwrap(), saved);
    }
    #[test]
    fn login_disable_removes_only_its_file_and_does_not_stop_the_running_job() {
        let root = tempfile::tempdir().unwrap();
        let binding = binding(root.path().join("data"));
        let bytes = bytes(&binding).unwrap();
        let spec = binding.spec();
        mac::set_named(&spec, root.path(), true, &binding.label(), &bytes).unwrap();
        let path = mac::agent_path(root.path());
        assert!(path.exists());
        let unrelated = path.with_file_name("reminder.plist");
        std::fs::write(&unrelated, b"untouched").unwrap();
        mac::set_named(&spec, root.path(), false, &binding.label(), &bytes).unwrap();
        assert!(!path.exists());
        assert_eq!(std::fs::read(unrelated).unwrap(), b"untouched");
        // No controller is supplied to the preference operation: it cannot
        // bootout, kill or kickstart a live job as a side effect of disabling.
    }
    #[test]
    fn changed_definition_blocks_unload_before_any_system_command() {
        let root = tempfile::tempdir().unwrap();
        let binding = binding(root.path().to_owned());
        prepare(&binding).unwrap();
        let mut controller = Fake {
            results: [true].into(),
            calls: vec![],
        };
        std::fs::write(agent(&binding), b"changed").unwrap();
        assert!(unload_with(&binding, &mut controller).is_err());
        assert!(controller.calls.is_empty());
    }
}
