//! The one program on a box that touches the home it stands in
//! (docs/design/compute.md, Devices at home): it looks at what is there when
//! asked to, and connects to one device by its hardware address. It runs as
//! a user of its own that may reach private addresses only, holds no key and
//! no list, and answers the storage service alone, which has checked that
//! the asker is the box's owner and that the device is switched on.
//!
//! Everything a device says is read by bounded code and only shown: names
//! are cleaned, an address it gives must be its own.

use crate::home::{title, valid_mac, MOST_PORTS};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket as StdUdp};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket, UnixListener, UnixStream};

/// ports looked at on each device: printing, files, cameras, casting and the
/// pages devices commonly have
pub const PORTS: [u16; 30] = [
    22, 80, 139, 443, 445, 515, 548, 554, 631, 1883, 2049, 3389, 5000, 5001, 7000, 8000, 8006, 8008, 8009, 8080, 8081, 8096, 8123, 8200, 8443, 8554, 8888, 9000, 9100, 32400,
];
const CONNECT: Duration = Duration::from_millis(700);
const ANSWER: Duration = Duration::from_millis(1200);
const HOSTS_AT_ONCE: usize = 24;
const MOST_FOUND: usize = 254;
const MOST_PAGE: u64 = 64 << 10;

pub use crate::home::Found;

/// The home's network as this box is on it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lan {
    pub iface: String,
    pub me: Ipv4Addr,
    pub gateway: Ipv4Addr,
    pub net: Ipv4Addr,
    pub mask: u32,
}

impl Lan {
    fn holds(&self, a: Ipv4Addr) -> bool {
        u32::from(a) & self.mask == u32::from(self.net) && a != self.me
    }

    // at most the 254 addresses around this box
    fn addresses(&self) -> Vec<Ipv4Addr> {
        let mask = self.mask | 0xffff_ff00;
        let base = u32::from(self.me) & mask;
        (base + 1..base | !mask).map(Ipv4Addr::from).filter(|a| *a != self.me).collect()
    }
}

/// The interface of the default route, its gateway and its network, from
/// /proc/net/route. None on a network that is not a home's private one
pub fn lan_of(routes: &str) -> Option<(String, Ipv4Addr, Ipv4Addr, u32)> {
    let rows: Vec<(&str, u32, u32, u32, u32)> = routes
        .lines()
        .skip(1)
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let n = |i: usize| u32::from_str_radix(c.get(i)?, 16).ok().map(u32::from_be);
            Some((*c.first()?, n(1)?, n(2)?, n(7)?, c.get(6)?.parse().ok()?))
        })
        .collect();
    let (iface, _, gateway, _, _) = *rows.iter().filter(|r| r.1 == 0 && r.3 == 0 && r.2 != 0).min_by_key(|r| r.4)?;
    let (_, net, _, mask, _) = *rows.iter().find(|r| r.0 == iface && r.2 == 0 && r.3 != 0 && gateway & r.3 == r.1)?;
    Ipv4Addr::from(net).is_private().then(|| (iface.to_string(), gateway.into(), net.into(), mask))
}

/// The neighbours the kernel has heard, by address: /proc/net/arp
pub fn neighbours(arp: &str, iface: &str) -> BTreeMap<Ipv4Addr, String> {
    arp.lines()
        .skip(1)
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let flags = u32::from_str_radix(c.get(2)?.trim_start_matches("0x"), 16).ok()?;
            let mac = c.get(3)?.to_ascii_lowercase();
            (flags & 2 != 0 && c.get(5) == Some(&iface) && valid_mac(&mac)).then_some((c[0].parse().ok()?, mac))
        })
        .collect()
}

pub struct Home {
    /// where a device was last seen, by hardware address; a hint only
    seen: Mutex<BTreeMap<String, Ipv4Addr>>,
    state: Option<PathBuf>,
    look: tokio::sync::Mutex<()>,
    // the kernel's tables, and the ports looked at (others in tests)
    proc: PathBuf,
    ports: Vec<u16>,
}

// what a file holds, empty when there is none; one that cannot be read is said
fn read(f: &std::path::Path) -> Vec<u8> {
    match commonty_storage::kept::read(f) {
        Ok(b) => b.unwrap_or_default(),
        Err(e) => {
            eprintln!("home: {}: {e}", f.display());
            vec![]
        }
    }
}

