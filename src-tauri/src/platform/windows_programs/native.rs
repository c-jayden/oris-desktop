// Apply current-user uninstall registry changes through validated native transactions.
use super::{allowed, for_binding, legacy_owner, Plan, Values, KEY};
use crate::platform::{windows_binding::Binding, windows_legacy::Fence, windows_security};
use std::ptr;
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE,
        INVALID_HANDLE_VALUE,
    },
    Storage::FileSystem::{CommitTransaction, CreateTransaction},
    System::Registry::*,
};
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
struct Transaction(HANDLE);
impl Drop for Transaction {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
fn root() -> Result<Key, String> {
    let mut root = ptr::null_mut();
    if unsafe { RegOpenCurrentUser(KEY_ALL_ACCESS, &mut root) } != 0 {
        return Err("Current-user uninstall registry unavailable".into());
    }
    Ok(Key(root))
}
fn transaction() -> Result<Transaction, String> {
    let value =
        unsafe { CreateTransaction(ptr::null_mut(), ptr::null_mut(), 0, 0, 0, 5000, ptr::null()) };
    if value == INVALID_HANDLE_VALUE || value.is_null() {
        return Err("Registry transaction unavailable; no uninstall entry changed".into());
    }
    Ok(Transaction(value))
}
fn open(
    root: &Key,
    transaction: Option<&Transaction>,
    create: bool,
) -> Result<Option<Key>, String> {
    let mut key = ptr::null_mut();
    let name = wide(KEY);
    let access = KEY_ALL_ACCESS | KEY_WOW64_64KEY;
    let status = unsafe {
        match (transaction, create) {
            (Some(tx), true) => RegCreateKeyTransactedW(
                root.0,
                name.as_ptr(),
                0,
                ptr::null(),
                REG_OPTION_NON_VOLATILE,
                access,
                ptr::null(),
                &mut key,
                ptr::null_mut(),
                tx.0,
                ptr::null(),
            ),
            (Some(tx), false) => RegOpenKeyTransactedW(
                root.0,
                name.as_ptr(),
                0,
                access,
                &mut key,
                tx.0,
                ptr::null(),
            ),
            (None, false) => RegOpenKeyExW(
                root.0,
                name.as_ptr(),
                0,
                KEY_READ | KEY_WOW64_64KEY,
                &mut key,
            ),
            _ => return Err("Nontransactional uninstall entry creation is forbidden".into()),
        }
    };
    match status {
        ERROR_SUCCESS => Ok(Some(Key(key))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        _ => Err("Uninstall entry lookup failed; absence is unconfirmed".into()),
    }
}
fn read(key: Option<&Key>) -> Result<Option<Values>, String> {
    let Some(key) = key else {
        return Ok(None);
    };
    let mut child = vec![0u16; 256];
    let mut child_size = 256;
    if unsafe {
        RegEnumKeyExW(
            key.0,
            0,
            child.as_mut_ptr(),
            &mut child_size,
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    } != ERROR_NO_MORE_ITEMS
    {
        return Err(
            "Uninstall entry has unexpected subkeys; no recursive registry sweep allowed".into(),
        );
    }
    let mut result = Values::new();
    let mut total = 0usize;
    for index in 0..=32 {
        let mut name = vec![0u16; 256];
        let mut name_size = 256;
        let mut kind = 0;
        let mut bytes = vec![0u8; 32768];
        let mut size = 32768;
        let status = unsafe {
            RegEnumValueW(
                key.0,
                index,
                name.as_mut_ptr(),
                &mut name_size,
                ptr::null(),
                &mut kind,
                bytes.as_mut_ptr(),
                &mut size,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            return Ok(Some(result));
        }
        if status != 0 || index == 32 || name_size > 256 || size > 32768 {
            return Err("Uninstall metadata exceeded bounds or changed during lookup".into());
        }
        let name = String::from_utf16(&name[..name_size as usize])
            .map_err(|_| "Invalid uninstall registry name")?;
        if !allowed(&name) {
            return Err("Unknown uninstall metadata was not captured/adopted".into());
        }
        bytes.truncate(size as usize);
        total += bytes.len();
        if total > 128 * 1024 {
            return Err("Uninstall metadata exceeded total bound".into());
        }
        result.insert(
            name,
            crate::platform::windows_startup::RunValue { kind, bytes },
        );
    }
    Err("Uninstall metadata enumeration incomplete".into())
}
pub fn capture(
    next: &Binding,
    previous: Option<&Binding>,
    legacy: Option<&Fence>,
) -> Result<Plan, String> {
    let next_values = for_binding(next)?;
    let root = root()?;
    let before = read(open(&root, None, false)?.as_ref())?;
    if let Some(before) = &before {
        let prior = previous
            .filter(|old| !old.development)
            .map(for_binding)
            .transpose()?;
        if prior.as_ref() != Some(before) {
            let legacy = legacy.ok_or("Existing uninstall entry has no selected old owner")?;
            if Some(legacy.signer()?) != next.signer_sha256 {
                return Err("Legacy uninstall owner signer changed".into());
            }
            legacy_owner(before, &legacy.executable)?;
        }
    }
    let plan = Plan {
        schema: 1,
        user_sid: next.user_sid.clone(),
        before,
        next: next_values,
    };
    plan.matches(next)?;
    Ok(plan)
}
pub fn publish(plan: &Plan, owner: &Binding) -> Result<(), String> {
    plan.matches(owner)?;
    if plan.user_sid != windows_security::current_identity()?.user_sid {
        return Err("Uninstall plan belongs to another user".into());
    }
    let root = root()?;
    let tx = transaction()?;
    let mut key = open(&root, Some(&tx), false)?;
    let current = read(key.as_ref())?;
    if !plan.replace(current.as_ref())? {
        return Ok(());
    }
    if key.is_none() {
        key = open(&root, Some(&tx), true)?;
    }
    let key = key.ok_or("Uninstall key unavailable")?;
    if let Some(current) = current {
        for name in current.keys() {
            if unsafe { RegDeleteValueW(key.0, wide(name).as_ptr()) } != 0 {
                return Err("Uninstall metadata removal failed; transaction uncommitted".into());
            }
        }
    }
    for (name, value) in &plan.next {
        if unsafe {
            RegSetValueExW(
                key.0,
                wide(name).as_ptr(),
                0,
                value.kind,
                value.bytes.as_ptr(),
                value.bytes.len() as u32,
            )
        } != 0
        {
            return Err("Uninstall metadata publication failed; transaction uncommitted".into());
        }
    }
    if unsafe { CommitTransaction(tx.0) } == 0 {
        return Err(
            "Uninstall registration transaction conflicted; reconcile before activation".into(),
        );
    }
    Ok(())
}
pub fn remove(owner: &Binding) -> Result<(), String> {
    let expected = for_binding(owner)?;
    if owner.user_sid != windows_security::current_identity()?.user_sid {
        return Err("Uninstall entry belongs to another user".into());
    }
    let root = root()?;
    let tx = transaction()?;
    let key = open(&root, Some(&tx), false)?;
    let Some(current) = read(key.as_ref())? else {
        return Ok(());
    };
    if current != expected {
        return Err("Another uninstall registration appeared; it was not removed".into());
    }
    drop(key);
    if unsafe {
        RegDeleteKeyTransactedW(
            root.0,
            wide(KEY).as_ptr(),
            KEY_WOW64_64KEY,
            0,
            tx.0,
            ptr::null(),
        )
    } != 0
    {
        return Err("Exact uninstall key removal failed; transaction uncommitted".into());
    }
    if unsafe { CommitTransaction(tx.0) } == 0 {
        return Err("Uninstall entry removal conflicted; reconcile actual state".into());
    }
    Ok(())
}
