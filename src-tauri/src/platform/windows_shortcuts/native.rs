// Read and publish Windows shell links after checking their ownership and expected targets.
use super::{Change, Link, Plan, Spec};
use crate::platform::{
    windows_binding::Binding, windows_discovery, windows_files as files, windows_legacy::Fence,
    windows_security,
};
use std::{
    path::{Path, PathBuf},
    ptr,
};
use windows::{
    core::{Interface, PCWSTR},
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistStream,
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STATFLAG_NONAME, STATSTG,
            STREAM_SEEK_SET,
        },
        UI::Shell::{Common::ITEMIDLIST, *},
    },
};
struct Apartment(bool);
impl Apartment {
    fn new() -> Result<Self, String> {
        unsafe {
            let status = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if status.is_ok() {
                Ok(Self(true))
            } else if status == RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err("Shell link apartment unavailable".into())
            }
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}
fn native<T>(value: windows::core::Result<T>) -> Result<T, String> {
    value.map_err(|_| "Native launcher metadata unavailable or invalid".into())
}
fn text(value: &[u16]) -> Result<String, String> {
    let size = value
        .iter()
        .position(|v| *v == 0)
        .ok_or("Launcher metadata exceeded its string bound")?;
    String::from_utf16(&value[..size]).map_err(|_| "Invalid launcher Unicode".into())
}
fn path(value: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(value);
    files::validate(&path)?;
    if path.exists() {
        files::owned_path(&path, path.is_dir())?;
        return path
            .canonicalize()
            .map_err(|_| "Launcher target path unavailable".into());
    }
    Ok(if value.starts_with(r"\\?\") {
        path
    } else {
        PathBuf::from(format!(r"\\?\{value}"))
    })
}
fn wide(path: &Path) -> Result<Vec<u16>, String> {
    files::validate(path)?;
    let value = path.to_str().ok_or("Launcher path must be Unicode")?;
    Ok(value
        .strip_prefix(r"\\?\")
        .unwrap_or(value)
        .encode_utf16()
        .chain(Some(0))
        .collect())
}
struct Pidl(*mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe {
            CoTaskMemFree(Some(self.0.cast()));
        }
    }
}
fn inspect(bytes: &[u8]) -> Result<Spec, String> {
    if bytes.is_empty() || bytes.len() > 65536 {
        return Err("Launcher file exceeds its bound".into());
    }
    let _apartment = Apartment::new()?;
    unsafe {
        let link: IShellLinkW = native(CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER))?;
        let stream = SHCreateMemStream(Some(bytes)).ok_or("Launcher memory stream unavailable")?;
        let persist: IPersistStream = native(link.cast())?;
        native(persist.Load(&stream))?;
        let data: IShellLinkDataList = native(link.cast())?;
        let flags = native(data.GetFlags())?;
        let unsafe_flags = SLDF_HAS_DARWINID.0
            | SLDF_RUNAS_USER.0
            | SLDF_HAS_EXP_SZ.0
            | SLDF_PREFER_ENVIRONMENT_PATH.0
            | SLDF_RUN_WITH_SHIMLAYER.0
            | SLDF_FORCE_UNCNAME.0;
        if flags & unsafe_flags as u32 != 0 {
            return Err("Advertised/elevated/expanded launcher is not adopted".into());
        }
        let (mut target, mut args, mut directory, mut description) = (
            vec![0u16; 32768],
            vec![0u16; 32768],
            vec![0u16; 32768],
            vec![0u16; 32768],
        );
        native(link.GetPath(&mut target, ptr::null_mut(), SLGP_RAWPATH.0 as u32))?;
        native(link.GetArguments(&mut args))?;
        native(link.GetWorkingDirectory(&mut directory))?;
        native(link.GetDescription(&mut description))?;
        let target = path(&text(&target)?)?;
        let pidl = Pidl(native(link.GetIDList())?);
        if !pidl.0.is_null() {
            let mut linked = vec![0u16; 32768];
            if !SHGetPathFromIDListEx(pidl.0, &mut linked, GPFIDL_DEFAULT).as_bool()
                || path(&text(&linked)?)? != target
            {
                return Err("Launcher PIDL conflicts with its local path".into());
            }
        }
        let directory = text(&directory)?;
        Ok(Spec {
            target,
            arguments: text(&args)?,
            directory: if directory.is_empty() {
                PathBuf::new()
            } else {
                path(&directory)?
            },
            description: text(&description)?,
        })
    }
}
fn encode(spec: &Spec, icon: &Path) -> Result<Vec<u8>, String> {
    let _apartment = Apartment::new()?;
    unsafe {
        let link: IShellLinkW = native(CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER))?;
        let target = wide(&spec.target)?;
        let directory = wide(&spec.directory)?;
        let icon = wide(icon)?;
        let description: Vec<u16> = spec.description.encode_utf16().chain(Some(0)).collect();
        native(link.SetPath(PCWSTR(target.as_ptr())))?;
        native(link.SetArguments(windows::core::w!("")))?;
        native(link.SetWorkingDirectory(PCWSTR(directory.as_ptr())))?;
        native(link.SetDescription(PCWSTR(description.as_ptr())))?;
        native(link.SetIconLocation(PCWSTR(icon.as_ptr()), 0))?;
        let persist: IPersistStream = native(link.cast())?;
        let stream = SHCreateMemStream(None).ok_or("Launcher output stream unavailable")?;
        native(persist.Save(&stream, true))?;
        let mut stat = STATSTG::default();
        native(stream.Stat(&mut stat, STATFLAG_NONAME))?;
        if stat.cbSize == 0 || stat.cbSize > 65536 {
            return Err("Generated launcher exceeds its bound".into());
        }
        native(stream.Seek(0, STREAM_SEEK_SET, None))?;
        let mut bytes = vec![0u8; stat.cbSize as usize];
        let mut read = 0;
        stream
            .Read(
                bytes.as_mut_ptr().cast(),
                bytes.len() as u32,
                Some(&mut read),
            )
            .ok()
            .map_err(|_| "Cannot read generated launcher")?;
        if read as usize != bytes.len() {
            return Err("Generated launcher was truncated".into());
        }
        drop(persist);
        drop(link);
        drop(stream);
        Ok(bytes)
    }
}
fn slot(slot: &str) -> Result<PathBuf, String> {
    match slot {
        "programs" => Ok(windows_discovery::known_folder(
            &windows_sys::Win32::UI::Shell::FOLDERID_Programs,
        )?
        .join("ORIS Desktop.lnk")),
        "programs-folder" => Ok(windows_discovery::known_folder(
            &windows_sys::Win32::UI::Shell::FOLDERID_Programs,
        )?
        .join("ORIS Desktop")
        .join("ORIS Desktop.lnk")),
        "desktop" => Ok(windows_discovery::known_folder(
            &windows_sys::Win32::UI::Shell::FOLDERID_Desktop,
        )?
        .join("ORIS Desktop.lnk")),
        _ => Err("Unknown launcher slot".into()),
    }
}
pub fn capture(
    next: &Binding,
    previous: Option<&Binding>,
    legacy: Option<&Fence>,
) -> Result<Plan, String> {
    let spec = Spec::for_binding(next)?;
    let bytes = encode(&spec, &next.package.join("oris-desktop.exe"))?;
    if inspect(&bytes)? != spec {
        return Err("Generated launcher does not match its primary owner".into());
    }
    let prior = previous
        .filter(|old| !old.development)
        .map(Spec::for_binding)
        .transpose()?;
    let mut links = Vec::new();
    for name in ["programs", "programs-folder", "desktop"] {
        let file = slot(name)?;
        if let Some(before) = files::read_shared_metadata(&file, 65536)? {
            let current = inspect(&before)?;
            if prior.as_ref() != Some(&current)
                && !legacy.is_some_and(|old| current.legacy_target(&old.executable))
            {
                return Err("A product-named shortcut belongs to another/customized target; it was not adopted".into());
            }
            links.push(Link {
                slot: name.into(),
                before: Some(before),
                next: bytes.clone(),
            });
        }
    }
    if !links
        .iter()
        .any(|link| matches!(link.slot.as_str(), "programs" | "programs-folder"))
    {
        links.push(Link {
            slot: "programs".into(),
            before: None,
            next: bytes,
        });
    }
    let plan = Plan {
        schema: 1,
        user_sid: next.user_sid.clone(),
        installation_id: next.installation_id.clone(),
        database_id: next.database_id.clone(),
        manifest_sha256: next.manifest_sha256.clone(),
        spec,
        links,
    };
    plan.matches(next)?;
    Ok(plan)
}
pub fn publish(plan: &Plan, next: &Binding) -> Result<(), String> {
    plan.matches(next)?;
    if plan.user_sid != windows_security::current_identity()?.user_sid {
        return Err("Launcher plan belongs to another user".into());
    }
    for link in &plan.links {
        if inspect(&link.next)? != plan.spec {
            return Err("Journaled launcher bytes changed".into());
        }
        let file = slot(&link.slot)?;
        let current = files::read_shared_metadata(&file, 65536)?;
        let is_next = current.as_deref().map(inspect).transpose()?.as_ref() == Some(&plan.spec);
        if link.change(current.as_deref(), is_next)? == Change::Replace {
            files::replace_shared_metadata(&file, &link.next, current.as_deref())?;
        }
    }
    Ok(())
}
pub fn remove(plan: &Plan, owner: &Binding) -> Result<(), String> {
    plan.matches(owner)?;
    if plan.user_sid != windows_security::current_identity()?.user_sid {
        return Err("Launcher removal belongs to another user".into());
    }
    for link in &plan.links {
        let file = slot(&link.slot)?;
        let Some(current) = files::read_shared_metadata(&file, 65536)? else {
            continue;
        };
        if inspect(&current)? != plan.spec {
            continue;
        }
        files::remove_shared_metadata(&file, &current)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires real Windows Shell COM; uses only an owned temporary folder, never desktop/Start menu"]
    fn native_launcher_stream_roundtrip_preserves_no_argument_primary_target() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let executable = std::env::current_exe().unwrap().canonicalize().unwrap();
        let spec = Spec {
            target: executable.clone(),
            arguments: String::new(),
            directory: root.clone(),
            description: "ORIS native fixture".into(),
        };
        let bytes = encode(&spec, &executable).unwrap();
        assert_eq!(inspect(&bytes).unwrap(), spec);
        let file = root.join("ORIS-fixture.lnk");
        files::replace_shared_metadata(&file, &bytes, None).unwrap();
        assert_eq!(
            files::read_shared_metadata(&file, 65536).unwrap().unwrap(),
            bytes
        );
        assert!(files::replace_shared_metadata(&file, &bytes, Some(b"changed")).is_err());
        files::remove_shared_metadata(&file, &bytes).unwrap();
        assert!(!file.exists());
    }
}