impl Home {
    pub fn new(state: Option<PathBuf>) -> Arc<Home> {
        Home::with(state, "/proc/net".into(), PORTS.to_vec())
    }

    /// The same with the kernel's tables read from `proc`, for the tests
    pub fn with(state: Option<PathBuf>, proc: PathBuf, ports: Vec<u16>) -> Arc<Home> {
        // where each was at the last look: looked for again when it is not known
        let seen = state.as_ref().map(|f| read(f)).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Arc::new(Home { seen: Mutex::new(seen), state, look: Default::default(), proc, ports })
    }

    fn lan(&self) -> Option<Lan> {
        let (iface, gateway, net, mask) = lan_of(&String::from_utf8_lossy(&read(&self.proc.join("route"))))?;
        // the address this box has on it: what it would send from
        let s = StdUdp::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        s.connect((gateway, 9)).ok()?;
        let IpAddr::V4(me) = s.local_addr().ok()?.ip() else { return None };
        (u32::from(me) & mask == u32::from(net)).then_some(Lan { iface, me, gateway, net, mask })
    }

    fn heard(&self, lan: &Lan) -> BTreeMap<Ipv4Addr, String> {
        neighbours(&String::from_utf8_lossy(&read(&self.proc.join("arp"))), &lan.iface).into_iter().filter(|(a, _)| lan.holds(*a)).collect()
    }

