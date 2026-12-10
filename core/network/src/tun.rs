// A network's OS interface on Linux: a TUN device carrying the node's IP
// packets, its addresses and the network's routes. Making it takes
// CAP_NET_ADMIN (`create`, run by a box's service or the desktop app's helper
// once the member approves); taking an interface made for the user does not
// (`open`), so the app itself runs unprivileged. The node's port is the other
// end (`run`).

use crate::packet::MTU;
use crate::router::{Port, Router};
use crate::rules::Network;
use bytes::Bytes;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::Command;
use std::sync::Arc;
use tokio::io::unix::AsyncFd;

const IFF_TUN: libc::c_short = 0x0001;
const IFF_NO_PI: libc::c_short = 0x1000;
const TUNSETIFF: libc::c_ulong = 0x400454ca;

#[repr(C)]
struct IfReq {
    name: [u8; 16],
    flags: libc::c_short,
    _pad: [u8; 22],
}

/// Opens the TUN interface `name` (made now if this process may, else one
/// made for this user before).
pub fn open(name: &str) -> io::Result<OwnedFd> {
    if name.is_empty() || name.len() > 15 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "an interface name is 1 to 15 bytes"));
    }
    let fd = unsafe { libc::open(c"/dev/net/tun".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut req = IfReq { name: [0; 16], flags: IFF_TUN | IFF_NO_PI, _pad: [0; 22] };
    req.name[..name.len()].copy_from_slice(name.as_bytes());
    if unsafe { libc::ioctl(fd.as_raw_fd(), TUNSETIFF as _, &mut req) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

fn ip(args: &[&str]) -> io::Result<()> {
    let s = Command::new("ip").args(args).status()?;
    if s.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("ip {} failed", args.join(" "))))
    }
}

/// Makes `name` a lasting interface for `user` with the node's addresses and
/// the network's routes: the privileged step.
pub fn create(name: &str, user: Option<&str>, net: &Network, node: &str) -> io::Result<()> {
    let x = net
        .nodes
        .iter()
        .find(|x| x.key() == node)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such node on the network"))?;
    let _ = ip(&["link", "del", name]);
    match user {
        Some(u) => ip(&["tuntap", "add", "dev", name, "mode", "tun", "user", u])?,
        None => ip(&["tuntap", "add", "dev", name, "mode", "tun"])?,
    }
    ip(&["link", "set", name, "mtu", &MTU.to_string()])?;
    ip(&["-6", "addr", "add", &format!("{}/128", x.v6), "dev", name, "nodad"])?;
    if let Some(v4) = x.v4 {
        ip(&["addr", "add", &format!("{v4}/32"), "dev", name])?;
    }
    ip(&["link", "set", name, "up"])?;
    let p = net.id.prefix6();
    let prefix = format!("{:x}{:02x}:{:x}{:02x}:{:x}{:02x}::/48", p[0], p[1], p[2], p[3], p[4], p[5]);
    ip(&["-6", "route", "replace", &prefix, "dev", name])?;
    if x.v4.is_some() {
        ip(&["route", "replace", &format!("100.{}.0.0/16", net.id.block4()), "dev", name])?;
    }
    Ok(())
}

pub fn remove(name: &str) -> io::Result<()> {
    ip(&["link", "del", name])
}

/// Carries packets between the interface and the node's port until either ends.
pub async fn run(router: Arc<Router>, mut port: Port, fd: OwnedFd) -> io::Result<()> {
    let (net, node) = (port.net, port.node.clone());
    // SAFETY: the descriptor is ours alone, owned by the AsyncFd until it ends
    let fd = Arc::new(unsafe { AsyncFd::register(fd) }.map_err(|e| e.into_parts().1)?);
    let w = fd.clone();
    let out = tokio::spawn(async move {
        while let Some(p) = port.rx.recv().await {
            loop {
                let Ok(mut g) = w.writable().await else { return };
                let done = g.try_io(|f| {
                    let n = unsafe { libc::write(f.as_raw_fd(), p.as_ptr() as *const _, p.len()) };
                    if n < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
                });
                if done.is_ok() {
                    break;
                }
            }
        }
    });
    let mut buf = vec![0u8; 65536];
    let r = loop {
        let mut g = fd.readable().await?;
        match g.try_io(|f| {
            let n = unsafe { libc::read(f.as_raw_fd(), buf.as_mut_ptr() as *mut _, buf.len()) };
            if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
        }) {
            Ok(Ok(0)) => break Ok(()),
            Ok(Ok(n)) if n <= MTU => router.send(&net, &node, Bytes::copy_from_slice(&buf[..n])),
            Ok(Ok(_)) => {}
            Ok(Err(e)) => break Err(e),
            Err(_would_block) => continue,
        }
    };
    out.abort();
    r
}
