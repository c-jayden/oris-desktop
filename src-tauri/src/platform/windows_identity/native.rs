// Use Windows deployment APIs to observe, register and remove the bound sparse package identity.
use super::{Observed, Registration, Removal, Transition};
use crate::platform::{
    windows_binding::Binding, windows_files, windows_legacy::Fence, windows_msix,
    windows_package::Verified, windows_security,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::{
    core::HSTRING,
    ApplicationModel::PackageSignatureKind,
    Foundation::Uri,
    Management::Deployment::{
        AddPackageOptions, DeploymentProgress, DeploymentResult, PackageManager,
    },
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

struct Apartment;
impl Apartment {
    fn new() -> Result<Self, String> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map_err(|_| "Sparse identity deployment requires a native MTA thread")?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}
fn native<T>(value: windows::core::Result<T>) -> Result<T, String> {
    value.map_err(|_| "Native registered identity/deployment is unavailable or invalid".into())
}
fn text(value: HSTRING) -> Result<String, String> {
    if value.len() > 32768 {
        return Err("Registered identity text exceeds its bound".into());
    }
    String::from_utf16(&value).map_err(|_| "Invalid registered identity Unicode".into())
}
fn observe(manager: &PackageManager) -> Result<Option<Registration>, String> {
    let user = windows_security::current_identity()?.user_sid;
    // Current user only. Read identifiers to select this exact product name,
    // then inspect only its metadata; foreign publishers cannot be hidden by
    // filtering to the desired publisher before ownership is checked.
    let packages = native(manager.FindPackagesByUserSecurityId(&HSTRING::from(user)))?;
    let iterator = native(packages.First())?;
    let mut found = None;
    let mut count = 0;
    while native(iterator.HasCurrent())? {
        count += 1;
        if count > 65536 {
            return Err("Current-user package inventory exceeds its bound".into());
        }
        let package = native(iterator.Current())?;
        let id = native(package.Id())?;
        if text(native(id.Name())?)?.eq_ignore_ascii_case("JaydenH.ORIS") {
            if found.is_some() {
                return Err("Multiple current-user ORIS identities require explicit repair".into());
            }
            if native(package.IsDevelopmentMode())?
                || native(package.SignatureKind())? == PackageSignatureKind::None
                || !native(native(package.Status())?.VerifyIsOK())?
            {
                return Err(
                    "Current ORIS identity is unsigned, development-registered or unhealthy".into(),
                );
            }
            let installed =
                PathBuf::from(text(native(native(package.InstalledLocation())?.Path())?)?);
            let identity =
                windows_msix::inspect_registered_manifest(&installed.join("AppxManifest.xml"))?;
            let v = native(id.Version())?;
            if identity.publisher != text(native(id.Publisher())?)?
                || identity.family != text(native(id.FamilyName())?)?
                || identity.full_name != text(native(id.FullName())?)?
                || identity.version != format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision)
            {
                return Err("Registered manifest differs from native package identity".into());
            }
            let external = PathBuf::from(text(native(
                native(package.EffectiveExternalLocation())?.Path(),
            )?)?);
            windows_files::inspect_directory(&external)?;
            let external_location = external
                .canonicalize()
                .map_err(|_| "Registered external location unavailable")?;
            found = Some(Registration {
                identity,
                external_location,
            });
        }
        native(iterator.MoveNext())?;
    }
    Ok(found)
}
fn target(package: &Path, checked: &Verified) -> Result<Registration, String> {
    if checked.manifest.development
        || !checked.release_payload_verified
        || checked.signer_sha256.is_none()
    {
        return Err("Installed identity requires a trusted signed production package".into());
    }
    let identity =
        windows_msix::inspect_package(&package.join("identity/OrisIdentity.msix"), true)?;
    let expected = &checked.manifest.identity;
    if identity.name != expected.name
        || identity.publisher != expected.publisher
        || identity.version != expected.version
        || identity.application_id != expected.application_id
        || identity.executable != expected.executable
    {
        return Err("Target sparse identity differs from verified package metadata".into());
    }
    let external_location = package
        .canonicalize()
        .map_err(|_| "Identity target directory unavailable")?;
    windows_files::inspect_directory(&external_location)?;
    Ok(Registration {
        identity,
        external_location,
    })
}
pub fn capture(
    package: &Path,
    checked: &Verified,
    previous: Option<&Binding>,
    legacy: Option<&Fence>,
    rollback: bool,
) -> Result<Transition, String> {
    let _apartment = Apartment::new()?;
    let manager = native(PackageManager::new())?;
    let before = observe(&manager)?;
    let next = target(package, checked)?;
    let signer = checked
        .signer_sha256
        .as_ref()
        .ok_or("Target signer missing")?;
    if let Some(previous) = previous {
        if previous.development {
            return Err("Developer ownership cannot silently become a production identity".into());
        }
        let old = crate::platform::windows_package::inspect(&previous.package, false)?;
        previous.same_package(&old)?;
        if old.signer_sha256.as_ref() != Some(signer)
            || before.as_ref() != Some(&target(&previous.package, &old)?)
        {
            return Err(
                "Registered prior identity/signer differs from the exact installed owner".into(),
            );
        }
    } else if let Some(legacy) = legacy {
        if legacy.signer()? != *signer {
            return Err(
                "Legacy executable signer differs; an explicit signer migration is required".into(),
            );
        }
        if let Some(before) = &before {
            let actual = before.external_location.join(&before.identity.executable);
            if actual
                .canonicalize()
                .map_err(|_| "Registered legacy executable unavailable")?
                != legacy.executable
            {
                return Err(
                    "Registered sparse identity does not belong to the selected legacy executable"
                        .into(),
                );
            }
        }
    } else if before.is_some() {
        return Err("Existing ORIS identity has no selected installed or legacy owner".into());
    }
    let plan = Transition {
        schema: 1,
        user_sid: windows_security::current_identity()?.user_sid,
        signer_sha256: signer.clone(),
        rollback,
        before,
        next,
    };
    plan.validate()?;
    Ok(plan)
}
pub fn validate_target(
    plan: &Transition,
    package: &Path,
    checked: &Verified,
) -> Result<(), String> {
    plan.validate()?;
    if plan.user_sid != windows_security::current_identity()?.user_sid
        || checked.signer_sha256.as_ref() != Some(&plan.signer_sha256)
        || target(package, checked)? != plan.next
    {
        return Err("Identity journal user/signer/target changed before deployment".into());
    }
    Ok(())
}
pub fn validate_installed(package: &Path, checked: &Verified) -> Result<(), String> {
    let _apartment = Apartment::new()?;
    let manager = native(PackageManager::new())?;
    if observe(&manager)?.as_ref() != Some(&target(package, checked)?) {
        return Err("Registered sparse identity differs from ready installed ownership".into());
    }
    Ok(())
}
pub fn require_host(package: &Path, checked: &Verified) -> Result<(), String> {
    let _apartment = Apartment::new()?;
    let expected = target(package, checked)?;
    let current = native(windows::ApplicationModel::Package::Current())?;
    let id = native(current.Id())?;
    let external = PathBuf::from(text(native(
        native(current.EffectiveExternalLocation())?.Path(),
    )?)?)
    .canonicalize()
    .map_err(|_| "Host identity external location unavailable")?;
    if text(native(id.FullName())?)? != expected.identity.full_name
        || text(native(id.FamilyName())?)? != expected.identity.family
        || external != expected.external_location
    {
        return Err(
            "Service process did not receive the bound primary Windows package identity".into(),
        );
    }
    Ok(())
}
pub fn package_is_registered(package: &Path) -> Result<bool, String> {
    let _apartment = Apartment::new()?;
    let manager = native(PackageManager::new())?;
    Ok(observe(&manager)?.is_some_and(|entry| entry.external_location == package))
}
pub fn removal_is_absent(plan: &Removal) -> Result<bool, String> {
    plan.validate()?;
    if plan.user_sid != windows_security::current_identity()?.user_sid {
        return Err("Removal observation belongs to another user".into());
    }
    let _apartment = Apartment::new()?;
    let manager = native(PackageManager::new())?;
    plan.present(observe(&manager)?.as_ref())
        .map(|present| !present)
}
pub enum Attempt {
    Ready,
    Failed(String),
    Unknown(String),
}
fn uri(path: &Path) -> Result<Uri, String> {
    windows_files::validate(path)?;
    let value = path.to_str().ok_or("Identity path must be Unicode")?;
    let value = value.strip_prefix(r"\\?\").unwrap_or(value);
    let url = reqwest::Url::from_file_path(Path::new(value))
        .map_err(|_| "Local identity file URI unavailable")?;
    native(Uri::CreateUri(&HSTRING::from(url.as_str())))
}
pub fn apply(
    plan: &Transition,
    package: &Path,
    checked: &Verified,
    allow_request: bool,
) -> Attempt {
    match apply_inner(plan, package, checked, allow_request) {
        Ok(result) => result,
        Err(message) if !allow_request => Attempt::Unknown(message),
        Err(message) => Attempt::Failed(message),
    }
}
fn apply_inner(
    plan: &Transition,
    package: &Path,
    checked: &Verified,
    allow_request: bool,
) -> Result<Attempt, String> {
    let _apartment = Apartment::new()?;
    validate_target(plan, package, checked)?;
    let manager = native(PackageManager::new())?;
    match plan.observed(observe(&manager)?.as_ref())? {
        Observed::Ready=>return Ok(Attempt::Ready),
        Observed::Before if !allow_request=>return Ok(Attempt::Unknown(
            "Prior identity deployment outcome is unknown; observe its terminal result before another request".into())),
        Observed::Before=>{},
    }
    let options = native(AddPackageOptions::new())?;
    native(options.SetExternalLocationUri(&uri(&plan.next.external_location)?))?;
    native(options.SetAllowUnsigned(false))?;
    native(options.SetForceAppShutdown(false))?;
    native(options.SetForceTargetAppShutdown(false))?;
    native(options.SetForceUpdateFromAnyVersion(plan.rollback))?;
    let operation=match manager.AddPackageByUriAsync(&uri(&package.join("identity/OrisIdentity.msix"))?,&options) {
        Ok(operation)=>operation,
        Err(_)=>return Ok(Attempt::Unknown("Identity request returned no operation handle; reconcile actual registration before retry".into())),
    };
    match wait(operation) {
        Attempt::Ready => {}
        result => return Ok(result),
    }
    match observe(&manager).and_then(|current| plan.observed(current.as_ref())) {
        Ok(Observed::Ready) => Ok(Attempt::Ready),
        Ok(_) => Ok(Attempt::Unknown(
            "Deployment returned success but exact target registration is unconfirmed".into(),
        )),
        Err(message) => Ok(Attempt::Unknown(message)),
    }
}
fn wait(
    operation: windows_future::IAsyncOperationWithProgress<DeploymentResult, DeploymentProgress>,
) -> Attempt {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let status = match operation.Status() {
            Ok(status) => status.0,
            Err(_) => {
                return Attempt::Unknown(
                    "Identity operation status unavailable; completion is unconfirmed".into(),
                )
            }
        };
        match status {
            0 => {
                if Instant::now() >= deadline {
                    let _ = operation.Cancel();
                    return Attempt::Unknown(
                    "Identity observation timed out; cancellation is unconfirmed and outcome remains unknown".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            1 => {
                let result = match operation.GetResults() {
                    Ok(result) => result,
                    Err(_) => {
                        return Attempt::Unknown("Identity completion result unavailable".into())
                    }
                };
                match result.ExtendedErrorCode() {
                    Ok(code) if code.0 == 0 => return Attempt::Ready,
                    Ok(_) => {
                        return Attempt::Failed(
                            "Native identity operation reported a terminal failure".into(),
                        )
                    }
                    Err(_) => {
                        return Attempt::Unknown(
                            "Identity extended completion result unavailable".into(),
                        )
                    }
                }
            }
            2 | 3 => return Attempt::Failed("Identity operation ended cancelled/failed".into()),
            _ => return Attempt::Unknown("Unsupported native identity operation status".into()),
        }
    }
}
pub fn capture_removal(package: &Path, checked: &Verified) -> Result<Removal, String> {
    let _apartment = Apartment::new()?;
    let owner = target(package, checked)?;
    let plan = Removal {
        schema: 1,
        user_sid: windows_security::current_identity()?.user_sid,
        signer_sha256: checked
            .signer_sha256
            .clone()
            .ok_or("Removal signer missing")?,
        owner,
    };
    plan.validate()?;
    let manager = native(PackageManager::new())?;
    plan.present(observe(&manager)?.as_ref())?;
    Ok(plan)
}
pub fn validate_removal(plan: &Removal, package: &Path, checked: &Verified) -> Result<(), String> {
    plan.validate()?;
    if plan.user_sid != windows_security::current_identity()?.user_sid
        || checked.signer_sha256.as_ref() != Some(&plan.signer_sha256)
        || target(package, checked)? != plan.owner
    {
        return Err(
            "Identity removal target/user/signer differs from its immutable journal".into(),
        );
    }
    Ok(())
}
pub fn remove(plan: &Removal, package: &Path, checked: &Verified, allow_request: bool) -> Attempt {
    match remove_inner(plan, package, checked, allow_request) {
        Ok(result) => result,
        Err(message) if !allow_request => Attempt::Unknown(message),
        Err(message) => Attempt::Failed(message),
    }
}
fn remove_inner(
    plan: &Removal,
    package: &Path,
    checked: &Verified,
    allow_request: bool,
) -> Result<Attempt, String> {
    let _apartment = Apartment::new()?;
    validate_removal(plan, package, checked)?;
    let manager = native(PackageManager::new())?;
    if !plan.present(observe(&manager)?.as_ref())? {
        return Ok(Attempt::Ready);
    }
    if !allow_request {
        return Ok(Attempt::Unknown(
            "Prior identity removal outcome is unknown; no second request sent".into(),
        ));
    }
    let operation = match manager
        .RemovePackageAsync(&HSTRING::from(plan.owner.identity.full_name.as_str()))
    {
        Ok(operation) => operation,
        Err(_) => {
            return Ok(Attempt::Unknown(
                "Identity removal returned no operation handle; inspect native completion".into(),
            ))
        }
    };
    match wait(operation) {
        Attempt::Ready => {}
        result => return Ok(result),
    }
    match observe(&manager).and_then(|current| plan.present(current.as_ref())) {
        Ok(false) => Ok(Attempt::Ready),
        Ok(true) => Ok(Attempt::Unknown(
            "Native removal returned success but identity absence is unconfirmed".into(),
        )),
        Err(message) => Ok(Attempt::Unknown(message)),
    }
}