    /// Looks at the home once: who answers at its addresses, what each says
    /// it is, and which of `PORTS` it has open. One look at a time
    pub async fn scan(self: &Arc<Self>) -> Result<Vec<Found>, String> {
        let Ok(_one) = self.look.try_lock() else { return Err("already scanning".into()) };
        let lan = self.lan().ok_or("this box is on no home network")?;
        // one empty datagram each makes the kernel ask who has the address
        let ask = UdpSocket::bind((lan.me, 0)).await.map_err(|e| e.to_string())?;
        for _ in 0..2 {
            let heard = self.heard(&lan);
            for a in lan.addresses().into_iter().filter(|a| !heard.contains_key(a)) {
                let _ = ask.send_to(&[], (a, 9)).await;
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            tokio::time::sleep(ANSWER).await;
        }
        // one row a device, at its lowest address
        let mut devices: BTreeMap<String, Ipv4Addr> = BTreeMap::new();
        for (a, mac) in self.heard(&lan) {
            devices.entry(mac).or_insert(a);
        }
        {
            let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            *seen = devices.clone();
            if let Some(f) = &self.state {
                let tmp = f.with_extension("new");
                if let Err(e) = std::fs::write(&tmp, serde_json::to_vec(&*seen).unwrap_or_default()).and_then(|_| std::fs::rename(&tmp, f)) {
                    eprintln!("home: where devices are not kept: {e}");
                }
            }
        }
        let at_once = Arc::new(tokio::sync::Semaphore::new(HOSTS_AT_ONCE));
        let mut tasks = tokio::task::JoinSet::new();
        for (mac, a) in devices.into_iter().take(MOST_FOUND) {
            let (me, at_once, router) = (self.clone(), at_once.clone(), a == lan.gateway);
            tasks.spawn(async move {
                let _one = at_once.acquire_owned().await.ok()?;
                Some(me.meet(mac, a, router).await)
            });
        }
        let mut out: Vec<Found> = vec![];
        while let Some(f) = tasks.join_next().await {
            out.extend(f.ok().flatten());
        }
        out.sort_by_key(|a| (a.title.to_lowercase(), a.address));
        Ok(out)
    }

    async fn meet(&self, mac: String, a: Ipv4Addr, router: bool) -> Found {
        let mut tries = tokio::task::JoinSet::new();
        for p in self.ports.clone() {
            tries.spawn(async move { matches!(tokio::time::timeout(CONNECT, TcpStream::connect((a, p))).await, Ok(Ok(_))).then_some(p) });
        }
        let open = async {
            let mut open = BTreeSet::new();
            while let Some(p) = tries.join_next().await {
                open.extend(p.ok().flatten());
            }
            open
        };
        let (open, said, about) = tokio::join!(open, ask_mdns(a, 5353), ask_ssdp(a, 1900));
        let mut ports: Vec<u16> = open.into_iter().chain(said.ports.iter().copied()).collect::<BTreeSet<_>>().into_iter().collect();
        ports.truncate(MOST_PORTS);
        Found { kind: kind_of(router, &said, &about, &ports).into(), title: title(if said.title.is_empty() { &about.name } else { &said.title }), maker: title(&about.maker), mac, address: a, ports }
    }

    /// A connection to `port` of the device with this hardware address, and
    /// of no other: before a byte goes either way, the kernel must have
    /// heard the address connected to from that very device
    pub async fn open(&self, mac: &str, port: u16) -> Result<TcpStream, String> {
        if !valid_mac(mac) || port == 0 {
            return Err("which device".into());
        }
        let lan = self.lan().ok_or("this box is on no home network")?;
        let last = self.seen.lock().unwrap_or_else(|e| e.into_inner()).get(mac).copied();
        let others = self.heard(&lan).into_iter().filter(|(_, m)| m == mac).map(|(a, _)| a);
        let at: BTreeSet<Ipv4Addr> = last.into_iter().chain(others).filter(|a| lan.holds(*a)).collect();
        for a in at {
            let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(4), TcpStream::connect((a, port))).await else { continue };
            if self.heard(&lan).get(&a).is_some_and(|m| m == mac) {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
        }
        Err("not found at home".into())
    }

    /// Answers the storage service: one line of JSON asks, one line answers;
    /// after `{"ok":true}` to an open the bytes are the device's
    pub async fn serve(self: Arc<Self>, l: UnixListener) {
        let at_once = Arc::new(tokio::sync::Semaphore::new(128));
        loop {
            let Ok((s, _)) = l.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let Ok(permit) = at_once.clone().try_acquire_owned() else { continue };
            let me = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                me.one(s).await;
            });
        }
    }

    async fn one(self: Arc<Self>, mut s: UnixStream) {
        let Ok(Ok(line)) = tokio::time::timeout(Duration::from_secs(5), read_line(&mut s, 1024)).await else { return };
        let say = |v: serde_json::Value| format!("{v}\n");
        match serde_json::from_slice::<Ask>(&line) {
            Ok(Ask::Scan) => {
                let v = match self.scan().await {
                    Ok(found) => serde_json::json!({ "found": found }),
                    Err(e) => serde_json::json!({ "error": e }),
                };
                let _ = s.write_all(say(v).as_bytes()).await;
            }
            Ok(Ask::Open { mac, port }) => match self.open(&mac, port).await {
                Ok(mut there) => {
                    if s.write_all(say(serde_json::json!({ "ok": true })).as_bytes()).await.is_ok() {
                        let _ = tokio::io::copy_bidirectional(&mut s, &mut there).await;
                    }
                }
                Err(e) => {
                    let _ = s.write_all(say(serde_json::json!({ "error": e })).as_bytes()).await;
                }
            },
            Err(_) => {
                let _ = s.write_all(say(serde_json::json!({ "error": "not an ask" })).as_bytes()).await;
            }
        }
    }
}

/// What the storage service asks
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum Ask {
    Scan,
    Open { mac: String, port: u16 },
}

/// One line, its end not in it: read a byte at a time, since what follows
/// it is not ours
pub async fn read_line(s: &mut UnixStream, most: usize) -> std::io::Result<Vec<u8>> {
    let mut out = vec![];
    loop {
        match s.read_u8().await? {
            b'\n' => return Ok(out),
            _ if out.len() >= most => return Err(std::io::ErrorKind::InvalidData.into()),
            b => out.push(b),
        }
    }
}

/// The program's `open`, asked over its socket
pub async fn dial(socket: &Path, mac: &str, port: u16) -> Result<UnixStream, String> {
    let mut s = UnixStream::connect(socket).await.map_err(|_| "this box does not reach its home".to_string())?;
    let ask = serde_json::to_string(&Ask::Open { mac: mac.into(), port }).map_err(|e| e.to_string())?;
    s.write_all(format!("{ask}\n").as_bytes()).await.map_err(|e| e.to_string())?;
    let line = tokio::time::timeout(Duration::from_secs(15), read_line(&mut s, 1024)).await.map_err(|_| "the device did not answer")?.map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_slice(&line).map_err(|e| e.to_string())?;
    if v["ok"] == true { Ok(s) } else { Err(v["error"].as_str().unwrap_or("not reached").into()) }
}

