//! Keep recoverable predecessor bundles out of application discovery without
//! changing their signed contents or the compatible installation journal.
use super::*;
use std::os::unix::fs::DirBuilderExt;

const DIRECTORY: &str = ".oris-archives.noindex";
const REGISTRAR: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

fn already_unregistered(path: &Path, output: &str) -> bool {
    // kLSApplicationNotFoundErr is the successful end state of an unregister retry.
    let missing = format!("failed to scan {}: -10814", path.display());
    output.lines().any(|line| line.trim() == missing)
}

fn predecessor_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("ORIS.previous-"))
        .and_then(|name| name.strip_suffix(".app"))
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
}
fn directory(parent: &Path) -> Result<PathBuf, String> {
    package::checked_path(parent, true)?;
    let root = parent.join(DIRECTORY);
    match fs::symlink_metadata(&root) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&root)
                .map_err(|_| "Cannot create application archive directory")?;
        }
        Err(_) => return Err("Cannot inspect application archive directory".into()),
    }
    package::checked_path(&root, true)?;
    let metadata = fs::metadata(&root).map_err(|_| "Cannot inspect archive ownership")?;
    if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 {
        return Err("Application archive directory has unsafe ownership or permissions".into());
    }
    Ok(root)
}
fn owned_directory(binding: &Binding) -> Result<PathBuf, String> {
    let parent = binding.app.parent().ok_or("Installation parent missing")?;
    let root = parent.join(DIRECTORY);
    if root.starts_with(&binding.data_dir) || binding.data_dir.starts_with(&root) {
        return Err("Application archive and business data paths must not overlap".into());
    }
    directory(parent)
}
fn register(path: &Path, current: bool) -> Result<(), String> {
    let mut command = Command::new(REGISTRAR);
    launch::clean_environment(&mut command);
    let mut child = command
        .arg(if current { "-f" } else { "-u" })
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Cannot update application discovery")?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child
                    .wait_with_output()
                    .map_err(|_| "Cannot read application discovery result")?;
                let diagnostic = format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                return if status.success() || (!current && already_unregistered(path, &diagnostic))
                {
                    Ok(())
                } else {
                    Err("Application discovery update failed; retry archive-previous".into())
                };
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    "Application discovery update did not complete; retry archive-previous".into(),
                );
            }
        }
    }
}
fn unregister(app: &Path) -> Result<(), String> {
    let client = app.join("Contents/Helpers/ORISClient.app");
    if client.exists() {
        package::checked_path(&client, true)?;
        register(&client, false)?;
    }
    register(app, false)
}
fn verify(app: &Path, binding: &Binding, expected: &SigningIdentity) -> Result<(), String> {
    let team = package::predecessor(app, binding.development)?;
    if team != binding.team_id || package::identity(app)? != *expected {
        return Err("Previous application identity changed; it was not archived".into());
    }
    Ok(())
}
fn inactive(app: &Path) -> Result<(), String> {
    let processes = Command::new("/bin/ps")
        .args(["-axo", "pid=,comm="])
        .output()
        .map_err(|_| "Cannot inspect active applications")?;
    if !processes.status.success() {
        return Err("Cannot confirm the previous application is inactive".into());
    }
    for line in String::from_utf8_lossy(&processes.stdout).lines() {
        let Some((pid, image)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        // An installed CLI may itself perform the upgrade. Its code has already
        // moved with the predecessor; other executors and GUI clients must stop.
        if pid.parse::<u32>().ok() != Some(std::process::id())
            && Path::new(image.trim()).starts_with(app)
        {
            return Err("Previous application is running; close it before archiving".into());
        }
    }
    Ok(())
}
fn move_previous(
    previous: &Path,
    binding: &Binding,
    expected: &SigningIdentity,
) -> Result<PathBuf, String> {
    let parent = binding.app.parent().ok_or("Installation parent missing")?;
    if previous.parent() != Some(parent) || !predecessor_name(previous) {
        return Err("Only named predecessor applications may be archived".into());
    }
    let destination = owned_directory(binding)?.join(previous.file_name().unwrap());
    if fs::symlink_metadata(previous).is_ok() {
        if fs::symlink_metadata(&destination).is_ok() {
            return Err("Archive destination already exists; neither copy was replaced".into());
        }
        verify(previous, binding, expected)?;
        inactive(previous)?;
        unregister(previous)?;
        rename(previous, &destination)?;
        fs::File::open(parent)
            .and_then(|file| file.sync_all())
            .map_err(|_| "Cannot sync the original application directory")?;
    }
    verify(&destination, binding, expected)?;
    inactive(&destination)?;
    unregister(&destination)?;
    Ok(destination)
}

pub(super) fn finish(journal: &Journal) -> Result<Option<PathBuf>, String> {
    let binding = &journal.new_binding;
    let archived = binding
        .app
        .parent()
        .ok_or("Installation parent missing")?
        .join(DIRECTORY)
        .join(
            journal
                .previous
                .file_name()
                .ok_or("Invalid previous application path")?,
        );
    let previous = if let Some(expected) = &journal.old_identity {
        if fs::symlink_metadata(&journal.previous).is_ok()
            || fs::symlink_metadata(&archived).is_ok()
        {
            Some(move_previous(&journal.previous, binding, expected)?)
        } else {
            None
        }
    } else {
        None
    };
    register(&binding.app, true)?;
    Ok(previous)
}

pub(super) fn all(binding: &Binding) -> Result<Value, String> {
    let parent = binding.app.parent().ok_or("Installation parent missing")?;
    let root = owned_directory(binding)?;
    let mut originals = Vec::new();
    // Include already archived entries so interrupted discovery cleanup is retryable.
    for directory in [parent, root.as_path()] {
        for entry in fs::read_dir(directory).map_err(|_| "Cannot list predecessor applications")? {
            let path = entry.map_err(|_| "Cannot read predecessor entry")?.path();
            if predecessor_name(&path) {
                originals.push(parent.join(path.file_name().unwrap()));
            }
        }
    }
    originals.sort();
    originals.dedup();
    let mut archived = Vec::new();
    for original in originals {
        let stored = root.join(original.file_name().unwrap());
        let available = if fs::symlink_metadata(&original).is_ok() {
            &original
        } else {
            &stored
        };
        package::predecessor(available, binding.development)?;
        let identity = package::identity(available)?;
        let destination = move_previous(&original, binding, &identity)?;
        archived
            .push(json!({"original":original,"app":destination,"code_hash":identity.code_hash}));
    }
    register(&binding.app, true)?;
    Ok(
        json!({"archive_directory":root,"archived":archived,"business_data_modified":false,"service_restarted":false}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_activity_check_allows_only_the_current_installer() {
        inactive(&std::env::current_exe().unwrap()).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().canonicalize().unwrap();
        let binary = app.join("sleep");
        fs::copy("/bin/sleep", &binary).unwrap();
        let mut process = Command::new(&binary).arg("30").spawn().unwrap();
        let blocked = inactive(&app);
        let _ = process.kill();
        let _ = process.wait();
        assert!(blocked.is_err());
        inactive(&app).unwrap();
    }
    #[test]
    fn missing_registration_is_retryable_but_other_failures_are_not() {
        let path = Path::new("/Applications/Old.app");
        assert!(already_unregistered(
            path,
            "failed to scan /Applications/Old.app: -10814\n from spotlight"
        ));
        assert!(!already_unregistered(
            path,
            "failed to scan /Applications/Old.app: -54"
        ));
        assert!(!already_unregistered(
            path,
            "failed to scan /Applications/Other.app: -10814"
        ));
    }
    #[test]
    fn archive_names_are_scoped_to_predecessors() {
        assert!(predecessor_name(Path::new(
            "ORIS.previous-82ba4eb5-c1a0-4e4b-905e-0249e6d169e9.app"
        )));
        for name in [
            "ORIS.app",
            "ORISClient.app",
            "ORIS.previous-invalid.app",
            "Other.previous-82ba4eb5-c1a0-4e4b-905e-0249e6d169e9.app",
        ] {
            assert!(!predecessor_name(Path::new(name)));
        }
    }
    #[test]
    fn archive_directory_rejects_aliases_and_public_permissions() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let other = parent.join("other");
        fs::create_dir(&other).unwrap();
        let root = parent.join(DIRECTORY);
        std::os::unix::fs::symlink(&other, &root).unwrap();
        assert!(directory(&parent).is_err());
        fs::remove_file(&root).unwrap();
        fs::create_dir(&root).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(directory(&parent).is_err());
        fs::remove_dir(&root).unwrap();
        assert_eq!(directory(&parent).unwrap(), root);
        assert_eq!(directory(&parent).unwrap(), root);
    }
}
