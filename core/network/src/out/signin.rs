//! "Sign in to this Wi-Fi" (docs/design/network-way-out.md): while a Linux
//! computer's internet goes through home and everything else is refused, this
//! passes on what one window asks for, straight to the Wi-Fi, for a hotel's own
//! page. It is a program of its own, started where Commonty's service runs,
//! and no rule is changed for it: the way is open as long as it runs.
//!
//! It is an HTTP proxy on this computer alone, behind a password made for the
//! one window. Each connection is opened by the Wi-Fi's own interface, to an
//! address judged after its name was looked up, so a name or a redirect that
//! points at this computer or at a private network leads nowhere.
use base64::Engine;
use commonty_compute_core::egress;
use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream, UdpSocket};
use tokio::sync::Semaphore;

/// A payment or a code by text message takes this long; more is another press
pub const LASTS: Duration = Duration::from_secs(600);
/// The name the password goes with
pub const USER: &str = "window";
/// What the window asks for first. It is not ours: we would learn who is at
/// which hotel
pub const FIRST: &str = "example.com";
const MOST: usize = 64;
const HEAD: usize = 32 << 10;
const DIAL: Duration = Duration::from_secs(6);
const NAME: Duration = Duration::from_secs(4);

/// Since the computer started, its sleep included and whatever its clock is
/// set to
pub fn clock() -> Duration {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: writes one timespec, which is ours
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// An address and how many of its first bits are its network's
pub type Net = (IpAddr, u8);

/// The network the computer is on by itself, and what is not on it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wifi {
    pub name: String,
    pub gateway: Option<IpAddr>,
    on_it: Vec<Net>,
    // every other interface's: the private networks', a VPN's, containers'
    others: Vec<Net>,
}

fn within(a: IpAddr, (net, bits): Net) -> bool {
    match (a, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => bits == 0 || (u32::from(a) ^ u32::from(n)) >> (32 - bits.min(32)) == 0,
        (IpAddr::V6(a), IpAddr::V6(n)) => bits == 0 || (u128::from(a) ^ u128::from(n)) >> (128 - bits.min(128)) == 0,
        _ => false,
    }
}

impl Wifi {
    fn with(name: String, gateway: Option<IpAddr>) -> io::Result<Wifi> {
        let (on_it, others): (Vec<_>, Vec<_>) = addresses()?.into_iter().partition(|(n, _)| *n == name);
        let nets = |all: Vec<(String, Net)>| all.into_iter().map(|(_, net)| net).collect();
        Ok(Wifi { on_it: nets(on_it), others: nets(others), name, gateway })
    }

    /// The same with the addresses this computer has at this moment: a lease
    /// or a prefix that came since is its own too
    fn now(&self) -> io::Result<Wifi> {
        Wifi::with(self.name.clone(), self.gateway)
    }

    /// What lies on this Wi-Fi or in the public internet; never this computer,
    /// nor a private network that is not the Wi-Fi's own
    pub fn may(&self, a: IpAddr) -> bool {
        let a = a.to_canonical();
        let nowhere = match a {
            IpAddr::V4(v) => v.is_loopback() || v.is_unspecified() || v.is_multicast() || v.is_broadcast() || v.octets()[0] == 0,
            // a link-local one needs its interface named, which no page does
            IpAddr::V6(v) => v.is_loopback() || v.is_unspecified() || v.is_multicast() || v.segments()[0] & 0xffc0 == 0xfe80,
        };
        if nowhere || self.on_it.iter().chain(&self.others).any(|(own, _)| *own == a) {
            return false;
        }
        if self.gateway == Some(a) || self.on_it.iter().any(|n| within(a, *n)) {
            return true;
        }
        !self.others.iter().any(|n| within(a, *n)) && egress::public(a)
    }
}

// The one address the Wi-Fi itself answered the first question with, where its
// page lies in a private range of its own beyond the computer's: known once,
// with that answer, and no later one changes it
struct Own {
    page: OnceLock<Option<IpAddr>>,
    // where the person's boxes stand
    homes: Vec<Net>,
}

