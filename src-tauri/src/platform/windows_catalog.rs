//! Authenticode catalog membership using only the operating-system trust provider.
//! No catalog registration, certificate import, application execution or trust UI.
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs::File,
    io::{Seek, SeekFrom},
    mem::{size_of, transmute},
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    ptr,
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{FreeLibrary, HANDLE, HMODULE, HWND, INVALID_HANDLE_VALUE},
        Security::{Cryptography::CERT_STRONG_SIGN_PARA, WinTrust::*},
        System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
    },
};

type Verify = unsafe extern "system" fn(HWND, *mut GUID, *mut c_void) -> i32;
type Acquire = unsafe extern "system" fn(
    *mut isize,
    *const GUID,
    *const u16,
    *const CERT_STRONG_SIGN_PARA,
    u32,
) -> i32;
type Hash = unsafe extern "system" fn(isize, HANDLE, *mut u32, *mut u8, u32) -> i32;
type Release = unsafe extern "system" fn(isize, u32) -> i32;
type Provider = unsafe extern "system" fn(HANDLE) -> *mut CRYPT_PROVIDER_DATA;
type Signer =
    unsafe extern "system" fn(*mut CRYPT_PROVIDER_DATA, u32, i32, u32) -> *mut CRYPT_PROVIDER_SGNR;
struct Api {
    module: HMODULE,
    verify: Verify,
    acquire: Acquire,
    hash: Hash,
    release: Release,
    provider: Provider,
    signer: Signer,
}
impl Drop for Api {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.module);
        }
    }
}
impl Api {
    fn load() -> Result<Self, String> {
        unsafe {
            let module = LoadLibraryExW(
                windows_sys::core::w!("wintrust.dll"),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return Err("System trust provider unavailable".into());
            }
            macro_rules! function {
                ($name:literal,$kind:ty) => {
                    match GetProcAddress(module, concat!($name, "\0").as_ptr()) {
                        Some(value) => {
                            transmute::<unsafe extern "system" fn() -> isize, $kind>(value)
                        }
                        None => {
                            FreeLibrary(module);
                            return Err("Required system catalog API unavailable".into());
                        }
                    }
                };
            }
            Ok(Self {
                module,
                verify: function!("WinVerifyTrust", Verify),
                acquire: function!("CryptCATAdminAcquireContext2", Acquire),
                hash: function!("CryptCATAdminCalcHashFromFileHandle2", Hash),
                release: function!("CryptCATAdminReleaseContext", Release),
                provider: function!("WTHelperProvDataFromStateData", Provider),
                signer: function!("WTHelperGetProvSignerFromChain", Signer),
            })
        }
    }
}
struct Context<'a> {
    api: &'a Api,
    handle: isize,
}
impl Drop for Context<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.api.release)(self.handle, 0);
        }
    }
}
struct State<'a> {
    api: &'a Api,
    data: WINTRUST_DATA,
}
impl Drop for State<'_> {
    fn drop(&mut self) {
        self.data.dwStateAction = WTD_STATEACTION_CLOSE;
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        unsafe {
            (self.api.verify)(
                INVALID_HANDLE_VALUE,
                &mut action,
                (&mut self.data as *mut WINTRUST_DATA).cast(),
            );
        }
    }
}
fn wide(path: &Path) -> Result<Vec<u16>, String> {
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) || value.len() > 32760 {
        return Err("Invalid catalog member path".into());
    }
    value.push(0);
    Ok(value)
}

