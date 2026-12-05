//! One current-user installed entry. No environment-based default data adoption
//! or legacy-directory probing; an explicit development connection stays explicit.
use super::windows_binding::Binding;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub schema: u32,
    pub user_sid: String,
    pub installation_id: String,
    pub database_id: String,
    pub data_dir: PathBuf,
    pub package: PathBuf,
    pub manifest_sha256: String,
    pub signer_sha256: String,
}
impl Entry {
    pub fn from_binding(binding: &Binding) -> Result<Self, String> {
        binding.metadata()?;
        if binding.development {
            return Err("Development ownership cannot claim the user's installed default".into());
        }
        Ok(Self {
            schema: 1,
            user_sid: binding.user_sid.clone(),
            installation_id: binding.installation_id.clone(),
            database_id: binding.database_id.clone(),
            data_dir: binding.data_dir.clone(),
            package: binding.package.clone(),
            manifest_sha256: binding.manifest_sha256.clone(),
            signer_sha256: binding
                .signer_sha256
                .clone()
                .ok_or("Installed signer missing")?,
        })
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != 1
            || uuid::Uuid::parse_str(&self.installation_id).is_err()
            || uuid::Uuid::parse_str(&self.database_id).is_err()
            || !self.user_sid.starts_with("S-1-")
            || self.user_sid.len() > 184
            || !self.user_sid[2..]
                .bytes()
                .all(|v| v.is_ascii_digit() || v == b'-')
            || !self.data_dir.is_absolute()
            || !self.package.is_absolute()
            || self.data_dir.starts_with(&self.package)
            || self.package.starts_with(&self.data_dir)
            || [&self.manifest_sha256, &self.signer_sha256]
                .iter()
                .any(|v| {
                    v.len() != 64
                        || !v
                            .bytes()
                            .all(|v| v.is_ascii_digit() || matches!(v, b'a'..=b'f'))
                })
        {
            return Err("Invalid per-user installed default identity".into());
        }
        Ok(())
    }
    pub fn matches(&self, binding: &Binding) -> Result<(), String> {
        self.validate()?;
        if binding.phase != "ready" || *self != Self::from_binding(binding)? {
            return Err("Installed default differs from the ready data/package binding".into());
        }
        Ok(())
    }
    pub fn for_role(
        &self,
        binding: &Binding,
        executable: &Path,
        role: &str,
    ) -> Result<PathBuf, String> {
        self.matches(binding)?;
        let name = match role {
            "service" => "oris-service.exe",
            "cli" => "oris.exe",
            "client" => "oris-desktop.exe",
            _ => return Err("Unknown installed executable role".into()),
        };
        if executable != binding.package.join(name) {
            return Err(
                "This executable is not the installed owner; supply explicit development data"
                    .into(),
            );
        }
        Ok(binding.data_dir.clone())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub before: Option<Entry>,
    pub next: Entry,
}
impl Transition {
    pub fn validate(&self) -> Result<(), String> {
        self.next.validate()?;
        if let Some(before) = &self.before {
            before.validate()?;
            if before.user_sid != self.next.user_sid
                || before.data_dir != self.next.data_dir
                || before.database_id != self.next.database_id
            {
                return Err(
                    "Installed default cannot switch to another user/dataset during upgrade".into(),
                );
            }
        }
        Ok(())
    }
    fn writable(&self, current: Option<&Entry>) -> Result<bool, String> {
        self.validate()?;
        if current == Some(&self.next) {
            return Ok(false);
        }
        // Only the offline, identity-verified journal publisher may restore an
        // absent index. A normal default query never repairs or guesses it.
        if current.is_none() || current == self.before.as_ref() {
            return Ok(true);
        }
        Err("Another installed default appeared; no pointer was replaced".into())
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::platform::{windows_files as files, windows_security};
    use std::ptr;
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    };
    struct Text(*mut u16);
    impl Drop for Text {
        fn drop(&mut self) {
            unsafe {
                windows::Win32::System::Com::CoTaskMemFree(Some(self.0.cast()));
            }
        }
    }
    fn folder_path(id: &windows_sys::core::GUID) -> Result<PathBuf, String> {
        windows_security::current_identity()?;
        let mut text = Text(ptr::null_mut());
        let status = unsafe {
            SHGetKnownFolderPath(id, KF_FLAG_DEFAULT as u32, ptr::null_mut(), &mut text.0)
        };
        if status != 0 || text.0.is_null() {
            return Err("Current user's local application folder unavailable".into());
        }
        let mut size = 0;
        while size < 32768 && unsafe { *text.0.add(size) } != 0 {
            size += 1;
        }
        if size == 32768 {
            return Err("Local application folder exceeds its bound".into());
        }
        let value = String::from_utf16(unsafe { std::slice::from_raw_parts(text.0, size) })
            .map_err(|_| "Local application folder is not Unicode")?;
        let base = PathBuf::from(value);
        files::inspect_directory(&base)?;
        let base = base
            .canonicalize()
            .map_err(|_| "Local application folder cannot be resolved")?;
        Ok(base)
    }
    pub fn profile_directory() -> Result<PathBuf, String> {
        folder_path(&windows_sys::Win32::UI::Shell::FOLDERID_Profile)
    }
    pub fn known_folder(id: &windows_sys::core::GUID) -> Result<PathBuf, String> {
        let base = folder_path(id)?;
        files::owned_path(&base, true)?;
        Ok(base)
    }
    pub fn local_data_directory() -> Result<PathBuf, String> {
        known_folder(&FOLDERID_LocalAppData)
    }
    fn root() -> Result<PathBuf, String> {
        Ok(local_data_directory()?
            .join("ORISService")
            .join("installation"))
    }
    fn read_at(root: &Path) -> Result<(Option<Vec<u8>>, Option<Entry>), String> {
        let bytes = files::read(&root.join("default.json"), 32768)?;
        let entry = bytes
            .as_ref()
            .map(|bytes| {
                serde_json::from_slice::<Entry>(bytes)
                    .map_err(|_| "Invalid installed default metadata")
            })
            .transpose()?;
        if let Some(entry) = &entry {
            entry.validate()?;
            if entry.user_sid != windows_security::current_identity()?.user_sid {
                return Err("Installed default belongs to another user".into());
            }
        }
        Ok((bytes, entry))
    }
    pub struct Guard {
        root: PathBuf,
        _lock: files::DataLock,
    }
    pub fn installation_lock() -> Result<Guard, String> {
        let root = root()?;
        files::directory(&root)?;
        let root = root
            .canonicalize()
            .map_err(|_| "Installed index directory unavailable")?;
        let lock = files::installation_lock(&root)?;
        Ok(Guard { root, _lock: lock })
    }
    pub fn capture(
        guard: &Guard,
        previous: Option<&Binding>,
        next: &Binding,
    ) -> Result<Transition, String> {
        let (_, before) = read_at(&guard.root)?;
        if let Some(current) = &before {
            let previous = previous.ok_or(
                "An installed default already owns this user; select that exact installation",
            )?;
            current.matches(previous)?;
        }
        let plan = Transition {
            before,
            next: Entry::from_binding(next)?,
        };
        plan.validate()?;
        Ok(plan)
    }
    pub fn publish(guard: &Guard, plan: &Transition, binding: &Binding) -> Result<(), String> {
        plan.validate()?;
        plan.next.matches(binding)?;
        if binding.user_sid != windows_security::current_identity()?.user_sid {
            return Err("Cannot publish another user's installed default".into());
        }
        let root = &guard.root;
        let (before, current) = read_at(root)?;
        if !plan.writable(current.as_ref())? {
            return Ok(());
        }
        let bytes =
            serde_json::to_vec_pretty(&plan.next).map_err(|_| "Cannot encode installed default")?;
        if bytes.len() > 32768 {
            return Err("Installed default exceeds its reader bound".into());
        }
        files::write(&root.join("default.json"), &bytes, before.as_deref())
    }
    pub fn remove(guard: &Guard, owner: &Binding) -> Result<(), String> {
        let expected = Entry::from_binding(owner)?;
        let (bytes, current) = read_at(&guard.root)?;
        match current {
            None => Ok(()),
            Some(current) if current == expected => files::remove(
                &guard.root.join("default.json"),
                bytes
                    .as_deref()
                    .ok_or("Installed default bytes unavailable")?,
            ),
            _ => Err("Another installed default appeared; it was not removed".into()),
        }
    }
    pub fn uses_package(guard: &Guard, package: &Path) -> Result<bool, String> {
        Ok(read_at(&guard.root)?
            .1
            .is_some_and(|entry| entry.package == package))
    }
    pub fn registered_directory() -> Result<Option<PathBuf>, String> {
        Ok(read_at(&root()?)?.1.map(|entry| entry.data_dir))
    }
    pub fn default_directory(role: &str) -> Result<PathBuf, String> {
        let (_, entry) = read_at(&root()?)?;
        let entry = entry
            .ok_or("No installed default; supply --data-dir for development or installation")?;
        let binding = super::super::windows_binding::load(&entry.data_dir)?;
        let executable = std::env::current_exe()
            .and_then(|path| path.canonicalize())
            .map_err(|_| "Current executable unavailable")?;
        let data = entry.for_role(&binding, &executable, role)?;
        running(&binding, role)?;
        Ok(data)
    }
    fn running(binding: &Binding, role: &str) -> Result<(), String> {
        let identity = crate::runtime_identity(role);
        if identity["build_id"] != binding.build_id
            || identity["package_version"] != binding.version
            || !binding.development && identity["installation_contract"] != 1
        {
            return Err("Running executable build/version differs from installed ownership".into());
        }
        Ok(())
    }
    pub fn client_directory(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
        let Some(data) = explicit else {
            return default_directory("client");
        };
        files::validate(&data)?;
        if super::super::windows_binding::read(&data)?.is_some() {
            let binding = super::super::windows_binding::load(&data)?;
            let executable = std::env::current_exe()
                .and_then(|path| path.canonicalize())
                .map_err(|_| "GUI executable unavailable")?;
            if binding.spec().gui_app.as_ref() != Some(&executable) {
                return Err("GUI executable differs from its selected installed client".into());
            }
            running(&binding, "client")?;
            return Ok(binding.data_dir);
        }
        // Explicit developer connections retain their existing dataset policy.
        // No installed index or default production location is written here.
        if files::read(&data.join("control/windows-development.json"), 8192)?.is_none() {
            return Err("No owned developer dataset; start its Service explicitly first".into());
        }
        super::super::windows_runtime::preflight(&data)
    }
}
#[cfg(windows)]
pub use native::{
    capture, client_directory, default_directory, installation_lock, known_folder,
    local_data_directory, profile_directory, publish, registered_directory, remove, uses_package,
    Guard,
};

#[cfg(test)]
mod tests {
    use super::*;
    fn binding() -> Binding {
        let base = PathBuf::from(if cfg!(windows) {
            r"C:\fixture"
        } else {
            "/fixture"
        });
        Binding {
            schema: 1,
            installation_id: uuid::Uuid::new_v4().to_string(),
            phase: "ready".into(),
            user_sid: "S-1-5-21-123".into(),
            data_dir: base.join("data"),
            package: base.join("package"),
            database_id: uuid::Uuid::new_v4().to_string(),
            build_id: "fixture".into(),
            version: "1.0.0".into(),
            manifest_sha256: "a".repeat(64),
            catalog_sha256: "b".repeat(64),
            signer_sha256: Some("c".repeat(64)),
            development: false,
            supervised: true,
            workers: true,
        }
    }
    #[test]
    fn default_resolution_requires_the_exact_ready_dataset_package_and_role() {
        let binding = binding();
        let entry = Entry::from_binding(&binding).unwrap();
        for (role, name) in [
            ("service", "oris-service.exe"),
            ("cli", "oris.exe"),
            ("client", "oris-desktop.exe"),
        ] {
            assert_eq!(
                entry
                    .for_role(&binding, &binding.package.join(name), role)
                    .unwrap(),
                binding.data_dir
            );
        }
        assert!(entry
            .for_role(&binding, &binding.package.join("oris.exe"), "service")
            .is_err());
        let mut changed = binding.clone();
        changed.database_id = uuid::Uuid::new_v4().to_string();
        assert!(entry.matches(&changed).is_err());
        changed = binding.clone();
        changed.phase = "changing".into();
        assert!(entry.matches(&changed).is_err());
        changed = binding;
        changed.manifest_sha256 = "d".repeat(64);
        assert!(entry.matches(&changed).is_err());
    }
    #[test]
    fn default_publication_is_idempotent_and_never_replaces_a_foreign_owner() {
        let old = binding();
        let before = Entry::from_binding(&old).unwrap();
        let mut next = old.clone();
        next.installation_id = uuid::Uuid::new_v4().to_string();
        next.package.set_file_name("new-package");
        let plan = Transition {
            before: Some(before.clone()),
            next: Entry::from_binding(&next).unwrap(),
        };
        assert!(plan.writable(Some(&before)).unwrap());
        assert!(plan.writable(None).unwrap());
        assert!(!plan.writable(Some(&plan.next)).unwrap());
        let foreign = Entry::from_binding(&binding()).unwrap();
        assert!(plan.writable(Some(&foreign)).is_err());
        let mut changed = plan;
        changed.next.database_id = uuid::Uuid::new_v4().to_string();
        assert!(changed.validate().is_err());
    }
    #[test]
    fn developer_or_unscoped_metadata_cannot_claim_the_user_default() {
        let mut binding = binding();
        binding.development = true;
        assert!(Entry::from_binding(&binding).is_err());
        binding.development = false;
        let mut entry = Entry::from_binding(&binding).unwrap();
        entry.user_sid = "other-user".into();
        assert!(entry.validate().is_err());
        entry = Entry::from_binding(&binding).unwrap();
        entry.data_dir = entry.package.clone();
        assert!(entry.validate().is_err());
    }
}
