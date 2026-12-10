//! Other programs on a box (mail, git, CI, the control agent) tell the
//! storage box what they stored, on a local datagram socket: one stored name
//! a datagram. A program that lies only makes followers look; they read
//! from storage as always. Nothing waits on it: a datagram not taken is lost,
//! and the devices' hourly resync covers it.

use crate::hub::Hub;
use std::path::Path;
use std::sync::Arc;

/// where the storage box listens
pub const SOCKET: &str = "/run/commonty-feed/sock";

/// Tells the storage box that `name` changed; never waits, never fails
#[cfg(unix)]
pub fn tell(socket: &Path, name: &str) {
    if name.len() > 1024 {
        return;
    }
    if let Ok(s) = std::os::unix::net::UnixDatagram::unbound() {
        let _ = s.set_nonblocking(true);
        let _ = s.send_to(name.as_bytes(), socket);
    }
}

#[cfg(not(unix))]
pub fn tell(_: &Path, _: &str) {}

/// Hands the storage box signed records, one a datagram; never waits
#[cfg(unix)]
pub fn tell_records(socket: &Path, recs: &[Vec<u8>]) {
    if let Ok(s) = std::os::unix::net::UnixDatagram::unbound() {
        for r in recs.iter().filter(|r| r.first() == Some(&b'{') && r.len() <= crate::wire::MOST) {
            let _ = s.send_to(r, socket);
        }
    }
}

#[cfg(not(unix))]
pub fn tell_records(_: &Path, _: &[Vec<u8>]) {}

/// Takes what other programs tell, on `socket` (made anew, writable by the
/// box's services' group)
#[cfg(unix)]
pub async fn listen(socket: &Path, hub: Arc<Hub>) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = socket.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(socket);
    let s = tokio::net::UnixDatagram::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o660))?;
    let mut buf = vec![0u8; crate::wire::MOST + 1];
    loop {
        let n = s.recv(&mut buf).await?;
        if buf[..n].first() == Some(&b'{') {
            let (hub, rec) = (hub.clone(), buf[..n].to_vec());
            tokio::task::spawn_blocking(move || hub.offer(vec![rec]));
            continue;
        }
        if n > 1024 {
            continue;
        }
        if let Ok(name) = std::str::from_utf8(&buf[..n]) {
            hub.told(name);
        }
    }
}

#[cfg(not(unix))]
pub async fn listen(_: &Path, _: Arc<Hub>) -> std::io::Result<()> {
    Ok(())
}
