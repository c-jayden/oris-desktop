//! Read sparse-package identity through the OS Appx reader; never register it.
use super::{windows_identity::PackageIdentity, windows_package::Identity};
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        Storage::Packaging::Appx::*,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IStream,
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG, STGM_READ,
            STGM_SHARE_DENY_WRITE,
        },
        UI::Shell::SHCreateStreamOnFileEx,
    },
};
struct Apartment(bool);
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}
struct Text(PWSTR);
impl Text {
    unsafe fn value(&self) -> Result<String, String> {
        if self.0.is_null() {
            return Err("Identity text is missing".into());
        }
        let mut length = 0;
        while length < 32768 && *self.0 .0.add(length) != 0 {
            length += 1;
        }
        if length == 32768 {
            return Err("Identity text exceeds its bound".into());
        }
        String::from_utf16(std::slice::from_raw_parts(self.0 .0, length))
            .map_err(|_| "Invalid identity text".into())
    }
}
impl Drop for Text {
    fn drop(&mut self) {
        unsafe {
            CoTaskMemFree(Some(self.0 .0.cast()));
        }
    }
}
fn failure<T>(value: windows::core::Result<T>) -> Result<T, String> {
    value.map_err(|_| "Native sparse-package metadata is invalid or unavailable".into())
}

impl Apartment {
    fn new() -> Result<Self, String> {
        unsafe {
            let result = CoInitializeEx(None, COINIT_MULTITHREADED);
            if result.is_ok() {
                Ok(Self(true))
            } else if result == RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err("Package metadata apartment unavailable".into())
            }
        }
    }
}
unsafe fn stream(path: &Path) -> Result<IStream, String> {
    let mut path: Vec<u16> = path.as_os_str().encode_wide().collect();
    if path.contains(&0) || path.len() > 32760 {
        return Err("Invalid sparse package path".into());
    }
    path.push(0);
    failure(SHCreateStreamOnFileEx(
        PCWSTR(path.as_ptr()),
        (STGM_READ | STGM_SHARE_DENY_WRITE).0,
        0,
        false,
        None::<&IStream>,
    ))
}
unsafe fn metadata(manifest: IAppxManifestReader) -> Result<PackageIdentity, String> {
    let package = failure(manifest.GetPackageId())?;
    let name = Text(failure(package.GetName())?).value()?;
    let publisher = Text(failure(package.GetPublisher())?).value()?;
    let family = Text(failure(package.GetPackageFamilyName())?).value()?;
    let full_name = Text(failure(package.GetPackageFullName())?).value()?;
    let resource = Text(failure(package.GetResourceId())?).value()?;
    let architecture = failure(package.GetArchitecture())?;
    if !resource.is_empty()
        || !matches!(
            architecture,
            APPX_PACKAGE_ARCHITECTURE_NEUTRAL | APPX_PACKAGE_ARCHITECTURE_X64
        )
    {
        return Err("Sparse primary identity architecture/resource is unsupported".into());
    }
    let raw = failure(package.GetVersion())?;
    let version = format!(
        "{}.{}.{}.{}",
        raw >> 48,
        (raw >> 32) & 65535,
        (raw >> 16) & 65535,
        raw & 65535
    );
    let applications = failure(manifest.GetApplications())?;
    if !failure(applications.GetHasCurrent())?.as_bool() {
        return Err("Sparse identity has no application".into());
    }
    let application = failure(applications.GetCurrent())?;
    let aumid = Text(failure(application.GetAppUserModelId())?).value()?;
    let executable = Text(failure(
        application.GetStringValue(windows::core::w!("Executable")),
    )?)
    .value()?;
    let application_id = aumid
        .strip_prefix(&format!("{family}!"))
        .ok_or("Primary application does not belong to sparse identity family")?
        .to_owned();
    if failure(applications.MoveNext())?.as_bool() {
        return Err("Sparse identity has extra applications".into());
    }
    let result = PackageIdentity {
        name,
        publisher,
        version,
        family,
        full_name,
        application_id,
        executable,
    };
    result.validate()?;
    Ok(result)
}
pub fn inspect_package(path: &Path, signature_required: bool) -> Result<PackageIdentity, String> {
    let _apartment = Apartment::new()?;
    unsafe {
        let stream = stream(path)?;
        let factory: IAppxFactory =
            failure(CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER))?;
        let reader = failure(factory.CreatePackageReader(&stream))?;
        let file = failure(reader.GetFootprintFile(APPX_FOOTPRINT_FILE_TYPE_MANIFEST))?;
        if failure(file.GetSize())? > 256 * 1024 {
            return Err("Sparse identity manifest exceeds its bound".into());
        }
        if signature_required {
            failure(reader.GetFootprintFile(APPX_FOOTPRINT_FILE_TYPE_SIGNATURE))?;
        }
        metadata(failure(reader.GetManifest())?)
    }
}
pub fn inspect_registered_manifest(path: &Path) -> Result<PackageIdentity, String> {
    let _apartment = Apartment::new()?;
    unsafe {
        let stream = stream(path)?;
        let mut stat = STATSTG::default();
        failure(stream.Stat(&mut stat, STATFLAG_NONAME))?;
        if stat.cbSize > 256 * 1024 {
            return Err("Registered sparse manifest exceeds its bound".into());
        }
        let factory: IAppxFactory =
            failure(CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER))?;
        metadata(failure(factory.CreateManifestReader(&stream))?)
    }
}
pub fn verify(path: &Path, expected: &Identity, signature_required: bool) -> Result<(), String> {
    let actual = inspect_package(path, signature_required)?;
    if actual.name != expected.name
        || actual.publisher != expected.publisher
        || actual.version != expected.version
        || actual.application_id != expected.application_id
        || actual.executable != expected.executable
    {
        return Err(
            "Sparse package identity/version/application does not belong to the bound Service"
                .into(),
        );
    }
    Ok(())
}