impl Own {
    // of what the Wi-Fi may not lead to by `Wifi::may`: only a private range as
    // hotels have them, never this computer, another network it is on, one of
    // ours, or home's
    fn could_be(&self, w: &Wifi, a: IpAddr) -> bool {
        let IpAddr::V4(v) = a else { return false };
        let of_hotels = v.is_private() || v == Ipv4Addr::new(192, 0, 2, 1);
        of_hotels && !w.on_it.iter().any(|(own, _)| *own == a) && !w.others.iter().chain(&self.homes).any(|n| within(a, *n))
    }

    fn answered(&self, w: &Wifi, with: &[IpAddr]) {
        self.page.get_or_init(|| with.iter().map(|a| a.to_canonical()).find(|a| !w.may(*a) && self.could_be(w, *a)));
    }

    fn may(&self, w: &Wifi, a: IpAddr) -> bool {
        w.may(a) || (self.page.get() == Some(&Some(a)) && self.could_be(w, a))
    }
}

/// "192.168.1.0/24", as the program is told it
pub fn net(s: &str) -> Option<Net> {
    let (a, bits) = s.split_once('/')?;
    Some((a.parse().ok()?, bits.parse().ok().filter(|b| *b <= 32)?))
}

// each interface's addresses, as the system has them now
fn addresses() -> io::Result<Vec<(String, Net)>> {
    let mut first = std::ptr::null_mut();
    // SAFETY: gives a list that is freed below
    if unsafe { libc::getifaddrs(&mut first) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let of = |p: *const libc::sockaddr| -> Option<IpAddr> {
        if p.is_null() {
            return None;
        }
        // SAFETY: the kind says which struct is there
        unsafe {
            match (*p).sa_family as i32 {
                libc::AF_INET => Some(Ipv4Addr::from(u32::from_be((*p.cast::<libc::sockaddr_in>()).sin_addr.s_addr)).into()),
                libc::AF_INET6 => Some(Ipv6Addr::from((*p.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr).into()),
                _ => None,
            }
        }
    };
    let (mut out, mut at) = (vec![], first);
    while !at.is_null() {
        // SAFETY: an entry of the list, which is still there
        let i = unsafe { &*at };
        if let Some(a) = of(i.ifa_addr) {
            // SAFETY: a name that ends in zero
            let name = unsafe { std::ffi::CStr::from_ptr(i.ifa_name) }.to_string_lossy().into_owned();
            let bits = match of(i.ifa_netmask) {
                Some(IpAddr::V4(m)) => u32::from(m).leading_ones(),
                Some(IpAddr::V6(m)) => u128::from(m).leading_ones(),
                None => if a.is_ipv4() { 32 } else { 128 },
            };
            out.push((name, (a, bits as u8)));
        }
        at = i.ifa_next;
    }
    // SAFETY: the list from above, once
    unsafe { libc::freeifaddrs(first) };
    Ok(out)
}

// Wi-Fi or a cable: not a tunnel, whoever made it
fn a_card(name: &str) -> bool {
    std::fs::read_to_string(format!("/sys/class/net/{name}/type")).is_ok_and(|t| t.trim() == "1") && !std::path::Path::new(&format!("/sys/class/net/{name}/tun_flags")).exists()
}

// (interface, gateway, metric) of the default routes, as /proc/net has them
fn defaults4(table: &str) -> Vec<(String, IpAddr, u32)> {
    let of = |l: &str| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let hex = |i: usize| u32::from_str_radix(f.get(i)?, 16).ok();
        let gateway = Ipv4Addr::from(u32::from_be(hex(2)?));
        (hex(1)? == 0 && hex(7)? == 0 && !gateway.is_unspecified()).then(|| Some((f[0].to_string(), gateway.into(), f[6].parse().ok()?)))?
    };
    table.lines().skip(1).filter_map(of).collect()
}

fn defaults6(table: &str) -> Vec<(String, IpAddr, u32)> {
    let of = |l: &str| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let gateway = Ipv6Addr::from(u128::from_str_radix(f.get(4)?, 16).ok()?);
        let to_all = f[0].bytes().all(|b| b == b'0') && f[1] == "00" && !gateway.is_unspecified();
        to_all.then(|| Some((f.get(9)?.to_string(), gateway.into(), u32::from_str_radix(f[5], 16).ok()?)))?
    };
    table.lines().filter_map(of).collect()
}