// ---- what a device says of itself ----

/// What a device's own answers to DNS questions say (RFC 6762, asked of it
/// alone, so nothing need be let in through the box's firewall)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub title: String,
    pub services: BTreeSet<String>,
    pub ports: BTreeSet<u16>,
}

// asked for by name, and each device is asked for its whole list too
const SERVICES: [&str; 12] = [
    "_ipp._tcp", "_printer._tcp", "_pdl-datastream._tcp", "_smb._tcp", "_nfs._tcp", "_afpovertcp._tcp", "_rtsp._tcp", "_axis-video._tcp", "_googlecast._tcp", "_airplay._tcp",
    "_androidtvremote2._tcp", "_http._tcp",
];

fn questions() -> Vec<u8> {
    let names: Vec<String> = std::iter::once("_services._dns-sd._udp".to_string()).chain(SERVICES.map(String::from)).collect();
    let mut b = vec![0, 0, 0, 0];
    b.extend((names.len() as u16).to_be_bytes());
    b.extend([0; 6]);
    for n in names {
        for l in n.split('.').chain(["local"]) {
            b.push(l.len() as u8);
            b.extend(l.as_bytes());
        }
        // a pointer, to be answered to the asker alone
        b.extend([0, 0, 12, 0x80, 1]);
    }
    b
}

// a name's labels and where it ends; pointers go back only, so it ends
fn name_at(b: &[u8], mut at: usize) -> Option<(Vec<String>, usize)> {
    let mut out = vec![];
    let mut end = None;
    let mut least = at;
    loop {
        let n = *b.get(at)? as usize;
        match n {
            0 => return Some((out, end.unwrap_or(at + 1))),
            1..=63 => {
                out.push(String::from_utf8_lossy(b.get(at + 1..at + 1 + n)?).into_owned());
                if out.len() > 32 {
                    return None;
                }
                at += 1 + n;
            }
            192.. => {
                let to = (n & 63) << 8 | *b.get(at + 1)? as usize;
                if to >= least {
                    return None;
                }
                end.get_or_insert(at + 2);
                least = to;
                at = to;
            }
            _ => return None,
        }
    }
}

/// Reads one answer into `said`; what does not read is passed over
pub fn read_mdns(b: &[u8], said: &mut Said) -> Option<()> {
    let n = |i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]));
    if n(2)? & 0x8000 == 0 {
        return None;
    }
    let mut at = 12;
    for _ in 0..n(4)? {
        at = name_at(b, at)?.1 + 4;
    }
    let records = n(6)? as usize + n(8)? as usize + n(10)? as usize;
    let service = |l: &[String]| (l.len() >= 3 && l[0].starts_with('_') && l[1].starts_with('_')).then(|| format!("{}.{}", l[0], l[1]).to_ascii_lowercase());
    let mut best = 0;
    for _ in 0..records.min(256) {
        let (owner, next) = name_at(b, at)?;
        let (kind, len) = (n(next)?, n(next + 8)? as usize);
        let data = next + 10;
        at = data + len;
        let body = b.get(data..at)?;
        // the best name wins: what the maker or the owner called it (a
        // text's `fn` or `ty`), else the name one of its services goes by
        let mut call = |rank: u8, t: &str| {
            let t = title(t);
            if rank > best && !t.is_empty() {
                best = rank;
                said.title = t;
            }
        };
        match kind {
            12 => {
                let (to, _) = name_at(b, data)?;
                if owner.first().is_some_and(|l| l == "_services") {
                    said.services.extend(service(&to));
                } else if let Some(s) = service(&owner) {
                    said.services.insert(s);
                    if to.len() > owner.len() {
                        call(1, &to[0]);
                    }
                }
            }
            33 if len >= 7 && owner.get(2).is_some_and(|p| p == "_tcp") => {
                said.services.extend(service(owner.get(1..)?));
                let port = n(data + 4)?;
                if port != 0 && said.ports.len() < MOST_PORTS {
                    said.ports.insert(port);
                }
            }
            16 => {
                let mut i = 0;
                while let Some(l) = body.get(i).map(|l| *l as usize) {
                    let Some(t) = body.get(i + 1..i + 1 + l) else { break };
                    let t = String::from_utf8_lossy(t);
                    match t.split_once('=') {
                        Some(("fn", v)) => call(3, v),
                        Some(("ty", v)) => call(2, v),
                        _ => {}
                    }
                    i += 1 + l;
                }
            }
            _ => {}
        }
    }
    Some(())
}

