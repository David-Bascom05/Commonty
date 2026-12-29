// A VM's place on a network (docs/design/compute.md, Networking): its second
// virtio-net is QEMU's `stream` netdev, Ethernet frames each after a 4-byte
// big-endian length, on a socket whose other end is the router's. The router
// answers ARP and neighbour solicitations for every other address of the
// network, so the whole network is on the VM's link and it needs no gateway,
// and takes only IP packets from it. Nothing on this link reaches the box's
// own network stack: the box and its LAN stay out of the VM's reach, as the
// egress firewall keeps them out of its internet NIC.
//
// The compute service asks for a VM's link on the attach socket (`serve_attach`,
// `request`): one line naming the network and the node, answered with the
// VM's settings (`Settings`, for its cloud-init network config) and QEMU's end
// of a new socket pair, passed as a file descriptor.

use crate::addr::{mac, NetId, ROUTER_MAC};
use crate::packet::{self, MTU};
use crate::router::{Port, Router};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

/// What a VM sets on its network NIC (static, from cloud-init).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub mac: String,
    /// `100.B.x.y/16`, when the network gives this node one
    pub v4: Option<String>,
    /// `fdXX:...:iid/48`
    pub v6: String,
    pub dns: Vec<String>,
    /// the search domain to route to `dns` only
    pub domain: String,
    pub mtu: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ask {
    /// the network's id, hex
    pub network: String,
    /// the node's `name.owner`
    pub node: String,
}

/// The other line the socket takes: which ports of a game server here its
/// guests reach (`Router::open`), answered `{"open":true}`. Its own shape, so
/// that a service from before it refuses the line and attaches nothing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opens {
    pub open: Opened,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opened {
    pub network: String,
    pub node: String,
    pub ports: crate::rules::Open,
}

pub fn settings(router: &Router, net: &NetId, node: &str) -> Option<Settings> {
    let nets = router.networks();
    let n = nets.iter().find(|n| n.id == *net)?;
    let x = n.nodes.iter().find(|x| x.key() == node && x.carrier == router.key() && x.hosted)?;
    let m = mac(net, node);
    Some(Settings {
        mac: m.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":"),
        v4: x.v4.map(|a| format!("{a}/16")),
        v6: format!("{}/48", x.v6),
        dns: [Some(net.dns6().to_string()), x.v4.map(|_| net.dns4().to_string())].into_iter().flatten().collect(),
        domain: crate::dns::SUFFIX.into(),
        mtu: MTU,
    })
}

struct Link {
    net: NetId,
    mac: [u8; 6],
    v4: Option<Ipv4Addr>,
    v6: Ipv6Addr,
}

impl Link {
    fn ours(&self, ip: IpAddr) -> bool {
        self.net.contains(ip) && ip != IpAddr::from(self.v6) && Some(ip) != self.v4.map(IpAddr::from)
    }

    fn eth(&self, to: [u8; 6], kind: u16, body: &[u8]) -> Vec<u8> {
        let mut f = Vec::with_capacity(14 + body.len());
        f.extend_from_slice(&to);
        f.extend_from_slice(&ROUTER_MAC);
        f.extend_from_slice(&kind.to_be_bytes());
        f.extend_from_slice(body);
        f
    }

    // an ARP reply for any other address of the network
    fn arp(&self, f: &[u8]) -> Option<Vec<u8>> {
        let a = f.get(14..42)?;
        if a[..8] != [0, 1, 8, 0, 6, 4, 0, 1] {
            return None;
        }
        let (sha, spa, tpa) = (&a[8..14], &a[14..18], &a[24..28]);
        let target = Ipv4Addr::new(tpa[0], tpa[1], tpa[2], tpa[3]);
        if !self.ours(target.into()) {
            return None;
        }
        let mut r = vec![0, 1, 8, 0, 6, 4, 0, 2];
        r.extend_from_slice(&ROUTER_MAC);
        r.extend_from_slice(tpa);
        r.extend_from_slice(sha);
        r.extend_from_slice(spa);
        Some(self.eth(sha.try_into().ok()?, 0x0806, &r))
    }

