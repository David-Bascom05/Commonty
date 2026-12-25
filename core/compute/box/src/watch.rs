// What a running computer needs of its box beside the orders: its guest's
// filesystems thawed after a save now that could not, and its guest let go on
// once the box has room again. Each computer is looked after on a thread of
// its own, so a slow or hostile guest holds up only itself.

use crate::host::{self, Host};
use crate::qemu::{self, Dirs};
use crate::qmp;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// How often the running computers are looked after
pub const EVERY: Duration = Duration::from_secs(20);
/// Free space on the disks' filesystem before a computer that ran out of it
/// goes on: enough that it does not stop again at once
pub const ROOM: u64 = 1 << 30;

/// The guest's filesystems thawed, on a line of its own
pub fn thaw(d: &Dirs, uid: u32, limit: Duration) -> Result<(), String> {
    qmp::agent(&d.agent(), uid, limit)?.ask(qemu::THAW).map(|_| ())
}

/// What the filesystem of `dir` has left for its user
fn free(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed statvfs is a valid one to be filled; both pointers
    // live through the call
    let v = unsafe {
        let mut v: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut v) != 0 {
            return None;
        }
        v
    };
    #[allow(clippy::unnecessary_cast)]
    Some((v.f_bavail as u64).saturating_mul(v.f_frsize as u64))
}

/// Whether the computer waits for room on its box: QEMU stops a guest whose
/// write found none, and goes on with that write when told to
fn waits(d: &Dirs, uid: u32) -> Result<bool, String> {
    let mut q = qmp::qmp(&d.qmp(), uid, Duration::from_secs(10))?;
    if q.ask(r#"{"execute":"query-status"}"#)?["status"] != "io-error" {
        return Ok(false);
    }
    if free(&d.disks).is_none_or(|f| f < ROOM) {
        return Ok(true);
    }
    q.ask(r#"{"execute":"cont"}"#).map(|_| false)
}

/// Every running computer no order is working on, looked after once
pub fn round(host: &Mutex<Host>) {
    let (config, list) = {
        let h = host::lock(host);
        let list: Vec<(String, u32, bool)> = h.state.computers.values().filter(|r| r.trashed.is_none() && !h.is_busy(&r.settings.id)).map(|r| (r.settings.id.clone(), r.uid, host::dirs(&h.config, &r.settings.id).frozen().exists())).collect();
        (h.config.clone(), list)
    };
    std::thread::scope(|s| {
        for (id, uid, frozen) in &list {
            let d = host::dirs(&config, id);
            let config = &config;
            s.spawn(move || {
                if !host::running(config, id) {
                    host::lock(host).ended(id);
                    return;
                }
                match waits(&d, *uid) {
                    Ok(w) => host::lock(host).no_room(id, w),
                    // its QEMU was just starting or ending, or an order has its monitor
                    Err(e) => eprintln!("computer {id}: its state is not known now: {e}"),
                }
                // left so by a save that ended, not one that began meanwhile
                if *frozen && !host::lock(host).is_busy(id) {
                    match thaw(&d, *uid, Duration::from_secs(30)) {
                        // an order that began meanwhile sees to its own
                        Ok(()) => {
                            let h = host::lock(host);
                            if !h.is_busy(id) {
                                let _ = std::fs::remove_file(d.frozen());
                            }
                        }
                        Err(e) => eprintln!("computer {id}: thawing the guest's filesystems, tried again soon: {e}"),
                    }
                }
            });
        }
    });
}