/// The Wi-Fi, or the cable, that the computer would go out by. None without one
pub fn wifi() -> Option<Wifi> {
    let best = |all: Vec<(String, IpAddr, u32)>| all.into_iter().filter(|(n, ..)| a_card(n)).min_by_key(|(.., m)| *m);
    let (name, gateway, _) = best(defaults4(&std::fs::read_to_string("/proc/net/route").unwrap_or_default())).or_else(|| best(defaults6(&std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default())))?;
    Wifi::with(name, Some(gateway)).ok()
}

// the name servers the Wi-Fi gave, wherever this system keeps them
fn servers(w: &Wifi) -> Vec<IpAddr> {
    let mut out: Vec<IpAddr> = vec![];
    for f in ["/run/systemd/resolve/resolv.conf", "/run/NetworkManager/no-stub-resolv.conf", "/run/NetworkManager/resolv.conf", "/etc/resolv.conf"] {
        match std::fs::read_to_string(f) {
            Ok(said) => out.extend(said.lines().filter_map(|l| l.trim().strip_prefix("nameserver")?.trim().parse::<IpAddr>().ok())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            // the others and the gateway are asked all the same
            Err(e) => eprintln!("network-signin: {f}: {e}"),
        }
    }
    out.extend(w.gateway);
    let mut seen = BTreeSet::new();
    out.retain(|a| w.may(*a) && seen.insert(*a));
    out.truncate(4);
    out
}

fn question(id: [u8; 2], name: &str, kind: u16) -> Option<Vec<u8>> {
    let mut q = vec![id[0], id[1], 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for l in name.trim_end_matches('.').split('.') {
        if l.is_empty() || l.len() > 63 || !l.is_ascii() {
            return None;
        }
        q.push(l.len() as u8);
        q.extend_from_slice(l.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&[(kind >> 8) as u8, kind as u8, 0, 1]);
    (q.len() <= 12 + 255 + 4).then_some(q)
}

// the addresses in an answer to `q`; None for what is no answer to it
fn answered(q: &[u8], a: &[u8]) -> Option<Vec<IpAddr>> {
    if a.get(..2)? != &q[..2] || a.get(2)? & 0x80 == 0 || !a.get(12..q.len())?.eq_ignore_ascii_case(&q[12..]) {
        return None;
    }
    let two = |i: usize| Some(u16::from_be_bytes([*a.get(i)?, *a.get(i + 1)?]));
    let (mut out, mut i) = (vec![], q.len());
    for _ in 0..two(6)? {
        // whose it is: labels, or the place where they stand
        loop {
            match *a.get(i)? {
                0 => break i += 1,
                l if l & 0xc0 == 0xc0 => break i += 2,
                l => i += 1 + l as usize,
            }
        }
        let (kind, len) = (two(i)?, two(i + 8)? as usize);
        let data = a.get(i + 10..i + 10 + len)?;
        match (kind, len) {
            (1, 4) => out.push(IpAddr::from(<[u8; 4]>::try_from(data).ok()?)),
            (28, 16) => out.push(IpAddr::from(<[u8; 16]>::try_from(data).ok()?)),
            _ => {}
        }
        i += 10 + len;
    }
    Some(out)
}

async fn asked(w: &Wifi, server: IpAddr, name: &str, kind: u16) -> Option<Vec<IpAddr>> {
    let mut id = [0; 2];
    getrandom(&mut id).ok()?;
    let q = question(id, name, kind)?;
    let any: IpAddr = if server.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let s = UdpSocket::bind((any, 0)).await.ok()?;
    s.bind_device(Some(w.name.as_bytes())).ok()?;
    s.connect((server, 53)).await.ok()?;
    let mut b = [0; 1500];
    for _ in 0..2 {
        s.send(&q).await.ok()?;
        let heard = async {
            loop {
                let n = s.recv(&mut b).await.ok()?;
                if let Some(a) = answered(&q, &b[..n]) {
                    break Some(a);
                }
            }
        };
        if let Ok(a) = tokio::time::timeout(NAME / 2, heard).await {
            return a;
        }
    }
    None
}

// the first server that knows it; IPv4 first, as these pages are
async fn resolved(w: &Wifi, host: &str) -> Vec<IpAddr> {
    if let Ok(a) = host.trim_start_matches('[').trim_end_matches(']').parse() {
        return vec![a];
    }
    let Ok(w) = &w.now() else { return vec![] };
    let servers = servers(w);
    for kind in [1, 28] {
        let all: Vec<_> = servers.iter().map(|s| Box::pin(asked(w, *s, host, kind))).collect();
        let mut left = all;
        while !left.is_empty() {
            let (r, _, rest) = futures_util::future::select_all(left).await;
            if let Some(a) = r.filter(|a| !a.is_empty()) {
                return a;
            }
            left = rest;
        }
    }
    vec![]
}

enum No {
    /// it is somewhere this window may not go
    Refused,
    /// nobody answers
    Nothing,
}

async fn dial(w: &Wifi, own: &Own, host: &str, port: u16) -> Result<TcpStream, No> {
    if !(port == 80 || port == 443 || port >= 1024) {
        return Err(No::Refused);
    }
    let found: Vec<IpAddr> = resolved(w, host).await.iter().map(|a| a.to_canonical()).collect();
    let now = || w.now().map_err(|_| No::Nothing);
    let w = &now()?;
    // its name server may name its own page's address at once
    if host.eq_ignore_ascii_case(FIRST) && port == 80 && found.iter().any(|a| !w.may(*a)) {
        own.answered(w, &found);
    }
    let mut said = if found.is_empty() { No::Nothing } else { No::Refused };
    for a in found.into_iter().take(8) {
        // by the addresses of this moment, not of the window's start
        if !own.may(&now()?, a) {
            continue;
        }
        said = No::Nothing;
        let s = if a.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() }.map_err(|_| No::Nothing)?;
        // no other way than the Wi-Fi, whatever the routes say
        s.bind_device(Some(w.name.as_bytes())).map_err(|_| No::Nothing)?;
        // the very address that was judged
        if let Ok(Ok(s)) = tokio::time::timeout(DIAL, s.connect(SocketAddr::new(a, port))).await {
            // one that became this computer's in between is spoken to by nobody
            if !own.may(&now()?, a) {
                return Err(No::Refused);
            }
            return Ok(s);
        }
    }
    Err(said)
}

// up to and with the empty line, and what came after it
async fn head(s: &mut (impl AsyncRead + Unpin)) -> Option<(String, Vec<u8>)> {
    let mut b = vec![];
    loop {
        if let Some(i) = b.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = b.split_off(i + 4);
            return Some((String::from_utf8_lossy(&b[..i]).into_owned(), rest));
        }
        if b.len() > HEAD || s.read_buf(&mut b).await.ok()? == 0 {
            return None;
        }
    }
}

fn field<'a>(lines: &'a [&str], name: &str) -> Option<&'a str> {
    lines.iter().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
}

