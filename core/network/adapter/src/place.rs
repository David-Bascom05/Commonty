//! Where the service lies on this computer, its driver, and whose it is
use crate::is_person;
use crate::pipe::{os, wide};
use sha2::{Digest, Sha256};
use std::io;
use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, RRF_RT_REG_SZ};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

pub const SERVICE: &str = "CommontyNetwork";
pub const PROGRAM: &str = "commonty-network-adapter.exe";
pub const DLL: &str = "wintun.dll";
/// wintun.dll of 0.14.1 for x86_64, as it lies in the zip that
/// `core/network/adapter/wintun.sh` fetches
pub const DLL_SHA256: &str = "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce";

pub fn is_the_driver(b: &[u8]) -> bool {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect::<String>() == DLL_SHA256
}

/// By Windows' own word: a variable of the environment is the person's to set
pub fn folder() -> Result<PathBuf, String> {
    // SAFETY: the text is copied, then freed
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).map_err(|e| e.message())?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(PathBuf::from(s.map_err(|e| e.to_string())?).join("Commonty Network"))
    }
}

/// The service's own key: everybody reads it, administrators write it
pub fn kept() -> Vec<u16> {
    wide(format!(r"SYSTEM\CurrentControlSet\Services\{SERVICE}\Parameters"))
}

/// The one person it was set up for
pub fn whose() -> io::Result<Option<String>> {
    let (key, mut b) = (kept(), vec![0u16; 256]);
    let mut n = (b.len() * 2) as u32;
    // SAFETY: room for as many bytes as said
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), w!("Person"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)) };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    r.ok().map_err(os)?;
    let text = String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]);
    Ok(Some(text).filter(|p| is_person(p)))
}

/// Whether somebody else of this computer has it. One whose account was taken
/// off the computer has not: Windows keeps the list, administrators write it
pub fn anothers(who: &str) -> io::Result<bool> {
    let Some(p) = whose()?.filter(|p| p != who) else { return Ok(false) };
    let at = wide(format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{p}"));
    let mut k = HKEY::default();
    // SAFETY: a string that ends in 0, and room for the key, closed once
    unsafe {
        let r = RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(at.as_ptr()), None, KEY_QUERY_VALUE, &mut k);
        if r == ERROR_SUCCESS {
            let _ = RegCloseKey(k);
        }
        Ok(r != ERROR_FILE_NOT_FOUND)
    }
}