    // a neighbour advertisement for any other address of the network
    fn ndp(&self, f: &[u8]) -> Option<Vec<u8>> {
        let ip = f.get(14..)?;
        if ip.len() < 40 + 24 || ip[6] != 58 || ip[40] != 135 {
            return None;
        }
        let src = Ipv6Addr::from(<[u8; 16]>::try_from(&ip[8..24]).ok()?);
        let target = Ipv6Addr::from(<[u8; 16]>::try_from(&ip[48..64]).ok()?);
        if !self.ours(target.into()) || src.is_unspecified() {
            return None;
        }
        let mut na = vec![136, 0, 0, 0, 0x60, 0, 0, 0];
        na.extend_from_slice(&target.octets());
        na.extend_from_slice(&[2, 1]);
        na.extend_from_slice(&ROUTER_MAC);
        let c = packet::icmp6_sum(&target, &src, &na);
        na[2..4].copy_from_slice(&c.to_be_bytes());
        let mut p = vec![0x60, 0, 0, 0];
        p.extend_from_slice(&(na.len() as u16).to_be_bytes());
        p.extend_from_slice(&[58, 255]);
        p.extend_from_slice(&target.octets());
        p.extend_from_slice(&src.octets());
        p.extend_from_slice(&na);
        Some(self.eth(f[6..12].try_into().ok()?, 0x86dd, &p))
    }
}

async fn put(w: &mut (impl AsyncWriteExt + Unpin), f: &[u8]) -> std::io::Result<()> {
    w.write_all(&(f.len() as u32).to_be_bytes()).await?;
    w.write_all(f).await
}

/// Runs a VM's link until either end closes.
pub async fn run(router: Arc<Router>, mut port: Port, s: UnixStream) {
    let nets = router.networks();
    let Some(x) = nets.iter().find(|n| n.id == port.net).and_then(|n| n.nodes.iter().find(|x| x.key() == port.node)) else {
        return;
    };
    let link = Arc::new(Link { net: port.net, mac: mac(&port.net, &port.node), v4: x.v4, v6: x.v6 });
    let (mut r, w) = s.into_split();
    let w = Arc::new(tokio::sync::Mutex::new(w));
    let (lw, l) = (w.clone(), link.clone());
    let out = tokio::spawn(async move {
        while let Some(p) = port.rx.recv().await {
            let kind = if p.first().map(|b| b >> 4) == Some(6) { 0x86dd } else { 0x0800 };
            if put(&mut *lw.lock().await, &l.eth(l.mac, kind, &p)).await.is_err() {
                return;
            }
        }
    });
    let mut len = [0u8; 4];
    let mut buf = vec![0u8; 65536];
    while r.read_exact(&mut len).await.is_ok() {
        let n = u32::from_be_bytes(len) as usize;
        if n > buf.len() || r.read_exact(&mut buf[..n]).await.is_err() {
            break;
        }
        let f = &buf[..n];
        if n < 14 || f[6..12] != link.mac {
            continue;
        }
        let kind = u16::from_be_bytes([f[12], f[13]]);
        let reply = match kind {
            0x0806 => link.arp(f),
            0x86dd => link.ndp(f),
            _ => None,
        };
        if let Some(rf) = reply {
            if put(&mut *w.lock().await, &rf).await.is_err() {
                break;
            }
            continue;
        }
        if (kind == 0x0800 || kind == 0x86dd) && n - 14 <= MTU {
            router.send(&port.net, &port.node, Bytes::copy_from_slice(&f[14..]));
        }
    }
    out.abort();
}

/// Serves the attach socket: a line naming the network and node, answered
/// with the settings as a JSON line and QEMU's end of the link as a file
/// descriptor; the router's end runs until QEMU closes it.
pub async fn serve_attach(router: Arc<Router>, listener: UnixListener) {
    while let Ok((s, _)) = listener.accept().await {
        let router = router.clone();
        tokio::spawn(async move {
            let _ = attach_one(router, s).await;
        });
    }
}

