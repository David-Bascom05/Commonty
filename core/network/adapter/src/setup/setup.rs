//! Set up once, by an administrator's word: the program and its driver put in
//! a folder only administrators change, and a service Windows starts when the
//! person it was set up for asks. Taken away, nothing of it stays.
use commonty_adapter::ask::Service;
use commonty_adapter::pipe::{wide, Rights};
use commonty_adapter::place::{anothers, folder, is_the_driver, kept, whose, DLL, PROGRAM, SERVICE};
use commonty_adapter::{is_person, service_rights};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Security::DACL_SECURITY_INFORMATION;
use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_LOCAL_MACHINE, REG_SZ};
use windows::Win32::System::Services::*;

const LICENCE: &str = "wintun-LICENSE.txt";
// in this program, which an administrator said yes to (build.rs)
static THE_SERVICE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/commonty-network-adapter.exe"));
static THE_LICENCE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wintun-LICENSE.txt"));

fn said(e: windows::core::Error) -> String {
    e.message()
}

fn keep(who: &str) -> Result<(), String> {
    let (key, v) = (kept(), wide(who));
    // SAFETY: strings that end in 0, and the length in bytes
    let r = unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), w!("Person"), REG_SZ.0, Some(v.as_ptr() as *const _), (v.len() * 2) as u32) };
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

fn allow(s: &Service, who: &str) -> Result<(), String> {
    let r = Rights::of(&service_rights(who)).map_err(|e| e.to_string())?;
    // SAFETY: a descriptor that outlives the call
    unsafe { SetServiceObjectSecurity(s.0, DACL_SECURITY_INFORMATION, r.0) }.map_err(said)
}

pub fn install(who: &str) -> Result<(), String> {
    if !is_person(who) {
        return Err("that is no person's account".into());
    }
    if anothers(who).map_err(|e| e.to_string())? {
        return Err("another person of this computer has it".into());
    }
    if THE_SERVICE.is_empty() {
        return Err("built without its service (build.rs)".into());
    }
    // read once: what is checked is what is written
    let beside = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(DLL);
    let driver = std::fs::read(beside).map_err(|e| format!("{DLL}: {e}"))?;
    if !is_the_driver(&driver) {
        return Err(format!("{DLL} is not the one it should be"));
    }
    let m = manager()?;
    let had = service(&m);
    if let Some(s) = &had {
        end(s)?;
    }
    let to = folder()?;
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    for (name, b) in [(PROGRAM, THE_SERVICE), (DLL, &driver), (LICENCE, THE_LICENCE)] {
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
    keep(who)?;
    allow(&s, who)
}

/// For the person it is for, or whoever that is
pub fn remove(who: Option<&str>) -> Result<(), String> {
    let m = manager()?;
    let there = service(&m);
    if there.is_some() && who.is_some() && whose().map_err(|e| e.to_string())?.as_deref() != who {
        return Ok(()); // somebody else's
    }
    if let Some(s) = there {
        end(&s)?;
        // SAFETY: an open service
        unsafe { DeleteService(s.0) }.map_err(said)?;
    }
    let at = folder()?;
    // the rule for names and the driver, by the program that put them there:
    // in this folder it is the one set up
    if at.join(PROGRAM).exists() {
        let _ = std::process::Command::new(at.join(PROGRAM)).arg("clean").status();
    }
    for name in [PROGRAM, LICENCE, "log.txt", DLL] {
        let _ = std::fs::remove_file(at.join(name));
    }
    let _ = std::fs::remove_dir(&at);
    Ok(())
}