async fn ask_mdns(a: Ipv4Addr, port: u16) -> Said {
    let mut said = Said::default();
    let talk = async {
        let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
        s.connect((a, port)).await.ok()?;
        s.send(&questions()).await.ok()?;
        let mut b = vec![0; 9000];
        for _ in 0..16 {
            let n = s.recv(&mut b).await.ok()?;
            read_mdns(&b[..n], &mut said);
        }
        Some(())
    };
    let _ = tokio::time::timeout(ANSWER, talk).await;
    said
}

/// What a device's UPnP description says
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub name: String,
    pub maker: String,
    pub device: String,
}

fn tag(text: &str, name: &str) -> String {
    let inner = text.split_once(&format!("<{name}>")).and_then(|(_, r)| r.split_once(&format!("</{name}>"))).map_or("", |(t, _)| t);
    let plain = inner.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&");
    title(&plain)
}

pub fn read_about(xml: &str) -> About {
    About { name: tag(xml, "friendlyName"), maker: tag(xml, "manufacturer"), device: tag(xml, "deviceType") }
}

/// Where an answer says its description is: only on the device that answered
pub fn described_at(answer: &str, from: Ipv4Addr) -> Option<(SocketAddr, String)> {
    let at = answer.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case("location"))?.1.trim();
    let (host, path) = at.strip_prefix("http://")?.split_once('/')?;
    let to: SocketAddr = if host.contains(':') { host.parse().ok()? } else { (host.parse::<Ipv4Addr>().ok()?, 80).into() };
    let fit = path.len() <= 512 && path.bytes().all(|b| b.is_ascii_graphic());
    (to.ip() == IpAddr::V4(from) && fit).then(|| (to, format!("/{path}")))
}

async fn ask_ssdp(a: Ipv4Addr, port: u16) -> About {
    let talk = async {
        let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
        s.connect((a, port)).await.ok()?;
        s.send(format!("M-SEARCH * HTTP/1.1\r\nHOST: {a}:{port}\r\nMAN: \"ssdp:discover\"\r\nST: upnp:rootdevice\r\n\r\n").as_bytes()).await.ok()?;
        let mut b = vec![0; 2048];
        let n = s.recv(&mut b).await.ok()?;
        let (to, path) = described_at(&String::from_utf8_lossy(&b[..n]), a)?;
        let mut c = TcpStream::connect(to).await.ok()?;
        c.write_all(format!("GET {path} HTTP/1.0\r\nHost: {to}\r\nConnection: close\r\n\r\n").as_bytes()).await.ok()?;
        let mut page = vec![];
        c.take(MOST_PAGE).read_to_end(&mut page).await.ok()?;
        Some(read_about(&String::from_utf8_lossy(&page)))
    };
    tokio::time::timeout(ANSWER * 2, talk).await.ok().flatten().unwrap_or_default()
}

/// What a device is, by what it offers: a guess for its icon, which gives
/// it nothing
pub fn kind_of(router: bool, said: &Said, about: &About, ports: &[u16]) -> &'static str {
    let offers = |s: &[&str]| s.iter().any(|s| said.services.contains(*s));
    let open = |p: &[u16]| p.iter().any(|p| ports.contains(p));
    if router || about.device.contains("InternetGateway") {
        "router"
    } else if offers(&["_ipp._tcp", "_printer._tcp", "_pdl-datastream._tcp"]) || about.device.contains(":Printer:") || open(&[515, 631, 9100]) {
        "printer"
    } else if offers(&["_rtsp._tcp", "_axis-video._tcp"]) || open(&[554, 8554]) {
        "camera"
    } else if offers(&["_googlecast._tcp", "_airplay._tcp", "_androidtvremote2._tcp"]) || about.device.contains("MediaRenderer") || open(&[8008, 8009]) {
        "tv"
    } else if offers(&["_smb._tcp", "_nfs._tcp", "_afpovertcp._tcp"]) || about.device.contains("MediaServer") || open(&[445, 548, 2049]) {
        "nas"
    } else {
        "other"
    }
}
