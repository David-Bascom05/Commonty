// A network's OS interface on Linux: a TUN device carrying the node's IP
// packets, its addresses and the network's routes. Making it takes
// CAP_NET_ADMIN (`create`, run by a box's service or the desktop app's helper
// once the member approves); taking an interface made for the user does not
// (`open`), so the app itself runs unprivileged. The node's port is the other
// end (`run`).

use crate::addr::NetId;
use crate::packet::MTU;
use crate::router::{Port, Router};
use crate::rules::Network;
use bytes::Bytes;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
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
    create_for(name, user, &net.id, x.v6, x.v4)
}

/// The same from plain values, as the desktop app's helper is given them:
/// the addresses must be the network's own, and `.internal` names go to the
/// network's DNS address on this interface where systemd-resolved runs.
pub fn create_for(name: &str, user: Option<&str>, id: &NetId, v6: Ipv6Addr, v4: Option<Ipv4Addr>) -> io::Result<()> {
    if !id.contains(IpAddr::V6(v6)) || v4.is_some_and(|a| !id.contains(IpAddr::V4(a))) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "addresses outside the network"));
    }
    if name.is_empty() || name.len() > 15 || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "an interface name is 1 to 15 letters and digits"));
    }
    // only an interface made for this very network is made again; another
    // is never touched
    match ours(name, id) {
        Some(false) => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "an interface of that name that is not this network's")),
        Some(true) => ip(&["link", "del", name])?,
        None => {}
    }
    match user {
        Some(u) => ip(&["tuntap", "add", "dev", name, "mode", "tun", "user", u])?,
        None => ip(&["tuntap", "add", "dev", name, "mode", "tun"])?,
    }
    ip(&["link", "set", name, "alias", &alias(id)])?;
    ip(&["link", "set", name, "mtu", &MTU.to_string()])?;
    ip(&["-6", "addr", "add", &format!("{v6}/128"), "dev", name, "nodad"])?;
    if let Some(v4) = v4 {
        ip(&["addr", "add", &format!("{v4}/32"), "dev", name])?;
    }
    ip(&["link", "set", name, "up"])?;
    let p = id.prefix6();
    let prefix = format!("{:x}{:02x}:{:x}{:02x}:{:x}{:02x}::/48", p[0], p[1], p[2], p[3], p[4], p[5]);
    ip(&["-6", "route", "replace", &prefix, "dev", name])?;
    if v4.is_some() {
        ip(&["route", "replace", &format!("100.{}.0.0/16", id.block4()), "dev", name])?;
    }
    // best effort: without systemd-resolved, names are asked of the DNS
    // address directly
    let _ = Command::new("resolvectl").args(["dns", name, &id.dns6().to_string()]).status();
    let _ = Command::new("resolvectl").args(["domain", name, "~internal"]).status();
    Ok(())
}

/// The interface a device gives a network: named from a hash of the whole
/// network id (15 bytes at most, as Linux allows)
pub fn iface_name(id: &NetId) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(b"commonty network interface v1\0");
    h.update(id.0);
    format!("cmty{}", &hex::encode(h.finalize())[..11])
}

/// What an interface made for a network says it is (its alias)
pub fn alias(id: &NetId) -> String {
    format!("commonty:{}", hex::encode(id.0))
}

fn alias_is(text: &str, id: &NetId) -> bool {
    text.trim() == alias(id)
}

/// Whether the interface `name` was made for this network: None when there
/// is none of that name
pub fn ours(name: &str, id: &NetId) -> Option<bool> {
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return Some(false);
    }
    std::fs::read_to_string(format!("/sys/class/net/{name}/ifalias")).ok().map(|t| alias_is(&t, id))
}

/// Whether the interface carries this address now
pub fn has_addr(name: &str, a: Ipv6Addr) -> bool {
    // address, index, prefix, scope, flags, name; no program is started for
    // it, which the locked network's service may not
    let a = hex::encode(a.octets());
    std::fs::read_to_string("/proc/net/if_inet6").is_ok_and(|t| {
        t.lines().any(|l| {
            let mut w = l.split_whitespace();
            w.next() == Some(&a) && w.last() == Some(name)
        })
    })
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
    let mut out = tokio::spawn(async move {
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
        // the network is gone, or somebody else here has it: the interface is
        // let go, for whoever carries it next
        let mut g = tokio::select! {
            g = fd.readable() => g?,
            _ = &mut out => return Ok(()),
        };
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

/// Carries packets between one interface and several networks' ports (a
/// phone's one VPN interface for every network): each packet the device
/// sends goes to the network its source address is in.
pub async fn run_many(router: Arc<Router>, ports: Vec<Port>, fd: OwnedFd) -> io::Result<()> {
    // SAFETY: the descriptor is ours alone, owned by the AsyncFd until it ends
    let fd = Arc::new(unsafe { AsyncFd::register(fd) }.map_err(|e| e.into_parts().1)?);
    let nets: Vec<(NetId, String)> = ports.iter().map(|p| (p.net, p.node.clone())).collect();
    let mut outs = tokio::task::JoinSet::new();
    for mut port in ports {
        let w = fd.clone();
        outs.spawn(async move {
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
    }
    let mut buf = vec![0u8; 65536];
    let r = loop {
        // the last of the networks is gone, as in `run`
        let mut g = tokio::select! {
            g = fd.readable() => g?,
            _ = async { while outs.join_next().await.is_some() {} } => return Ok(()),
        };
        match g.try_io(|f| {
            let n = unsafe { libc::read(f.as_raw_fd(), buf.as_mut_ptr() as *mut _, buf.len()) };
            if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
        }) {
            Ok(Ok(0)) => break Ok(()),
            Ok(Ok(n)) if n <= MTU => {
                let p = &buf[..n];
                let Some((src, _)) = crate::packet::addrs(p) else { continue };
                if let Some((net, node)) = nets.iter().find(|(id, _)| id.contains(src)) {
                    router.send(net, node, Bytes::copy_from_slice(p));
                }
            }
            Ok(Ok(_)) => {}
            Ok(Err(e)) => break Err(e),
            Err(_would_block) => continue,
        }
    };
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interface_is_named_from_the_whole_network_id_and_says_whose_it_is() {
        let mut a = [7u8; 32];
        let b = NetId(a);
        a[31] = 8;
        let c = NetId(a);
        // the same first bytes, another network: another name
        assert_ne!(iface_name(&b), iface_name(&c));
        assert!(iface_name(&b).len() <= 15 && iface_name(&b).bytes().all(|x| x.is_ascii_alphanumeric()));
        assert!(alias_is(&format!("{}\n", alias(&b)), &b));
        assert!(!alias_is(&alias(&c), &b));
        assert!(!alias_is("", &b), "an interface someone else made says nothing of ours");
        assert_eq!(ours("cmty-no-such", &b), None);
        assert_eq!(ours("../x", &b), Some(false));
    }
}