pub fn member(catalog: &Path, path: &Path, file: &File) -> Result<String, String> {
    let api = Api::load()?;
    let mut handle = 0;
    if unsafe {
        (api.acquire)(
            &mut handle,
            ptr::null(),
            windows_sys::core::w!("SHA256"),
            ptr::null(),
            0,
        )
    } == 0
    {
        return Err("SHA-256 catalog context unavailable".into());
    }
    let context = Context { api: &api, handle };
    let mut reader = file;
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|_| "Cannot rewind catalog member")?;
    let mut length = 0;
    unsafe {
        (api.hash)(
            context.handle,
            file.as_raw_handle().cast(),
            &mut length,
            ptr::null_mut(),
            0,
        );
    }
    if length != 32 {
        return Err("Catalog member must use a SHA-256 hash".into());
    }
    let mut hash = vec![0; 32];
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|_| "Cannot rewind catalog member")?;
    if unsafe {
        (api.hash)(
            context.handle,
            file.as_raw_handle().cast(),
            &mut length,
            hash.as_mut_ptr(),
            0,
        )
    } == 0
        || length != 32
    {
        return Err("Cannot hash catalog member".into());
    }
    let (catalog, path) = (wide(catalog)?, wide(path)?);
    let tag: Vec<u16> = hex::encode_upper(&hash)
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut info = WINTRUST_CATALOG_INFO {
        cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
        pcwszCatalogFilePath: catalog.as_ptr(),
        pcwszMemberTag: tag.as_ptr(),
        pcwszMemberFilePath: path.as_ptr(),
        hMemberFile: file.as_raw_handle().cast(),
        pbCalculatedFileHash: hash.as_mut_ptr(),
        cbCalculatedFileHash: 32,
        hCatAdmin: context.handle,
        ..Default::default()
    };
    let mut state = State {
        api: &api,
        data: WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            dwUnionChoice: WTD_CHOICE_CATALOG,
            Anonymous: WINTRUST_DATA_0 {
                pCatalog: &mut info,
            },
            dwStateAction: WTD_STATEACTION_VERIFY,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL
                | WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT
                | WTD_DISABLE_MD2_MD4,
            ..Default::default()
        },
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // WinVerifyTrust returns LONG: only exactly zero proves trust. Never use the
    // HRESULT success predicate or accept warnings/unknown revocation as success.
    if unsafe {
        (api.verify)(
            INVALID_HANDLE_VALUE,
            &mut action,
            (&mut state.data as *mut WINTRUST_DATA).cast(),
        )
    } != 0
    {
        return Err("Catalog trust/member verification failed; refresh Windows trust/revocation caches and inspect the signed package".into());
    }
    signing_certificate(&api, &state)
}
fn signing_certificate(api: &Api, state: &State<'_>) -> Result<String, String> {
    let provider = unsafe { (api.provider)(state.data.hWVTStateData) };
    if provider.is_null() {
        return Err("Verified catalog signer data unavailable".into());
    }
    let signer = unsafe { (api.signer)(provider, 0, 0, 0) };
    if signer.is_null() {
        return Err("Verified catalog signer unavailable".into());
    }
    let signer = unsafe { &*signer };
    if signer.csCertChain == 0 || signer.csCertChain > 1024 || signer.pasCertChain.is_null() {
        return Err("Invalid catalog signer chain".into());
    }
    let cert = unsafe { (*signer.pasCertChain).pCert };
    if cert.is_null() {
        return Err("Catalog signing certificate unavailable".into());
    }
    let cert = unsafe { &*cert };
    if cert.pbCertEncoded.is_null() || cert.cbCertEncoded == 0 || cert.cbCertEncoded > 1024 * 1024 {
        return Err("Invalid catalog signing certificate".into());
    }
    Ok(format!(
        "{:x}",
        Sha256::digest(unsafe {
            std::slice::from_raw_parts(cert.pbCertEncoded, cert.cbCertEncoded as usize)
        })
    ))
}

pub fn signature(path: &Path, file: &File) -> Result<String, String> {
    let api = Api::load()?;
    let path = wide(path)?;
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        hFile: file.as_raw_handle().cast(),
        ..Default::default()
    };
    let mut state = State {
        api: &api,
        data: WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
            dwStateAction: WTD_STATEACTION_VERIFY,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL
                | WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT
                | WTD_DISABLE_MD2_MD4,
            ..Default::default()
        },
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    if unsafe {
        (api.verify)(
            INVALID_HANDLE_VALUE,
            &mut action,
            (&mut state.data as *mut WINTRUST_DATA).cast(),
        )
    } != 0
    {
        return Err("Embedded executable/package signature is not trusted".into());
    }
    signing_certificate(&api, &state)
}