async fn attach_one(router: Arc<Router>, mut s: UnixStream) -> std::io::Result<()> {
    let mut line = vec![];
    let mut b = [0u8; 1];
    while s.read_exact(&mut b).await.is_ok() && b[0] != b'\n' && line.len() < 1024 {
        line.push(b[0]);
    }
    let refuse = |m: &str| std::io::Error::new(std::io::ErrorKind::PermissionDenied, m.to_string());
    let id = |hex: &str| {
        let mut id = [0u8; 32];
        hex::decode_to_slice(hex, &mut id).map_err(|_| refuse("not a network id"))?;
        Ok::<_, std::io::Error>(NetId(id))
    };
    if let Ok(Opens { open }) = serde_json::from_slice(&line) {
        let known = router.open(&id(&open.network)?, &open.node, open.ports);
        return s.write_all(format!("{{\"open\":{known}}}\n").as_bytes()).await;
    }
    let ask: Ask = serde_json::from_slice(&line).map_err(|_| refuse("not an attach line"))?;
    let net = id(&ask.network)?;
    let Some(set) = settings(&router, &net, &ask.node) else {
        s.write_all(b"{\"refused\":\"no such node on this box\"}\n").await?;
        return Ok(());
    };
    let port = router.attach(&net, &ask.node).ok_or_else(|| refuse("gone"))?;
    let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
    let mut answer = serde_json::to_vec(&set).expect("settings serialise");
    answer.push(b'\n');
    let std_s = s.into_std()?;
    std_s.set_nonblocking(false)?;
    send_fd(std_s.as_raw_fd(), &answer, theirs.as_raw_fd())?;
    drop(theirs);
    ours.set_nonblocking(true)?;
    run(router, port, UnixStream::from_std(ours)?).await;
    Ok(())
}

fn send_fd(sock: RawFd, data: &[u8], fd: RawFd) -> std::io::Result<()> {
    unsafe {
        let mut iov = libc::iovec { iov_base: data.as_ptr() as *mut _, iov_len: data.len() };
        let space = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as usize;
        let mut cbuf = vec![0u8; space];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cbuf.as_mut_ptr() as *mut _;
        msg.msg_controllen = space as _;
        let c = libc::CMSG_FIRSTHDR(&msg);
        (*c).cmsg_level = libc::SOL_SOCKET;
        (*c).cmsg_type = libc::SCM_RIGHTS;
        (*c).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(c) as *mut RawFd, fd);
        if libc::sendmsg(sock, &msg, 0) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// The compute service's side: a VM's settings and QEMU's end of its link
/// (`-netdev stream,id=pn0,addr.type=fd,addr.str=<fd>`), or why not.
pub fn request(attach: &std::path::Path, net: &NetId, node: &str) -> std::io::Result<(Settings, OwnedFd)> {
    use std::io::Write;
    let mut s = std::os::unix::net::UnixStream::connect(attach)?;
    let mut line = serde_json::to_vec(&Ask { network: hex::encode(net.0), node: node.to_string() }).expect("serialise");
    line.push(b'\n');
    s.write_all(&line)?;
    let mut buf = vec![0u8; 4096];
    let (n, fd) = unsafe {
        let mut iov = libc::iovec { iov_base: buf.as_mut_ptr() as *mut _, iov_len: buf.len() };
        let space = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as usize;
        let mut cbuf = vec![0u8; space];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cbuf.as_mut_ptr() as *mut _;
        msg.msg_controllen = space as _;
        let n = libc::recvmsg(s.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC);
        if n < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let c = libc::CMSG_FIRSTHDR(&msg);
        let fd = (!c.is_null() && (*c).cmsg_type == libc::SCM_RIGHTS)
            .then(|| OwnedFd::from_raw_fd(std::ptr::read_unaligned(libc::CMSG_DATA(c) as *const RawFd)));
        (n as usize, fd)
    };
    let text = String::from_utf8_lossy(&buf[..n]);
    match (serde_json::from_str::<Settings>(text.trim()), fd) {
        (Ok(set), Some(fd)) => Ok((set, fd)),
        _ => Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, text.trim().to_string())),
    }
}
