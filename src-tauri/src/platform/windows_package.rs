//! Read-only Windows package contract. Verification never executes package code.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
pub const HOST: &str = "com.jaydenh.oris.release";
pub const CLIENT: &str = "com.jaydenh.oris.release.client";
const MANIFEST: &str = "service-package.json";
const CATALOG: &str = "service-package.cat";
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub sha256: String,
    pub bytes: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub application_id: String,
    pub executable: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub layout: String,
    pub contract: u32,
    pub installation_contract: u32,
    pub identifier: String,
    pub client_identifier: String,
    pub version: String,
    pub build_id: String,
    pub development: bool,
    pub signer_sha256: Option<String>,
    pub service: String,
    pub cli: String,
    pub client: String,
    pub resources: String,
    pub identity: Identity,
    pub supported_database_schemas: Vec<u32>,
    pub files: BTreeMap<String, Entry>,
}
#[derive(Debug, Serialize)]
pub struct Verified {
    pub manifest: Manifest,
    pub manifest_sha256: String,
    pub catalog_sha256: String,
    pub signer_sha256: Option<String>,
    pub release_payload_verified: bool,
}
fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}
fn label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, b'.' | b'-' | b'_'))
}
pub(super) fn relative(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 240 || value.split('/').count() > 12 {
        return Err("Invalid package relative path".into());
    }
    for part in value.split('/') {
        let base = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        if part.is_empty()
            || matches!(part, "." | "..")
            || part.ends_with('.')
            || !part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
            || matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((base.starts_with("COM") || base.starts_with("LPT"))
                && base.len() == 4
                && matches!(base.as_bytes()[3], b'1'..=b'9'))
        {
            return Err("Package path is ambiguous or escapes its root".into());
        }
    }
    Ok(())
}
impl Manifest {
    pub fn validate(&self, development_allowed: bool) -> Result<(), String> {
        if self.schema != 1
            || self.layout != "windows-user-session-service"
            || self.contract != 1
            || self.identifier != HOST
            || self.client_identifier != CLIENT
            || self.service != "oris-service.exe"
            || self.cli != "oris.exe"
            || self.client != "oris-desktop.exe"
            || self.resources != "resources"
            || !label(&self.build_id)
            || !label(&self.version)
        {
            return Err("Unsupported Windows package layout/identity".into());
        }
        if self.installation_contract != 1
            && !(self.installation_contract == 0 && self.development && development_allowed)
        {
            return Err("Windows installation contract is unsupported".into());
        }
        if !development_allowed && (self.development || self.build_id == "development") {
            return Err("Development Windows packages cannot claim production trust".into());
        }
        if !self.development
            && self
                .signer_sha256
                .as_deref()
                .is_none_or(|value| !digest(value))
        {
            return Err("Production catalog signer fingerprint required".into());
        }
        if self
            .signer_sha256
            .as_deref()
            .is_some_and(|value| !digest(value))
        {
            return Err("Invalid signing certificate fingerprint".into());
        }
        if self.identity.name != "JaydenH.ORIS"
            || self.identity.application_id != "OrisDesktop"
            || self.identity.executable != self.service
            || self.identity.publisher.is_empty()
            || self.identity.publisher.len() > 512
            || self.identity.publisher.chars().any(char::is_control)
            || self.identity.version.split('.').count() != 4
            || self
                .identity
                .version
                .split('.')
                .any(|part| part.parse::<u16>().is_err())
        {
            return Err("Windows identity must belong to the primary Service".into());
        }
        if self.supported_database_schemas.is_empty()
            || self
                .supported_database_schemas
                .iter()
                .any(|schema| !(1..=6).contains(schema))
        {
            return Err("Unsupported Windows database contract".into());
        }
        if self.files.len() > 1024 || self.files.is_empty() {
            return Err("Invalid Windows package inventory size".into());
        }
        let mut names = BTreeSet::new();
        let mut spellings = BTreeMap::new();
        let mut total = 0u64;
        for (name, entry) in &self.files {
            relative(name)?;
            let mut prefix = String::new();
            for part in name.split('/') {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                if spellings
                    .insert(prefix.to_ascii_lowercase(), prefix.clone())
                    .is_some_and(|previous| previous != prefix)
                {
                    return Err("Package directory/file spelling is ambiguous on Windows".into());
                }
            }
            if matches!(name.to_ascii_lowercase().as_str(), MANIFEST | CATALOG)
                || !names.insert(name.to_ascii_lowercase())
                || !digest(&entry.sha256)
                || entry.bytes > MAX_FILE
            {
                return Err("Invalid or colliding package inventory entry".into());
            }
            total = total
                .checked_add(entry.bytes)
                .ok_or("Package size overflow")?;
        }
        if total > MAX_TOTAL {
            return Err("Windows package exceeds its total size bound".into());
        }
        for required in [
            self.service.as_str(),
            self.cli.as_str(),
            self.client.as_str(),
            "oris-service.runtime.json",
            "oris.runtime.json",
            "oris-desktop.runtime.json",
            "resources/MODEL_LICENSES.md",
            "resources/models/face_detection_yunet_2023mar.onnx",
            "resources/models/face_recognition_sface_2021dec.onnx",
            "identity/OrisIdentity.msix",
        ] {
            if !self.files.contains_key(required) {
                return Err(
                    "Windows package is missing a required role/model/identity file".into(),
                );
            }
        }
        if !self
            .files
            .keys()
            .any(|name| name.to_ascii_lowercase().ends_with(".dll"))
        {
            return Err("Windows native runtime DLL inventory is missing".into());
        }
        Ok(())
    }
}
fn checked(path: &Path, directory: bool) -> Result<(), String> {
    #[cfg(windows)]
    super::windows_files::validate(path)?;
    let metadata = fs::symlink_metadata(path).map_err(|_| "Package path unavailable")?;
    if metadata.file_type().is_symlink()
        || (metadata.is_dir() != directory)
        || (!directory && !metadata.is_file())
    {
        return Err("Package path type or alias is invalid".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 1024 != 0 {
            return Err("Package reparse points are not supported".into());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if !directory && metadata.nlink() != 1 {
            return Err("Package files cannot have hard links".into());
        }
    }
    Ok(())
}
fn root_path(root: &Path) -> Result<(), String> {
    if !root.is_absolute() {
        return Err("Package root must be absolute".into());
    }
    let canonical = root
        .canonicalize()
        .map_err(|_| "Package root unavailable")?;
    #[cfg(unix)]
    if canonical != root {
        return Err("Package root must be canonical".into());
    }
    #[cfg(windows)]
    {
        super::windows_files::validate(root)?;
        let key = |path: &Path| {
            path.to_string_lossy()
                .trim_start_matches(r"\\?\")
                .replace('/', r"\")
                .to_uppercase()
        };
        if key(root) != key(&canonical) {
            return Err("Package root must not follow aliases".into());
        }
    }
    for part in root.ancestors() {
        checked(part, true)?;
    }
    Ok(())
}
fn open(root: &Path, name: &str) -> Result<File, String> {
    relative(name)?;
    let path = root.join(name);
    for parent in path.parent().ok_or("Missing package parent")?.ancestors() {
        checked(parent, true)?;
        if parent == root {
            break;
        }
    }
    checked(&path, false)?;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x00200000);
    }
    let file = options
        .open(&path)
        .map_err(|_| "Cannot hold package file for verification")?;
    let _ = stamp(&file)?;
    Ok(file)
}
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    length: u64,
    identity: (u64, u64),
    modified: std::time::SystemTime,
}
fn stamp(file: &File) -> Result<Stamp, String> {
    let meta = file
        .metadata()
        .map_err(|_| "Cannot inspect held package file")?;
    if !meta.is_file() {
        return Err("Package entry must be a regular file".into());
    }
    #[cfg(unix)]
    let identity = {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err("Package hard links are not supported".into());
        }
        (meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let identity = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) } == 0
            || info.nNumberOfLinks != 1
            || info.dwFileAttributes & 1024 != 0
        {
            return Err("Unsafe package file identity".into());
        }
        (
            info.dwVolumeSerialNumber as u64,
            ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
        )
    };
    Ok(Stamp {
        length: meta.len(),
        identity,
        modified: meta
            .modified()
            .map_err(|_| "Package file timestamp unavailable")?,
    })
}
fn bytes(file: &mut File, limit: u64) -> Result<Vec<u8>, String> {
    if file
        .metadata()
        .map_err(|_| "Package file unavailable")?
        .len()
        > limit
    {
        return Err("Package metadata exceeds its bound".into());
    }
    let mut value = vec![];
    Read::by_ref(file)
        .take(limit + 1)
        .read_to_end(&mut value)
        .map_err(|_| "Cannot read package metadata")?;
    if value.len() as u64 > limit {
        return Err("Package metadata exceeds its bound".into());
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| "Cannot rewind package metadata")?;
    Ok(value)
}
fn hash(file: &mut File) -> Result<String, String> {
    let before = stamp(file)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    let mut total = 0u64;
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| "Cannot hash package file")?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > MAX_FILE {
            return Err("Package file exceeds its size bound".into());
        }
        hash.update(&buffer[..count]);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| "Cannot rewind package file")?;
    if stamp(file)? != before || total != before.length {
        return Err("Package changed during hashing".into());
    }
    Ok(format!("{:x}", hash.finalize()))
}
pub(super) fn inventory(root: &Path) -> Result<BTreeSet<String>, String> {
    fn walk(
        root: &Path,
        path: &Path,
        names: &mut BTreeSet<String>,
        depth: usize,
        visited: &mut usize,
    ) -> Result<(), String> {
        if depth > 12 {
            return Err("Package nesting exceeds its bound".into());
        }
        for item in fs::read_dir(path).map_err(|_| "Cannot enumerate package inventory")? {
            *visited += 1;
            if *visited > 2048 {
                return Err("Package directory inventory exceeds its bound".into());
            }
            let path = item.map_err(|_| "Invalid package entry")?.path();
            let meta = fs::symlink_metadata(&path).map_err(|_| "Cannot inspect package entry")?;
            if meta.is_dir() {
                checked(&path, true)?;
                walk(root, &path, names, depth + 1, visited)?;
            } else {
                checked(&path, false)?;
                let name = path
                    .strip_prefix(root)
                    .map_err(|_| "Package entry escapes root")?
                    .to_str()
                    .ok_or("Package names must be Unicode")?
                    .replace('\\', "/");
                relative(&name)?;
                if !names.insert(name) || names.len() > 1026 {
                    return Err("Package inventory exceeds its bound".into());
                }
            }
        }
        Ok(())
    }
    let mut names = BTreeSet::new();
    walk(root, root, &mut names, 0, &mut 0)?;
    Ok(names)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Runtime {
    schema: u32,
    sha256: String,
    identity: serde_json::Value,
}
fn role(file: &mut File, manifest: &Manifest, name: &str, desktop: bool) -> Result<(), String> {
    let metadata: Runtime = serde_json::from_slice(&bytes(file, 65536)?)
        .map_err(|_| "Invalid runtime role metadata")?;
    let identity = &metadata.identity;
    let executable = match name {
        "service" => &manifest.service,
        "cli" => &manifest.cli,
        _ => &manifest.client,
    };
    if metadata.schema != 1
        || metadata.sha256 != manifest.files[executable].sha256
        || identity["product"] != "ORIS"
        || identity["role"] != name
        || identity["contract"] != 1
        || identity["installation_contract"] != manifest.installation_contract
        || identity["standalone"] != true
        || identity["desktop"] != desktop
        || identity["build_id"] != manifest.build_id
        || identity["package_version"] != manifest.version
        || desktop && (identity["identifier"] != CLIENT || identity["frontend_embedded"] != true)
    {
        return Err("Runtime role/build does not match the sealed package".into());
    }
    Ok(())
}
fn inspect_with(
    root: &Path,
    development_allowed: bool,
    verify: impl Fn(&Path, &Path, &File) -> Result<String, String>,
    verify_identity: impl Fn(&Path, &File, &Identity, Option<&str>) -> Result<(), String>,
) -> Result<Verified, String> {
    root_path(root)?;
    let mut manifest_file = open(root, MANIFEST)?;
    let manifest_bytes = bytes(&mut manifest_file, 512 * 1024)?;
    let manifest: Manifest =
        serde_json::from_slice(&manifest_bytes).map_err(|_| "Invalid Windows package manifest")?;
    manifest.validate(development_allowed)?;
    let signed = !manifest.development || manifest.signer_sha256.is_some();
    let mut expected = manifest.files.keys().cloned().collect::<BTreeSet<_>>();
    expected.insert(MANIFEST.into());
    if signed {
        expected.insert(CATALOG.into());
    }
    if inventory(root)? != expected {
        return Err("Package files differ from the sealed inventory".into());
    }
    let catalog_path = root.join(CATALOG);
    let mut catalog = if signed {
        Some(open(root, CATALOG)?)
    } else {
        None
    };
    let catalog_hash = catalog.as_mut().map(hash).transpose()?.unwrap_or_default();
    let signer = if signed {
        let signer = verify(&catalog_path, &root.join(MANIFEST), &manifest_file)?;
        if manifest.signer_sha256.as_deref() != Some(signer.as_str()) {
            return Err("Package catalog signer differs from its declared identity".into());
        }
        Some(signer)
    } else {
        None
    };
    let mut held = vec![(MANIFEST.to_owned(), stamp(&manifest_file)?, manifest_file)];
    if let Some(catalog) = catalog {
        held.push((CATALOG.to_owned(), stamp(&catalog)?, catalog));
    }
    for (name, entry) in &manifest.files {
        let mut file = open(root, name)?;
        if stamp(&file)?.length != entry.bytes || hash(&mut file)? != entry.sha256 {
            return Err("Package file digest/size mismatch".into());
        }
        if signed && Some(verify(&catalog_path, &root.join(name), &file)?) != signer {
            return Err("Catalog members have different signing identities".into());
        }
        if name == "identity/OrisIdentity.msix" {
            verify_identity(
                &root.join(name),
                &file,
                &manifest.identity,
                signer.as_deref(),
            )?;
        }
        match name.as_str() {
            "oris-service.runtime.json" => role(&mut file, &manifest, "service", false)?,
            "oris.runtime.json" => role(&mut file, &manifest, "cli", false)?,
            "oris-desktop.runtime.json" => role(&mut file, &manifest, "client", true)?,
            _ => {}
        }
        held.push((name.clone(), stamp(&file)?, file));
    }
    // Keep held Windows files unreplaceable, then recheck paths as well as handles.
    // No verified result can silently refer to a different directory generation.
    root_path(root)?;
    if inventory(root)? != expected {
        return Err("Package inventory changed during inspection".into());
    }
    for (name, before, file) in held {
        if stamp(&file)? != before || stamp(&open(root, &name)?)? != before {
            return Err("Package changed during inspection".into());
        }
    }
    let release_payload_verified =
        manifest.installation_contract == 1 && !manifest.development && signer.is_some();
    Ok(Verified {
        manifest,
        manifest_sha256: format!("{:x}", Sha256::digest(&manifest_bytes)),
        catalog_sha256: catalog_hash,
        signer_sha256: signer,
        release_payload_verified,
    })
}
pub fn inspect(root: &Path, development_allowed: bool) -> Result<Verified, String> {
    #[cfg(windows)]
    {
        inspect_with(
            root,
            development_allowed,
            super::windows_catalog::member,
            |path, file, identity, signer| {
                if let Some(signer) = signer {
                    if super::windows_catalog::signature(path, file)? != signer {
                        return Err("Sparse package and catalog signing identities differ".into());
                    }
                }
                super::windows_msix::verify(path, identity, signer.is_some())
            },
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (root, development_allowed);
        Err("Native Windows catalog trust is required for package inspection".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(development: bool, contract: u32) -> (tempfile::TempDir, PathBuf, Manifest) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut manifest = Manifest {
            schema: 1,
            layout: "windows-user-session-service".into(),
            contract: 1,
            installation_contract: contract,
            identifier: HOST.into(),
            client_identifier: CLIENT.into(),
            version: "0.1.0".into(),
            build_id: "fixture-build".into(),
            development,
            signer_sha256: if development {
                None
            } else {
                Some("a".repeat(64))
            },
            service: "oris-service.exe".into(),
            cli: "oris.exe".into(),
            client: "oris-desktop.exe".into(),
            resources: "resources".into(),
            identity: Identity {
                name: "JaydenH.ORIS".into(),
                publisher: "CN=Fixture only".into(),
                version: "0.1.0.0".into(),
                application_id: "OrisDesktop".into(),
                executable: "oris-service.exe".into(),
            },
            supported_database_schemas: vec![6],
            files: BTreeMap::new(),
        };
        for name in [
            "oris-service.exe",
            "oris.exe",
            "oris-desktop.exe",
            "resources/MODEL_LICENSES.md",
            "resources/models/face_detection_yunet_2023mar.onnx",
            "resources/models/face_recognition_sface_2021dec.onnx",
            "identity/OrisIdentity.msix",
            "opencv_fixture.dll",
        ] {
            put(
                &root,
                &mut manifest,
                name,
                b"synthetic non-runnable fixture",
            );
        }
        for (name, executable, desktop) in [
            ("service", "oris-service.exe", false),
            ("cli", "oris.exe", false),
            ("client", "oris-desktop.exe", true),
        ] {
            let identity = serde_json::json!({"product":"ORIS","role":name,"contract":1,"installation_contract":contract,"standalone":true,"desktop":desktop,"build_id":manifest.build_id,"package_version":manifest.version,"identifier":CLIENT,"frontend_embedded":true});
            let sidecar = Path::new(executable)
                .with_extension("runtime.json")
                .to_string_lossy()
                .to_string();
            let body=serde_json::to_vec(&serde_json::json!({"schema":1,"sha256":manifest.files[executable].sha256,"identity":identity})).unwrap();
            put(&root, &mut manifest, &sidecar, &body);
        }
        save(&root, &manifest);
        if !development {
            fs::write(
                root.join(CATALOG),
                b"not a real signature; injected inventory tests only",
            )
            .unwrap();
        }
        (temp, root, manifest)
    }
    fn put(root: &Path, manifest: &mut Manifest, name: &str, body: &[u8]) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        manifest.files.insert(
            name.into(),
            Entry {
                sha256: format!("{:x}", Sha256::digest(body)),
                bytes: body.len() as u64,
            },
        );
    }
    fn save(root: &Path, manifest: &Manifest) {
        fs::write(root.join(MANIFEST), serde_json::to_vec(manifest).unwrap()).unwrap();
    }
    // Injection tests inventory/lineage only. It is never used by production
    // inspect and is not evidence of Authenticode, certificate or Windows runtime.
    fn simulated_trust(_: &Path, _: &Path, _: &File) -> Result<String, String> {
        Ok("a".repeat(64))
    }
    fn simulated_identity(_: &Path, _: &File, _: &Identity, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }
    #[test]
    fn contract_zero_development_preview_is_never_installable_or_production() {
        let (_temp, root, manifest) = fixture(true, 0);
        manifest.validate(true).unwrap();
        assert!(manifest.validate(false).is_err());
        let value = inspect_with(
            &root,
            true,
            |_, _, _| panic!("Unsigned development should not invoke certificate APIs"),
            simulated_identity,
        )
        .unwrap();
        assert!(!value.release_payload_verified);
        assert!(value.signer_sha256.is_none());
        assert!(inspect(&root, false).is_err());
    }
    #[test]
    fn inventory_and_role_lineage_are_checked_beyond_a_claimed_trust_result() {
        let (_temp, root, mut manifest) = fixture(false, 1);
        let value = inspect_with(&root, false, simulated_trust, simulated_identity).unwrap();
        assert!(value.release_payload_verified);
        assert_eq!(value.manifest.files.len(), 11);
        let sidecar = "oris-service.runtime.json";
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join(sidecar)).unwrap()).unwrap();
        value["identity"]["desktop"] = true.into();
        put(
            &root,
            &mut manifest,
            sidecar,
            &serde_json::to_vec(&value).unwrap(),
        );
        save(&root, &manifest);
        assert!(
            inspect_with(&root, false, simulated_trust, simulated_identity)
                .unwrap_err()
                .contains("role/build")
        );
    }
    #[test]
    fn tampered_or_extra_resources_and_a_different_signer_are_rejected() {
        let (_temp, root, _) = fixture(false, 1);
        assert!(inspect_with(
            &root,
            false,
            |_, _, _| Ok("b".repeat(64)),
            simulated_identity
        )
        .is_err());
        let model = root.join("resources/models/face_detection_yunet_2023mar.onnx");
        fs::write(&model, b"tampered").unwrap();
        assert!(inspect_with(&root, false, simulated_trust, simulated_identity).is_err());
        let (_temp, root, _) = fixture(false, 1);
        fs::write(root.join("unexpected.dll"), b"extra").unwrap();
        assert!(
            inspect_with(&root, false, simulated_trust, simulated_identity)
                .unwrap_err()
                .contains("inventory")
        );
    }
    #[test]
    fn windows_path_collisions_escape_and_primary_identity_mismatch_are_rejected() {
        let (_temp, _root, mut manifest) = fixture(true, 0);
        for name in [
            "../escape",
            "C:/absolute",
            "resources/file:stream",
            "resources/CON.txt",
            "resources/COM1.bin",
            "resources/a.",
            "resources/a\\b",
        ] {
            let mut broken = manifest.clone();
            broken.files.insert(
                name.into(),
                Entry {
                    sha256: "b".repeat(64),
                    bytes: 1,
                },
            );
            assert!(broken.validate(true).is_err(), "{name}");
        }
        manifest.files.insert(
            "Resources/extra.txt".into(),
            Entry {
                sha256: "c".repeat(64),
                bytes: 0,
            },
        );
        assert!(manifest.validate(true).is_err());
        let (_temp, _root, mut manifest) = fixture(true, 0);
        manifest.identity.executable = manifest.client.clone();
        assert!(manifest.validate(true).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn symlink_and_hardlink_packages_are_rejected_before_trust() {
        let (temp, root, _) = fixture(false, 1);
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        assert!(inspect_with(
            &alias,
            false,
            |_, _, _| panic!("Alias reached trust"),
            simulated_identity
        )
        .is_err());
        fs::remove_file(alias).unwrap();
        let model = root.join("resources/models/face_detection_yunet_2023mar.onnx");
        let link = root.join("another-link");
        fs::hard_link(model, link).unwrap();
        assert!(inspect_with(
            &root,
            false,
            |_, _, _| panic!("Hard link reached trust"),
            simulated_identity
        )
        .is_err());
    }
    #[test]
    fn changes_during_inspection_cannot_be_returned_as_a_verified_package() {
        let (_temp, root, _) = fixture(false, 1);
        let calls = std::cell::Cell::new(0);
        let result = inspect_with(
            &root,
            false,
            |_, _, _| {
                calls.set(calls.get() + 1);
                if calls.get() == 2 {
                    fs::write(root.join("late-file.dll"), b"appeared").unwrap();
                }
                Ok("a".repeat(64))
            },
            simulated_identity,
        );
        assert!(result.is_err());
    }
}
