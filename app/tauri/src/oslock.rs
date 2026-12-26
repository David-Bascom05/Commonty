//! The computer locking locks the app (docs/design/accounts.md, Signing in).
//! Linux: logind's session Lock signal, its LockedHint (what GNOME and KDE
//! set), and the computer going to sleep. Windows: the session's lock
//! notification (WTSRegisterSessionNotification) and suspend. Mac: the
//! screen-locked distributed notification and the workspace going to sleep.
//! Phones lock the app when it leaves the screen (lib.rs)
#[allow(unused_imports)]
use crate::services::prelude::*;
use std::sync::Arc;

/// Locks, once the window has had its moment to save (leaving.rs): it waits,
/// so never on the main thread, which the window answers on
pub type OnLock = Arc<dyn Fn() + Send + Sync>;

#[cfg(target_os = "linux")]
pub fn watch(on_lock: OnLock) {
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::OwnedObjectPath;

    const LOGIN1: &str = "org.freedesktop.login1";
    let Ok(conn) = Connection::system() else {
        eprintln!("no system bus: the app will not lock with the computer");
        return;
    };
    let session: Option<OwnedObjectPath> = (|| {
        let manager = Proxy::new(&conn, LOGIN1, "/org/freedesktop/login1", "org.freedesktop.login1.Manager").ok()?;
        manager.call("GetSessionByPID", &(std::process::id())).ok().or_else(|| {
            // a process outside any session (started by the user's systemd)
            let user = Proxy::new(&conn, LOGIN1, "/org/freedesktop/login1/user/self", "org.freedesktop.login1.User").ok()?;
            let (_, path): (String, OwnedObjectPath) = user.get_property("Display").ok()?;
            Some(path)
        })
    })();

    let spawn = |name: &'static str, f: Box<dyn FnOnce() -> zbus::Result<()> + Send>| {
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if let Err(e) = f() {
                    eprintln!("{name}: {e}");
                }
            })
            .ok();
    };

    if let Some(path) = session {
        let (c, l, p) = (conn.clone(), on_lock.clone(), path.clone());
        spawn("lock-signal", Box::new(move || {
            let s = Proxy::new(&c, LOGIN1, p.as_str(), "org.freedesktop.login1.Session")?;
            for _ in s.receive_signal("Lock")? {
                l();
            }
            Ok(())
        }));
        let (c, l) = (conn.clone(), on_lock.clone());
        spawn("lock-hint", Box::new(move || {
            let s = Proxy::new(&c, LOGIN1, path.as_str(), "org.freedesktop.login1.Session")?;
            for change in s.receive_property_changed::<bool>("LockedHint") {
                if change.get().unwrap_or(false) {
                    l();
                }
            }
            Ok(())
        }));
    } else {
        eprintln!("no login session found: the app locks when idle and on close only");
    }
    let l = on_lock;
    spawn("sleep", Box::new(move || {
        let m = Proxy::new(&conn, LOGIN1, "/org/freedesktop/login1", "org.freedesktop.login1.Manager")?;
        // the computer waits for this before it sleeps (logind's "delay",
        // 5 s at most), so it sleeps locked
        let hold = || {
            m.call::<_, _, zbus::zvariant::OwnedFd>("Inhibit", &("sleep", "Commonty", "Locks before the computer sleeps", "delay"))
                .map_err(|e| eprintln!("the computer does not wait for the lock when it sleeps: {e}"))
                .ok()
        };
        let signals = m.receive_signal("PrepareForSleep")?;
        let mut held = hold();
        for msg in signals {
            if msg.body().deserialize::<bool>().unwrap_or(false) {
                l();
                held = None;
            } else if held.is_none() {
                held = hold();
            }
        }
        Ok(())
    }));
}

// a hidden window of its own thread: WTS session changes come to it, and
// as a top-level window it also hears the computer suspending
#[cfg(windows)]
pub fn watch(on_lock: OnLock) {
    std::thread::Builder::new()
        .name("lock-watch".into())
        .spawn(move || {
            if let Err(e) = windows_watch(on_lock) {
                eprintln!("the app will not lock with the computer: {e}");
            }
        })
        .ok();
}

#[cfg(windows)]
static WINDOWS_ON_LOCK: std::sync::OnceLock<OnLock> = std::sync::OnceLock::new();

#[cfg(windows)]
pub fn windows_locking(msg: u32, wparam: usize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        PBT_APMSUSPEND, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK,
    };
    match msg {
        WM_WTSSESSION_CHANGE => wparam as u32 == WTS_SESSION_LOCK,
        WM_POWERBROADCAST => wparam as u32 == PBT_APMSUSPEND,
        _ => false,
    }
}

#[cfg(windows)]
fn windows_watch(on_lock: OnLock) -> windows::core::Result<()> {
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::RemoteDesktop::{
        WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, MSG,
        WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
    };

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if windows_locking(msg, wp.0) {
            if let Some(f) = WINDOWS_ON_LOCK.get() {
                f();
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    let _ = WINDOWS_ON_LOCK.set(on_lock);
    let class_name = w!("CommontyLockWatch");
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)?;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

// Called from the app's setup, on the main thread: the observers run on the
// main queue and are kept for the app's life
#[cfg(target_os = "macos")]
pub fn watch(on_lock: OnLock) {
    use block2::RcBlock;
    use objc2_app_kit::{NSWorkspace, NSWorkspaceWillSleepNotification};
    use objc2_foundation::{
        NSDistributedNotificationCenter, NSNotification, NSOperationQueue, NSString,
    };
    use std::ptr::NonNull;

    let queue = NSOperationQueue::mainQueue();
    let l = on_lock.clone();
    let locked = RcBlock::new(move |_: NonNull<NSNotification>| {
        let l = l.clone();
        std::thread::spawn(move || l());
    });
    let center = NSDistributedNotificationCenter::defaultCenter();
    let name = NSString::from_str(MAC_SCREEN_LOCKED);
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(&name), None, Some(&queue), &locked)
    };
    std::mem::forget(token);

    // the Mac sleeps once this returns: the lock is waited for, and the main
    // thread's events go on meanwhile, as the window saves through them
    let sleeping = RcBlock::new(move |_: NonNull<NSNotification>| {
        let l = on_lock.clone();
        let locking = std::thread::spawn(move || l());
        while !locking.is_finished() {
            unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, 0) };
        }
    });
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    let token = unsafe {
        workspace.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceWillSleepNotification),
            None,
            Some(&queue),
            &sleeping,
        )
    };
    std::mem::forget(token);
}

#[cfg(target_os = "macos")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const std::ffi::c_void;
    fn CFRunLoopRunInMode(mode: *const std::ffi::c_void, seconds: f64, one_source: u8) -> i32;
}

#[cfg(target_os = "macos")]
pub const MAC_SCREEN_LOCKED: &str = "com.apple.screenIsLocked";

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub fn watch(_on_lock: OnLock) {}

#[cfg(all(test, windows))]
mod tests {
    use super::windows_locking;
    use windows::Win32::UI::WindowsAndMessaging::{
        PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE,
        WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };

    #[test]
    fn the_session_locking_and_suspend_lock_the_app() {
        assert!(windows_locking(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize));
        assert!(windows_locking(WM_POWERBROADCAST, PBT_APMSUSPEND as usize));
        assert!(!windows_locking(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize));
        assert!(!windows_locking(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize));
        assert!(!windows_locking(0, WTS_SESSION_LOCK as usize));
    }
}
