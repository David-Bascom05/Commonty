//! The computer locking locks the app (docs/design/accounts.md, Signing in).
//! Linux: logind's session Lock signal, its LockedHint (what GNOME and KDE
//! set), and the computer going to sleep. Windows: the session's lock
//! notification (WTSRegisterSessionNotification) and suspend. Mac: the
//! screen-locked distributed notification and the power manager's sleep.
//! `on_lock` returns once the app is locked, and the computer sleeps after it:
//! Linux waits for a delay inhibitor to be let go (logind's InhibitDelayMaxSec
//! at most, 5 s unless set), the Mac for an answer (30 s at most), Windows for
//! the message to be handled (about 2 s).
//! Phones lock the app when it leaves the screen (lib.rs)
#[allow(unused_imports)]
use crate::services::prelude::*;
use std::sync::Arc;

pub type OnLock = Arc<dyn Fn() + Send + Sync>;
/// Told once the computer's lock is watched: from then on it locks the app
pub type OnWatched = Box<dyn FnOnce() + Send>;

#[cfg(target_os = "linux")]
pub fn watch(on_lock: OnLock, watched: OnWatched) {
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
        watched();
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
        let signals = m.receive_signal("PrepareForSleep")?;
        let hold = || {
            m.call::<_, _, zbus::zvariant::OwnedFd>("Inhibit", &("sleep", "Commonty", "Locks first", "delay"))
                .inspect_err(|e| eprintln!("sleep will not wait for the app to lock: {e}"))
                .ok()
        };
        let mut held = hold();
        for msg in signals {
            match msg.body().deserialize::<bool>() {
                Ok(true) => {
                    l();
                    // locked: the computer may sleep
                    drop(held.take());
                }
                Ok(false) if held.is_none() => held = hold(),
                _ => {}
            }
        }
        Ok(())
    }));
}

// a hidden window of its own thread: WTS session changes come to it, and
// as a top-level window it also hears the computer suspending
#[cfg(windows)]
pub fn watch(on_lock: OnLock, watched: OnWatched) {
    std::thread::Builder::new()
        .name("lock-watch".into())
        .spawn(move || {
            if let Err(e) = windows_watch(on_lock, watched) {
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
fn windows_watch(on_lock: OnLock, watched: OnWatched) -> windows::core::Result<()> {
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
        watched();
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
pub fn watch(on_lock: OnLock, watched: OnWatched) {
    use block2::RcBlock;
    use objc2_app_kit::{NSWorkspace, NSWorkspaceWillSleepNotification};
    use objc2_foundation::{
        NSDistributedNotificationCenter, NSNotification, NSOperationQueue, NSString,
    };
    use std::ptr::NonNull;

    let queue = NSOperationQueue::mainQueue();
    // not on the main thread, where the window works
    let on_a_thread = |l: OnLock| {
        RcBlock::new(move |_: NonNull<NSNotification>| {
            let l = l.clone();
            std::thread::spawn(move || l());
        })
    };
    let locked = on_a_thread(on_lock.clone());
    let center = NSDistributedNotificationCenter::defaultCenter();
    let name = NSString::from_str(MAC_SCREEN_LOCKED);
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(&name), None, Some(&queue), &locked)
    };
    std::mem::forget(token);
    watched();

    // sleep waits for the power manager's answer (below), not for this one:
    // it locks too where that could not be had
    let sleeping = on_a_thread(on_lock.clone());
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
    std::thread::Builder::new().name("sleep".into()).spawn(move || mac_sleep::watch(on_lock)).ok();
}

// The power manager asks before the Mac sleeps, and waits for the answer: it is
// given once the app is locked. On a thread of its own, with its own run loop
#[cfg(target_os = "macos")]
mod mac_sleep {
    use super::OnLock;
    use std::ffi::c_void;

    // IOKit/IOMessage.h
    const CAN_SLEEP: u32 = 0xE000_0270;
    const WILL_SLEEP: u32 = 0xE000_0280;

    type Said = extern "C" fn(*mut c_void, u32, u32, *mut c_void);

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IORegisterForSystemPower(refcon: *mut c_void, port: *mut *mut c_void, said: Said, notifier: *mut u32) -> u32;
        fn IOAllowPowerChange(root: u32, id: isize) -> i32;
        fn IONotificationPortGetRunLoopSource(port: *mut c_void) -> *mut c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopGetCurrent() -> *mut c_void;
        fn CFRunLoopAddSource(of: *mut c_void, source: *mut c_void, mode: *const c_void);
        fn CFRunLoopRun();
    }

    struct Held {
        on_lock: OnLock,
        root: u32,
    }

    extern "C" fn said(held: *mut c_void, _service: u32, what: u32, id: *mut c_void) {
        // SAFETY: `watch` keeps it for the app's life, and nothing changes it
        // once the run loop, which calls this, has begun
        let held = unsafe { &*held.cast::<Held>() };
        if what == WILL_SLEEP {
            // a panic must not leave through the system's call, nor the Mac awake
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (held.on_lock)()));
        }
        if what == WILL_SLEEP || what == CAN_SLEEP {
            // SAFETY: the port registered below, with the message's own id
            unsafe { IOAllowPowerChange(held.root, id as isize) };
        }
    }

    pub fn watch(on_lock: OnLock) {
        let held = Box::into_raw(Box::new(Held { on_lock, root: 0 }));
        let (mut port, mut notifier) = (std::ptr::null_mut(), 0);
        // SAFETY: the pointers live through the calls; `held` is never freed,
        // and is written before the run loop can call `said`
        unsafe {
            let root = IORegisterForSystemPower(held.cast(), &mut port, said, &mut notifier);
            if root == 0 || port.is_null() {
                eprintln!("sleep will not wait for the app to lock");
                return;
            }
            (*held).root = root;
            CFRunLoopAddSource(CFRunLoopGetCurrent(), IONotificationPortGetRunLoopSource(port), kCFRunLoopDefaultMode);
            CFRunLoopRun();
        }
    }
}

#[cfg(target_os = "macos")]
pub const MAC_SCREEN_LOCKED: &str = "com.apple.screenIsLocked";

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub fn watch(_on_lock: OnLock, _watched: OnWatched) {}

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
