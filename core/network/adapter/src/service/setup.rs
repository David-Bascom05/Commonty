//! Set up once, by an administrator's word: the program and its driver copied
//! to a folder only administrators change, and a service Windows starts when
//! one of its people asks. Taken away, nothing of it stays.
use super::{names, wintun};
use commonty_adapter::ask::{Service, PROGRAM, SERVICE};
use commonty_adapter::pipe::{wide, Rights};
use commonty_adapter::{is_person, service_rights};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Security::DACL_SECURITY_INFORMATION;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ};
use windows::Win32::System::Services::*;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

const LICENCE: &str = "wintun-LICENSE.txt";

fn said(e: windows::core::Error) -> String {
    e.message()
}

/// By Windows' own word: a variable of the environment is the person's to set
pub fn folder() -> Result<PathBuf, String> {
    // SAFETY: the text is copied, then freed
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).map_err(said)?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(PathBuf::from(s.map_err(|e| e.to_string())?).join("Commonty Network"))
    }
}

fn kept() -> Vec<u16> {
    wide(format!(r"SYSTEM\CurrentControlSet\Services\{SERVICE}\Parameters"))
}

/// Whom it was set up for
pub fn people() -> Result<Vec<String>, String> {
    let (key, mut b) = (kept(), vec![0u16; 8192]);
    let mut n = (b.len() * 2) as u32;
    // SAFETY: room for as many bytes as said
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), w!("People"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)) };
    if r != ERROR_SUCCESS {
        return Err("it is set up for nobody".into());
    }
    let text = String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]);
    Ok(text.split(';').filter(|p| is_person(p)).map(String::from).collect())
}

fn keep(people: &[String]) -> Result<(), String> {
    let (key, v) = (kept(), wide(people.join(";")));
    // SAFETY: strings that end in 0, and the length in bytes
    let r = unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), w!("People"), REG_SZ.0, Some(v.as_ptr() as *const _), (v.len() * 2) as u32) };
    r.ok().map_err(said)
}

fn manager() -> Result<Service, String> {
    // SAFETY: no strings; the handle is closed by its owner
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }.map(Service).map_err(said)
}

fn service(m: &Service) -> Option<Service> {
    // SAFETY: a string that ends in 0
    unsafe { OpenServiceW(m.0, PCWSTR(wide(SERVICE).as_ptr()), SERVICE_ALL_ACCESS) }.map(Service).ok()
}

// ended, and its files free
fn end(s: &Service) -> Result<(), String> {
    let mut now = SERVICE_STATUS::default();
    // SAFETY: an open service, and room for its state
    unsafe {
        let _ = ControlService(s.0, SERVICE_CONTROL_STOP, &mut now);
        let began = Instant::now();
        while QueryServiceStatus(s.0, &mut now).is_ok() && now.dwCurrentState != SERVICE_STOPPED {
            if began.elapsed() > Duration::from_secs(20) {
                return Err("the network service does not stop".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

fn allow(s: &Service, people: &[String]) -> Result<(), String> {
    let r = Rights::of(&service_rights(people)).map_err(|e| e.to_string())?;
    // SAFETY: a descriptor that outlives the call
    unsafe { SetServiceObjectSecurity(s.0, DACL_SECURITY_INFORMATION, r.0) }.map_err(said)
}

pub fn install(who: &str) -> Result<(), String> {
    if !is_person(who) {
        return Err("that is no person's account".into());
    }
    let from = std::env::current_exe().map_err(|e| e.to_string())?;
    // each file read once: what is checked is what is written
    let program = std::fs::read(&from).map_err(|e| e.to_string())?;
    let driver = std::fs::read(from.with_file_name(wintun::DLL)).map_err(|e| format!("wintun.dll: {e}"))?;
    if !wintun::is_the_one(&driver) {
        return Err("wintun.dll is not the one it should be".into());
    }
    let licence = std::fs::read(from.with_file_name(LICENCE)).map_err(|e| format!("{LICENCE}: {e}"))?;
    let m = manager()?;
    let had = service(&m);
    let mut all = vec![];
    if let Some(s) = &had {
        end(s)?;
        all = people().unwrap_or_default();
    }
    if !all.iter().any(|p| p == who) {
        all.push(who.into());
    }
    let to = folder()?;
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    for (name, b) in [(PROGRAM, &program), (wintun::DLL, &driver), (LICENCE, &licence)] {
        // an earlier one's last breath may still hold the file
        let mut tries = 0;
        while let Err(e) = std::fs::write(to.join(name), b) {
            tries += 1;
            if tries > 50 {
                return Err(format!("{name}: {e}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let s = match had {
        Some(s) => s,
        None => {
            // in quotes: the folder has a space, and Windows would else try
            // "C:\Program.exe" first
            let run = wide(format!("\"{}\" service", to.join(PROGRAM).display()));
            // SAFETY: strings that end in 0
            unsafe {
                CreateServiceW(
                    m.0,
                    PCWSTR(wide(SERVICE).as_ptr()),
                    w!("Commonty Network"),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_DEMAND_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(run.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                )
            }
            .map(Service)
            .map_err(said)?
        }
    };
    let mut about = wide("Your private networks for every program on this computer.");
    let d = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(about.as_mut_ptr()) };
    // SAFETY: the text outlives the call
    let _ = unsafe { ChangeServiceConfig2W(s.0, SERVICE_CONFIG_DESCRIPTION, Some(&d as *const _ as *const _)) };
    keep(&all)?;
    allow(&s, &all)
}

/// For one person, or for everybody
pub fn remove(who: Option<&str>) -> Result<(), String> {
    let m = manager()?;
    if let Some(s) = service(&m) {
        let left: Vec<String> = who.map_or(vec![], |w| people().unwrap_or_default().into_iter().filter(|p| p != w).collect());
        end(&s)?;
        if !left.is_empty() {
            keep(&left)?;
            return allow(&s, &left);
        }
        // SAFETY: an open service
        unsafe { DeleteService(s.0) }.map_err(said)?;
    }
    names::set(&[]);
    let at = folder()?;
    if at.join(wintun::DLL).exists() {
        wintun::delete_driver();
    }
    // the driver's file is held by this very program while it runs
    for name in [PROGRAM, LICENCE, "log.txt", wintun::DLL] {
        let _ = std::fs::remove_file(at.join(name));
    }
    let _ = std::fs::remove_dir(&at);
    Ok(())
}
