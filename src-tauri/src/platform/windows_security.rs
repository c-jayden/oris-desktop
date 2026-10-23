//! Windows token identity and owned native security descriptors.
use std::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree, HANDLE},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, TokenGroups, TokenSessionId, TokenUser, SECURITY_ATTRIBUTES,
        TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER,
    },
    System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    },
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub user_sid: String,
    pub logon_sid: String,
    pub session: u32,
}
fn token_data(token: HANDLE, kind: TOKEN_INFORMATION_CLASS) -> Result<Vec<usize>, String> {
    let mut length = 0;
    unsafe {
        GetTokenInformation(token, kind, ptr::null_mut(), 0, &mut length);
    }
    if length == 0 || length > 65536 {
        return Err("Cannot inspect pipe identity token".into());
    }
    let mut buffer = vec![0usize; (length as usize + size_of::<usize>() - 1) / size_of::<usize>()];
    if unsafe { GetTokenInformation(token, kind, buffer.as_mut_ptr().cast(), length, &mut length) }
        == 0
    {
        return Err("Cannot read pipe identity token".into());
    }
    Ok(buffer)
}
unsafe fn sid_string(sid: *mut c_void) -> Result<String, String> {
    let mut value = ptr::null_mut();
    if ConvertSidToStringSidW(sid, &mut value) == 0 || value.is_null() {
        return Err("Cannot encode pipe owner identity".into());
    }
    let mut length = 0;
    while length < 2048 && *value.add(length) != 0 {
        length += 1;
    }
    let result = if length == 2048 {
        Err("Pipe identity exceeds its bound".into())
    } else {
        String::from_utf16(std::slice::from_raw_parts(value, length))
            .map_err(|_| "Invalid pipe identity".into())
    };
    LocalFree(value.cast());
    result
}
fn process_identity(process: HANDLE) -> Result<Identity, String> {
    let mut token = ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err("Cannot inspect pipe peer token".into());
    }
    let token = Handle(token);
    let user = token_data(token.0, TokenUser)?;
    if user.len() * size_of::<usize>() < size_of::<TOKEN_USER>() {
        return Err("Truncated pipe identity".into());
    }
    let user = unsafe { &*user.as_ptr().cast::<TOKEN_USER>() };
    let user_sid = unsafe { sid_string(user.User.Sid) }?;
    let groups = token_data(token.0, TokenGroups)?;
    if groups.len() * size_of::<usize>() < size_of::<TOKEN_GROUPS>() {
        return Err("Truncated pipe groups".into());
    }
    let capacity = groups.len() * size_of::<usize>();
    let groups = unsafe { &*groups.as_ptr().cast::<TOKEN_GROUPS>() };
    if groups.GroupCount > 4096
        || offset_of!(TOKEN_GROUPS, Groups)
            + (groups.GroupCount as usize)
                * size_of::<windows_sys::Win32::Security::SID_AND_ATTRIBUTES>()
            > capacity
    {
        return Err("Pipe peer groups exceed their bound".into());
    }
    let mut logon_sid = None;
    for index in 0..groups.GroupCount as usize {
        let group = unsafe { &*groups.Groups.as_ptr().add(index) };
        if group.Attributes & 0xC0000000 == 0xC0000000 {
            logon_sid = Some(unsafe { sid_string(group.Sid) }?);
            break;
        }
    }
    let session = token_data(token.0, TokenSessionId)?;
    let session = unsafe { *session.as_ptr().cast::<u32>() };
    if session == 0 {
        return Err("ORIS requires an interactive user session".into());
    }
    Ok(Identity {
        user_sid,
        logon_sid: logon_sid.ok_or("Interactive logon identity unavailable")?,
        session,
    })
}
pub fn current_identity() -> Result<Identity, String> {
    process_identity(unsafe { GetCurrentProcess() })
}
pub fn peer_identity(pid: u32) -> Result<Identity, String> {
    if pid == 0 {
        return Err("Pipe peer process unavailable".into());
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err("Cannot inspect pipe peer process".into());
    }
    let process = Handle(process);
    process_identity(process.0)
}
pub struct Descriptor(*mut c_void);
impl Descriptor {
    pub fn new(sddl: &str) -> Result<Self, String> {
        let wide: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
        let mut descriptor = ptr::null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err("Cannot create private security descriptor".into());
        }
        Ok(Self(descriptor))
    }
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
    pub fn pointer(&self) -> *mut c_void {
        self.0
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
