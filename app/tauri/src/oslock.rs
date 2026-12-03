//! The computer locking locks the app (docs/design/accounts.md, Signing in).
//! Linux: logind's session Lock signal, its LockedHint (what GNOME and KDE
//! set), and the computer going to sleep. TODO: Windows (WTS session
//! notifications) and Mac (com.apple.screenIsLocked); phones lock the app
//! when it leaves the screen (lib.rs)
use std::sync::Arc;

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
        for msg in m.receive_signal("PrepareForSleep")? {
            if msg.body().deserialize::<bool>().unwrap_or(false) {
                l();
            }
        }
        Ok(())
    }));
}

#[cfg(not(target_os = "linux"))]
pub fn watch(_on_lock: OnLock) {}