// each request has a connection of its own, so that every one is judged, and
// none of what is between the window and this program goes on to the Wi-Fi
fn kept(lines: &[&str]) -> String {
    let ours = ["proxy-authorization", "proxy-connection", "connection", "keep-alive", "upgrade"];
    lines.iter().filter(|l| !ours.iter().any(|o| l.split(':').next().is_some_and(|k| k.trim().eq_ignore_ascii_case(o)))).map(|l| format!("{l}\r\n")).collect::<String>() + "Connection: close\r\n\r\n"
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

async fn says(s: &mut (impl AsyncWrite + Unpin), what: &str, more: &str, text: &str) -> io::Result<()> {
    let page = format!("<!doctype html><meta charset=utf-8><title>Sign in to this Wi-Fi</title><body style=\"font:16px sans-serif;margin:3em\"><p>{text}</p>");
    s.write_all(format!("HTTP/1.1 {what}\r\n{more}Content-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len()).as_bytes()).await
}

fn place(at: &str, or: u16) -> Option<(String, u16)> {
    let (host, port) = match at.rsplit_once(':').filter(|(_, p)| !p.ends_with(']')) {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (at, or),
    };
    (!host.is_empty() && !host.contains('@')).then(|| (host.to_string(), port))
}

async fn one(mut c: TcpStream, word: &str, w: &Wifi, own: &Own) -> io::Result<()> {
    let Ok(Some((top, rest))) = tokio::time::timeout(Duration::from_secs(20), head(&mut c)).await else { return Ok(()) };
    let mut lines = top.split("\r\n");
    let first: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
    let lines: Vec<&str> = lines.collect();
    if !field(&lines, "proxy-authorization").is_some_and(|a| same(a.as_bytes(), word.as_bytes())) {
        return says(&mut c, "407 Proxy Authentication Required", "Proxy-Authenticate: Basic realm=\"Commonty\"\r\n", "").await;
    }
    let [how, to, _] = first[..] else { return says(&mut c, "400 Bad Request", "", "").await };
    let tunnel = how == "CONNECT";
    let (at, path) = match (tunnel, to.strip_prefix("http://")) {
        (true, _) => (to, ""),
        (false, Some(r)) => r.find(['/', '?']).map_or((r, ""), |i| r.split_at(i)),
        _ => return says(&mut c, "400 Bad Request", "", "").await,
    };
    let Some((host, port)) = place(at, 80) else { return says(&mut c, "400 Bad Request", "", "").await };
    let mut to = match dial(w, own, &host, port).await {
        Ok(s) => s,
        Err(No::Refused) => return says(&mut c, "403 Forbidden", "", "This page is not on this Wi-Fi or on the internet, so it was not opened.").await,
        Err(No::Nothing) => return says(&mut c, "502 Bad Gateway", "", "This page does not answer.").await,
    };
    if tunnel {
        c.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await?;
        to.write_all(&rest).await?;
        return tokio::io::copy_bidirectional(&mut c, &mut to).await.map(|_| ());
    }
    if field(&lines, "transfer-encoding").is_some() {
        return says(&mut c, "411 Length Required", "", "").await;
    }
    let length: u64 = field(&lines, "content-length").and_then(|n| n.parse().ok()).unwrap_or(0);
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    to.write_all(format!("{how} {path} HTTP/1.1\r\n{}", kept(&lines)).as_bytes()).await?;
    let (mut from, mut into) = c.split();
    let sends = async { tokio::io::copy(&mut (&rest[..]).chain(&mut from).take(length), &mut to).await };
    tokio::time::timeout(LASTS, sends).await??;
    let Some((top, rest)) = head(&mut to).await else { return says(&mut into, "502 Bad Gateway", "", "This page does not answer.").await };
    let mut lines = top.split("\r\n");
    let first = lines.next().unwrap_or("").to_string();
    let lines: Vec<&str> = lines.collect();
    if host.eq_ignore_ascii_case(FIRST) && port == 80 && own.page.get().is_none() {
        // where its first answer leads
        let to = field(&lines, "location").and_then(|l| l.strip_prefix("http://").map(|r| (r, 80)).or_else(|| l.strip_prefix("https://").map(|r| (r, 443))));
        let to = to.and_then(|(r, or)| place(r.split(['/', '?', '#']).next().unwrap_or(""), or));
        let at = match to { Some((h, _)) => resolved(w, &h).await, None => vec![] };
        if let Ok(w) = w.now() {
            own.answered(&w, &at);
        }
    }
    into.write_all(format!("{first}\r\n{}", kept(&lines)).as_bytes()).await?;
    into.write_all(&rest).await?;
    tokio::io::copy(&mut to, &mut into).await.map(|_| ())
}

fn getrandom(b: &mut [u8]) -> io::Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(b)
}

/// Passes on until the time is up or the computer is on another network, and
/// says which. `homes`: the networks the person's boxes stand in. `clock` is
/// this module's own but in a test
pub async fn serve(l: TcpListener, password: &str, homes: Vec<Net>, clock: impl Fn() -> Duration) -> &'static str {
    let Some(w) = wifi().map(Arc::new) else { return "no network" };
    let word: Arc<str> = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{password}"))).into();
    let own = Arc::new(Own { page: OnceLock::new(), homes });
    let (began, room) = (clock(), Arc::new(Semaphore::new(MOST)));
    let accepts = async {
        loop {
            let Ok(room) = room.clone().acquire_owned().await else { return };
            let Ok((c, _)) = l.accept().await else { continue };
            let (word, w, own) = (word.clone(), w.clone(), own.clone());
            tokio::spawn(async move {
                let _ = one(c, &word, &w, &own).await;
                drop(room);
            });
        }
    };
    let ends = async {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if clock().saturating_sub(began) >= LASTS {
                return "time";
            }
            // a lease that is renewed is the same network
            if wifi().is_none_or(|n| (&n.name, n.gateway) != (&w.name, w.gateway)) {
                return "another network";
            }
        }
    };
    tokio::select! { _ = accepts => "ended", why = ends => why }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_wifi() -> Wifi {
        let n = |a: &str, b| (a.parse().unwrap(), b);
        Wifi {
            name: "wifi0".into(),
            gateway: Some("192.168.7.1".parse().unwrap()),
            on_it: vec![n("192.168.7.50", 24), n("2a02:7::50", 64), n("fe80::5", 64)],
            // this computer's loopback, a private network of ours, a work VPN on
            // a public range, containers
            others: vec![n("127.0.0.1", 8), n("::1", 128), n("100.77.3.2", 32), n("203.1.112.9", 24), n("172.17.0.1", 16)],
        }
    }

    #[test]
    fn only_what_is_on_the_wifi_or_public() {
        let w = a_wifi();
        for a in ["192.168.7.1", "192.168.7.20", "2a02:7::1", "93.184.215.14", "1.1.1.1", "2606:2800::14", "::ffff:93.184.215.14"] {
            assert!(w.may(a.parse().unwrap()), "{a}");
        }
        for a in [
            "127.0.0.1", "127.9.9.9", "::1", "0.0.0.0", "::", "::ffff:127.0.0.1", "0.1.2.3", "255.255.255.255", "224.0.0.251", "ff02::fb",
            // its own, by either interface
            "192.168.7.50", "2a02:7::50", "::ffff:192.168.7.50", "203.1.112.9",
            // private networks: home's, ours, the VPN's, the containers'
            "192.168.1.1", "10.0.0.1", "100.77.3.9", "100.77.3.2", "203.1.112.20", "172.17.0.2", "fd00::1", "fe80::1", "169.254.169.254", "198.18.0.1",
        ] {
            assert!(!w.may(a.parse().unwrap()), "{a}");
        }
    }

    #[test]
    fn one_address_of_the_wifis_own_is_let_through_and_the_first_answer_says_which() {
        let (w, ip) = (a_wifi(), |a: &str| a.parse::<IpAddr>().unwrap());
        let own = || Own { page: OnceLock::new(), homes: vec![net("192.168.1.0/24").unwrap()] };
        for a in ["10.0.0.1", "172.20.0.1", "192.0.2.1"] {
            let o = own();
            assert!(!o.may(&w, ip(a)));
            o.answered(&w, &[ip(a), ip("10.0.0.2")]);
            assert!(o.may(&w, ip(a)) && !o.may(&w, ip("10.0.0.2")), "{a}");
            // a later answer
            o.answered(&w, &[ip("10.0.0.2")]);
            assert!(!o.may(&w, ip("10.0.0.2")));
        }
        // it became this computer's own meanwhile
        let (o, mut later) = (own(), w.clone());
        o.answered(&w, &[ip("10.0.0.1")]);
        later.on_it.push((ip("10.0.0.1"), 32));
        assert!(o.may(&w, ip("10.0.0.1")) && !o.may(&later, ip("10.0.0.1")));
        // home's, this computer's, ours, a VPN's, containers', and no hotel's
        for a in ["192.168.1.1", "192.168.7.50", "127.0.0.1", "100.77.3.9", "203.1.112.9", "172.17.0.2", "169.254.169.254", "fd00::1", "::1", "0.0.0.0", "192.0.2.2", "198.18.0.1"] {
            let o = own();
            o.answered(&w, &[ip(a)]);
            assert!(!o.may(&w, ip(a)), "{a}");
        }
        // it answered with a page that is anybody's, or with none: nothing more after that
        for with in [vec![ip("93.184.215.14")], vec![]] {
            let o = own();
            o.answered(&w, &with);
            o.answered(&w, &[ip("10.0.0.1")]);
            assert!(!o.may(&w, ip("10.0.0.1")));
        }
    }

    #[test]
    fn the_default_routes_are_read_as_the_system_writes_them() {
        let t = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                 tun0\t00000000\t0100080A\t0003\t0\t0\t50\t00000000\t0\t0\t0\n\
                 wifi0\t00000000\t0107A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
                 wifi0\t0007A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n\
                 wifi0\t00000000\t0107A8C0\t0003\t0\t0\t600\t00000080\t0\t0\t0\n";
        assert_eq!(defaults4(t), [("tun0".into(), "10.8.0.1".parse().unwrap(), 50), ("wifi0".into(), "192.168.7.1".parse().unwrap(), 600)]);
        let z = "0".repeat(32);
        let six = format!("{z} 00 {z} 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003    wifi0\n{z} 00 {z} 00 {z} ffffffff 00000001 00000000 00200200       lo\n");
        assert_eq!(defaults6(&six), [("wifi0".into(), "fe80::1".parse().unwrap(), 1024)]);
    }

    #[test]
    fn a_name_servers_answer_is_read_and_a_wrong_one_is_none() {
        let q = question([1, 2], "portal.hotel", 1).unwrap();
        let mut a = q.clone();
        (a[2], a[3], a[7]) = (0x81, 0x80, 2);
        // another name for it, then its address
        a.extend([0xc0, 12, 0, 5, 0, 1, 0, 0, 0, 9, 0, 4, 1, b'x', 0xc0, 19]);
        a.extend([1, b'x', 0xc0, 19, 0, 1, 0, 1, 0, 0, 0, 9, 0, 4, 192, 168, 7, 1]);
        assert_eq!(answered(&q, &a), Some(vec!["192.168.7.1".parse().unwrap()]));
        for cut in 0..a.len() {
            assert!(answered(&q, &a[..cut]).is_none(), "{cut}");
        }
        a[0] = 9;
        assert_eq!(answered(&q, &a), None);
        assert!(question([0, 0], "a..b", 1).is_none() && question([0, 0], &"a".repeat(64), 1).is_none());
    }

    #[test]
    fn what_is_between_the_window_and_us_stays_here() {
        let h = ["Host: a", "proxy-authorization: Basic x", "Proxy-Connection: keep-alive", "Connection: keep-alive", "Cookie: b"];
        assert_eq!(kept(&h), "Host: a\r\nCookie: b\r\nConnection: close\r\n\r\n");
        assert_eq!(place("[::1]:8080", 80), Some(("[::1]".into(), 8080)));
        assert_eq!(place("[::1]", 80), Some(("[::1]".into(), 80)));
        assert_eq!(place("a:b@c", 80), None);
    }

    // the time the computer slept is in it, as in the kernel's own uptime
    #[test]
    fn the_clock_goes_on_while_the_computer_sleeps() {
        let up: f64 = std::fs::read_to_string("/proc/uptime").unwrap().split(' ').next().unwrap().parse().unwrap();
        assert!((clock().as_secs_f64() - up).abs() < 5.0, "{:?} {up}", clock());
    }
}
