//! How this device joins the private networks a router carries, and the ports
//! forwarded from it (docs/design/compute.md, Networking), for the app and for
//! the service that runs while it is locked (docs/design/network-locked.md).
//! Each network is joined in one of two ways:
//! - in the app (the default, no permission): an own network stack, with ports
//!   forwarded from this computer to names on the networks;
//! - through the system (asked for, and approved): an interface per network
//!   on Linux, made by a helper the person approves (polkit), then opened
//!   unprivileged; Android's VpnService, one interface for all of them.

pub mod drive;
// the service, on Linux and Android so far (docs/design/network-locked.md, Releases)
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod door;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod given;
#[cfg(target_os = "linux")]
pub mod limits;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod own;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod service;
#[cfg(target_os = "linux")]
pub mod notice;
#[cfg(target_os = "linux")]
pub mod signin;
#[cfg(target_os = "linux")]
pub mod way_out;

use commonty_network::addr::NetId;
use commonty_network::userspace::Stack;
use commonty_network::Router;
use commonty_storage::kept;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SETTINGS_FILE: &str = "network.json";
/// forwarded ports, at most
pub const MOST_FORWARDS: usize = 32;

/// A port on this computer, its connections and its datagrams, carried to a
/// name on a network
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forward {
    /// `name.internal` or `name.owner.internal`, as the networks answer it
    pub name: String,
    pub port: u16,
    /// the port on 127.0.0.1
    pub local: u16,
}

/// What the person chose, kept beside the records
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// through the system: approved once, asked again only if refused
    #[serde(default)]
    pub system: bool,
    #[serde(default)]
    pub forwards: Vec<Forward>,
}

impl Settings {
    /// What is kept in `dir`: damaged, it is kept beside and begun anew; an
    /// error when it cannot be read now, and is not to be written over
    pub fn read(dir: &Path) -> std::io::Result<Settings> {
        let f = dir.join(SETTINGS_FILE);
        let Some(b) = kept::read(&f)? else { return Ok(Settings::default()) };
        match serde_json::from_slice(&b) {
            Ok(s) => Ok(s),
            Err(e) => {
                eprintln!("network: the forwards are damaged ({e}), kept beside: {:?}", kept::set_aside(&f, &b)?);
                Ok(Settings::default())
            }
        }
    }

    pub(crate) fn write(&self, dir: &Path) -> Result<(), String> {
        let b = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        kept::write(&dir.join(SETTINGS_FILE), &b).map_err(|e| e.to_string())
    }
}

/// A forward's name: letters, digits, '-' and '.', ending `.internal`
pub fn forward_name_ok(n: &str) -> bool {
    n.len() <= 200
        && n.strip_suffix(".internal").is_some_and(|h| {
            !h.is_empty() && h.split('.').all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Proto {
    Tcp,
    Udp,
}

const BOTH: [Proto; 2] = [Proto::Tcp, Proto::Udp];

// one half of a forward: its port on 127.0.0.1
type Half = (u16, Proto);

enum Bound {
    Tcp(std::net::TcpListener),
    Udp(std::net::UdpSocket),
}

impl Bound {
    fn to((port, proto): Half) -> std::io::Result<Bound> {
        Ok(match proto {
            Proto::Tcp => Bound::Tcp(std::net::TcpListener::bind(("127.0.0.1", port))?),
            Proto::Udp => Bound::Udp(std::net::UdpSocket::bind(("127.0.0.1", port))?),
        })
    }
}

// a port free for both, picked by the system: one free for connections can
// be another program's for datagrams
fn free_port() -> Result<(u16, [Bound; 2]), String> {
    let mut why = String::new();
    for _ in 0..32 {
        let tcp = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        let port = tcp.local_addr().map_err(|e| e.to_string())?.port();
        match Bound::to((port, Proto::Udp)) {
            Ok(udp) => return Ok((port, [Bound::Tcp(tcp), udp])),
            Err(e) => why = e.to_string(),
        }
    }
    Err(why)
}

/// How this device is on one network now
#[derive(Debug)]
pub enum Joined {
    InApp,
    System(String, Held),
}

/// What carries a network's packets for the system where this app does so
/// itself (Windows): it ends when this goes, and the adapter with it
#[derive(Debug, Default)]
pub struct Held(Option<tokio::task::AbortHandle>);

impl Held {
    fn over(&self) -> bool {
        self.0.as_ref().is_some_and(|t| t.is_finished())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(t) = &self.0 {
            t.abort();
        }
    }
}

// each (network, node) joined, how, and its in-app stack
type JoinedMap = Arc<Mutex<BTreeMap<(NetId, String), (Joined, Option<Arc<Stack>>)>>>;

/// The networks joined, by a router's transport, and the forwards
#[derive(Default)]
pub struct Joins {
    // each (network, node) joined, and how
    joined: JoinedMap,
    // the forwards listening now
    listening: Arc<Mutex<BTreeMap<Half, tokio::task::JoinHandle<()>>>>,
    // each forward's port, bound when it was made (or at start) and held
    // until its task takes it: never let go and bound again by number
    held: Arc<Mutex<BTreeMap<Half, Bound>>>,
    // forwards that could not take their port, and why
    down: Arc<Mutex<BTreeMap<Half, String>>>,
    // the person's choices (the same as on disk)
    settings: Arc<Mutex<Settings>>,
    dir: Mutex<Option<PathBuf>>,
    // an interface is only opened, never asked for: whoever can ask the
    // person makes it
    opens_only: bool,
    // the device's one way through the system is the locked network's
    app_only: Arc<AtomicBool>,
}

impl Joins {
    /// For a program that cannot ask the person: it is on a network through
    /// the system from when the app has made the interface
    pub fn made_by_others() -> Joins {
        Joins { opens_only: true, ..Joins::default() }
    }

    /// A phone has one VPN at a time. While the locked network's service has
    /// it, whatever this app is on itself is in the app alone, an
    /// organisation's network above all; the person's choice is kept
    pub fn in_app_only(&self, only: bool) {
        if self.app_only.swap(only, SeqCst) != only {
            // joined again the way that is left
            self.joined.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    /// What is kept in `dir`, and the saved forwards' ports taken now
    pub fn open(&self, dir: &Path) {
        let s = match Settings::read(dir) {
            Ok(s) => s,
            // left as it is: this run's choices are held in memory alone
            Err(e) => return eprintln!("network: the forwards are not read: {e}"),
        };
        for f in &s.forwards {
            self.take_port(f.local);
        }
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = s;
        *self.dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
    }

    /// Every network let go, and what listens for the forwards with them
    pub fn leave(&self) {
        self.joined.lock().unwrap_or_else(|e| e.into_inner()).clear();
        for (_, h) in std::mem::take(&mut *self.listening.lock().unwrap_or_else(|e| e.into_inner())) {
            h.abort();
        }
    }

    /// This device kept on the router's networks as the person chose, until
    /// the task ends
    pub fn keep(&self, router: Arc<Router>) -> impl std::future::Future<Output = ()> + Send + 'static {
        let (joined, listening, settings) = (self.joined.clone(), self.listening.clone(), self.settings.clone());
        let ports = Ports { held: self.held.clone(), down: self.down.clone() };
        let (opens_only, app_only) = (self.opens_only, self.app_only.clone());
        async move {
            loop {
                keep_joined(&router, &joined, &listening, &settings, &ports, opens_only, &app_only).await;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }

    // binds a saved forward's port and holds it; one that cannot is down
    fn take_port(&self, local: u16) {
        for half in BOTH.map(|p| (local, p)) {
            match Bound::to(half) {
                Ok(b) => {
                    self.held.lock().unwrap_or_else(|e| e.into_inner()).insert(half, b);
                    self.down.lock().unwrap_or_else(|e| e.into_inner()).remove(&half);
                }
                Err(e) => {
                    self.down.lock().unwrap_or_else(|e| e.into_inner()).insert(half, e.to_string());
                }
            }
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn save(&self, s: Settings) -> Result<(), String> {
        if let Some(dir) = self.dir.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            s.write(dir)?;
        }
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = s;
        Ok(())
    }

    /// Adds a forward: a free port on 127.0.0.1 is picked
    pub fn forward(&self, name: &str, port: u16) -> Result<Forward, String> {
        self.forward_at(name, port, None)
    }

    /// The same on `local`, the port it had with another program of
    /// Commonty's; down, and said so, while that is not free
    pub fn forward_at(&self, name: &str, port: u16, local: Option<u16>) -> Result<Forward, String> {
        if !forward_name_ok(name) || port == 0 {
            return Err("a forward is a name ending .internal and a port".into());
        }
        let mut s = self.settings();
        if let Some(f) = s.forwards.iter().find(|f| f.name == name && f.port == port) {
            return Ok(f.clone());
        }
        if s.forwards.len() >= MOST_FORWARDS {
            return Err("too many forwards".into());
        }
        if let Some(local) = local {
            if local < 1024 || s.forwards.iter().any(|f| f.local == local) {
                return Err("that port is taken".into());
            }
            let f = Forward { name: name.into(), port, local };
            s.forwards.push(f.clone());
            self.save(s)?;
            self.take_port(local);
            return Ok(f);
        }
        let (local, bound) = free_port()?;
        let f = Forward { name: name.into(), port, local };
        s.forwards.push(f.clone());
        self.save(s)?;
        self.held.lock().unwrap_or_else(|e| e.into_inner()).extend(BOTH.map(|p| (local, p)).into_iter().zip(bound));
        Ok(f)
    }

    /// The in-app stack whose network answers `name`, and the address
    pub fn reach(&self, name: &str) -> Option<(Arc<Stack>, std::net::IpAddr)> {
        let stacks: Vec<Arc<Stack>> = self.joined.lock().unwrap_or_else(|e| e.into_inner()).values().filter_map(|(_, st)| st.clone()).collect();
        stacks.iter().find_map(|st| st.resolve(name).map(|ip| (st.clone(), ip)))
    }

    pub fn unforward(&self, local: u16) -> Result<(), String> {
        let mut s = self.settings();
        s.forwards.retain(|f| f.local != local);
        for half in BOTH.map(|p| (local, p)) {
            if let Some(h) = self.listening.lock().unwrap_or_else(|e| e.into_inner()).remove(&half) {
                h.abort();
            }
            self.held.lock().unwrap_or_else(|e| e.into_inner()).remove(&half);
            self.down.lock().unwrap_or_else(|e| e.into_inner()).remove(&half);
        }
        self.save(s)
    }

    /// Through the system or in the app, from now on
    pub fn set_system(&self, on: bool) -> Result<(), String> {
        let mut s = self.settings();
        s.system = on;
        self.save(s)?;
        #[cfg(windows)]
        system::ask_again();
        // joined again the chosen way
        self.joined.lock().unwrap_or_else(|e| e.into_inner()).clear();
        Ok(())
    }

    /// What the window shows: each network this device is on, its own name
    /// and addresses there, the others on it, and how it is joined
    pub fn status(&self, router: Option<&Arc<Router>>) -> Value {
        let s = self.settings();
        let joined = self.joined.lock().unwrap_or_else(|e| e.into_inner());
        let nets: Vec<Value> = router
            .map(|r| {
                let all = r.networks();
                r.local_nodes()
                    .into_iter()
                    .filter_map(|(id, node)| {
                        let n = all.iter().find(|n| n.id == id)?;
                        let me = n.nodes.iter().find(|x| x.key() == node)?;
                        let how = match joined.get(&(id, node.clone())).map(|j| &j.0) {
                            Some(Joined::System(i, _)) => json!({ "system": i }),
                            Some(Joined::InApp) => json!("app"),
                            None => Value::Null,
                        };
                        Some(json!({
                            "id": hex::encode(id.0), "label": n.label, "kind": format!("{:?}", n.kind).to_lowercase(),
                            "me": node, "v6": me.v6.to_string(), "v4": me.v4.map(|a| a.to_string()),
                            "joined": how,
                            "nodes": n.nodes.iter().filter(|x| x.key() != node).map(|x| json!({
                                "name": format!("{}.internal", x.key()), "hosted": x.hosted,
                                "v6": x.v6.to_string(), "v4": x.v4.map(|a| a.to_string()), "connected": r.connected(&x.carrier),
                            })).collect::<Vec<_>>(),
                        }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let down = self.down.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let up: Vec<Half> = self.listening.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect();
        let forwards: Vec<Value> = s
            .forwards
            .iter()
            .map(|f| {
                let state = |half: Half| match down.get(&half) {
                    Some(e) => json!({ "down": e }),
                    None if up.contains(&half) => json!("up"),
                    None => json!("waiting"),
                };
                json!({ "name": f.name, "port": f.port, "local": f.local, "state": state((f.local, Proto::Tcp)), "udp": state((f.local, Proto::Udp)) })
            })
            .collect();
        #[cfg(windows)]
        let anothers = system::anothers();
        #[cfg(not(windows))]
        let anothers = false;
        json!({ "networks": nets, "forwards": forwards, "system": s.system, "systemOffered": system_offered(), "appOnly": self.app_only.load(SeqCst), "systemAnothers": anothers })
    }
}

/// What Android does for this program, the app or its service: the VPN
/// interface and the service itself are the system's to give (Vpn.kt)
#[cfg(target_os = "android")]
#[derive(Clone, Copy)]
pub struct Phone {
    /// the descriptor of an interface for a configuration
    pub start: fn(&str) -> Option<i32>,
    pub stop: fn(),
    /// whether the person has allowed Commonty the phone's VPN
    pub allowed: fn() -> bool,
    /// asks them, with the system's own dialog
    pub ask: fn() -> bool,
    /// starts the service: its folder, its socket and the app's release
    pub serve: fn(&Path, &Path, &str) -> Result<(), String>,
    /// a question for a name asked where the phone itself would, on the
    /// network it is on; None: nobody answered. It waits
    pub names: fn(&[u8]) -> Option<Vec<u8>>,
    /// the service itself, which can ask nobody
    pub service: bool,
}

#[cfg(target_os = "android")]
static PHONE: std::sync::OnceLock<Phone> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub fn set_phone(p: Phone) {
    let _ = PHONE.set(p);
}

#[cfg(target_os = "android")]
fn phone() -> Option<Phone> {
    PHONE.get().copied()
}

/// One connection to `to` through `stack`, carried between `from` and
/// `into` (the other end's halves) until either side closes: nothing
/// listens for it and nothing is kept after it. Plain reads and writes both
/// ways, never splice, which can hold what came until more comes
pub fn carry(rt: &tokio::runtime::Handle, stack: &Stack, to: std::net::SocketAddr, mut from: Box<dyn Read + Send>, mut into: Box<dyn Write + Send>) {
    let Some((up, mut down)) = rt.block_on(stack.open(to)) else { return };
    let upward = std::thread::spawn(move || {
        let mut b = vec![0u8; 16384];
        while let Ok(n) = from.read(&mut b) {
            if n == 0 || up.blocking_send(b[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    while let Some(b) = down.blocking_recv() {
        if into.write_all(&b).and_then(|_| into.flush()).is_err() {
            break;
        }
    }
    // the other side told the end; its reads end and it closes, ending ours
    drop(into);
    let _ = upward.join();
}

/// Whether this device can join through the system
pub fn system_offered() -> bool {
    cfg!(any(target_os = "linux", target_os = "android", windows))
}

// the forwards' held ports, and those down
struct Ports {
    held: Arc<Mutex<BTreeMap<Half, Bound>>>,
    down: Arc<Mutex<BTreeMap<Half, String>>>,
}

impl Ports {
    // the port held for a forward; one whose task ended is bound again, and
    // a port it cannot have is down with why
    fn take(&self, half: Half) -> Option<Bound> {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner()).remove(&half);
        let b = held.map_or_else(|| Bound::to(half), Ok).and_then(|b| {
            match &b {
                Bound::Tcp(l) => l.set_nonblocking(true)?,
                Bound::Udp(s) => s.set_nonblocking(true)?,
            }
            Ok(b)
        });
        match b {
            Ok(b) => {
                self.down.lock().unwrap_or_else(|e| e.into_inner()).remove(&half);
                Some(b)
            }
            Err(e) => {
                self.down.lock().unwrap_or_else(|e| e.into_inner()).insert(half, e.to_string());
                None
            }
        }
    }
}

// each network this device is on joined (and those it left let go), and
// every forward listening once its name answers
async fn keep_joined(
    router: &Arc<Router>,
    joined: &JoinedMap,
    listening: &Arc<Mutex<BTreeMap<Half, tokio::task::JoinHandle<()>>>>,
    settings: &Arc<Mutex<Settings>>,
    ports: &Ports,
    opens_only: bool,
    app_only: &AtomicBool,
) {
    let s = settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let system = s.system && !app_only.load(SeqCst);
    let local: Vec<(NetId, String)> = router.local_nodes();
    joined.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, (how, _)| {
        // one that ended by itself is joined anew, and one in the app only
        // for want of an interface once that is there
        let made = opens_only && system && matches!(how, Joined::InApp) && system::made(router, &k.0, &k.1);
        local.contains(k) && !made && !matches!(how, Joined::System(_, h) if h.over() || !system)
    });
    let missing: Vec<(NetId, String)> = {
        let j = joined.lock().unwrap_or_else(|e| e.into_inner());
        local.iter().filter(|k| !j.contains_key(*k)).cloned().collect()
    };
    for (id, node) in missing {
        let how = if system && (!opens_only || system::made(router, &id, &node)) { system::join(router, &id, &node).await } else { None };
        let entry = match how {
            Some((iface, held)) => (Joined::System(iface, held), None),
            None => {
                let Some(port) = router.attach(&id, &node) else { continue };
                (Joined::InApp, Stack::start(router.clone(), port))
            }
        };
        joined.lock().unwrap_or_else(|e| e.into_inner()).insert((id, node), entry);
    }
    // forwards go through the app's own stack, whichever way it is joined
    // otherwise: the network whose names answer the name
    let stacks: Vec<Arc<Stack>> = joined.lock().unwrap_or_else(|e| e.into_inner()).values().filter_map(|(_, st)| st.clone()).collect();
    let wanted: Vec<u16> = s.forwards.iter().map(|f| f.local).collect();
    listening.lock().unwrap_or_else(|e| e.into_inner()).retain(|(p, _), h| {
        let keep = wanted.contains(p) && !h.is_finished();
        if !keep {
            h.abort();
        }
        keep
    });
    for f in s.forwards {
        // the network's names are whole, `.internal` and all (dns.rs)
        let Some((stack, ip)) = stacks.iter().find_map(|st| st.resolve(&f.name).map(|ip| (st.clone(), ip))) else { continue };
        let to = (ip, f.port).into();
        for half in BOTH.map(|p| (f.local, p)) {
            if listening.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&half) {
                continue;
            }
            let h = match ports.take(half) {
                Some(Bound::Tcp(l)) => tokio::net::TcpListener::from_std(l).map(|l| tokio::spawn(stack.clone().forward(l, to))),
                Some(Bound::Udp(s)) => tokio::net::UdpSocket::from_std(s).map(|s| tokio::spawn(stack.clone().forward_udp(s, to))),
                None => continue,
            };
            // the runtime took none: tried again at the next turn
            let Ok(h) = h else { continue };
            listening.lock().unwrap_or_else(|e| e.into_inner()).insert(half, h);
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;

    /// The interface's name for a network, from a hash of its whole id
    pub fn iface(id: &NetId) -> String {
        commonty_network::tun::iface_name(id)
    }

    // whether the interface is there for this very node
    pub fn made(router: &Router, id: &NetId, node: &str) -> bool {
        router.networks().iter().find(|n| n.id == *id).and_then(|n| n.nodes.iter().find(|x| x.key() == node).map(|x| x.v6)).is_some_and(|v6| carries(id, v6))
    }

    /// The interface made by the helper, approved by the person (pkexec asks
    /// in the system's own words); whether it was
    pub fn make(id: &NetId, v6: std::net::Ipv6Addr, v4: Option<std::net::Ipv4Addr>) -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let name = iface(id);
        let v4 = v4.map(|a| a.to_string()).unwrap_or_else(|| "-".into());
        let args = ["network-helper".to_string(), "create".into(), name.clone(), hex::encode(id.0), v6.to_string(), v4];
        let ok = std::process::Command::new("pkexec").arg(exe).args(args).status().is_ok_and(|s| s.success());
        if !ok {
            eprintln!("network: {name} was not made (not approved, or no polkit)");
        }
        ok
    }

    /// Everything held shut but the way through the person's box, approved the
    /// same way
    pub fn close() -> Result<(), String> {
        let exe = drive::carrying::itself().map_err(|e| e.to_string())?;
        let o = std::process::Command::new("pkexec").arg(exe).args(["network-helper", "way-out"]).output().map_err(|e| format!("pkexec: {e}"))?;
        match o.status.code() {
            Some(0) => Ok(()),
            // polkit's own words for a no
            Some(126 | 127) => Err("not allowed by this computer".into()),
            _ => Err(String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("network-helper: ").to_string()),
        }
    }

    /// Whether an interface of that network's carries this address already
    pub fn carries(id: &NetId, v6: std::net::Ipv6Addr) -> bool {
        let name = iface(id);
        commonty_network::tun::ours(&name, id) == Some(true) && commonty_network::tun::has_addr(&name, v6)
    }

    // made first if it is not there, then opened here unprivileged
    pub async fn join(router: &Arc<Router>, id: &NetId, node: &str) -> Option<(String, Held)> {
        let nets = router.networks();
        let n = nets.iter().find(|n| n.id == *id)?;
        let me = n.nodes.iter().find(|x| x.key() == node)?;
        let name = iface(id);
        // an interface of that name is taken only when it was made for this
        // network and carries this node's address; anything else is made anew
        let reuse = carries(id, me.v6);
        let fd = match reuse.then(|| commonty_network::tun::open(&name)) {
            Some(Ok(fd)) => fd,
            _ => {
                let (id, v6, v4) = (*id, me.v6, me.v4);
                if !tokio::task::spawn_blocking(move || make(&id, v6, v4)).await.is_ok_and(|made| made) {
                    return None;
                }
                commonty_network::tun::open(&name).ok()?
            }
        };
        let port = router.attach(id, node)?;
        let r = router.clone();
        let n2 = name.clone();
        tokio::spawn(async move {
            let e = commonty_network::tun::run(r, port, fd).await;
            eprintln!("network: {n2} ended: {e:?}");
        });
        Some((name, Held::default()))
    }

    /// The helper, run as root by pkexec: makes the interface for the user
    /// who asked (PKEXEC_UID), only with the network's own addresses
    pub fn helper(args: &[String]) -> Result<(), String> {
        let uid: u32 = std::env::var("PKEXEC_UID").map_err(|_| "run through pkexec")?.parse().map_err(|_| "PKEXEC_UID")?;
        // an AppImage's start puts folders and libraries of its own first,
        // which are not for what an administrator runs
        for (k, _) in std::env::vars_os() {
            std::env::remove_var(k);
        }
        std::env::set_var("PATH", commonty_network::out::closed::TOOLS);
        let out = std::process::Command::new("id").args(["-nu", &uid.to_string()]).output().map_err(|e| e.to_string())?;
        let user = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !out.status.success() || user.is_empty() || !user.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
            return Err("no such user".into());
        }
        match args {
            [cmd, name, id, v6, v4] if cmd == "create" => {
                let mut k = [0u8; 32];
                hex::decode_to_slice(id, &mut k).map_err(|_| "a network id")?;
                let id = NetId(k);
                if *name != iface(&id) {
                    return Err("the interface is named for its network".into());
                }
                let v6 = v6.parse().map_err(|_| "an IPv6 address")?;
                let v4 = if v4 == "-" { None } else { Some(v4.parse().map_err(|_| "an IPv4 address")?) };
                commonty_network::tun::create_for(name, Some(&user), &id, v6, v4).map_err(|e| e.to_string())
            }
            // every program's internet through the person's own box alone
            [cmd] if cmd == "way-out" => commonty_network::out::closed::close(uid).map_err(|e| e.to_string()),
            _ => Err("network-helper way-out, or create <name> <network> <v6> <v4|->".into()),
        }
    }
}

#[cfg(target_os = "android")]
mod system {
    use super::*;
    use std::os::fd::{FromRawFd, OwnedFd};

    // the interface is asked for when it is wanted: it can be, once allowed
    pub fn made(_: &Router, _: &NetId, _: &str) -> bool {
        phone().is_some_and(|p| (p.allowed)())
    }

    pub fn carries(_: &NetId, _: std::net::Ipv6Addr) -> bool {
        phone().is_some_and(|p| (p.allowed)())
    }

    pub fn make(_: &NetId, _: std::net::Ipv6Addr, _: Option<std::net::Ipv4Addr>) -> bool {
        phone().is_some_and(|p| (p.ask)())
    }

    // One VPN interface for every network (Android has one VpnService):
    // asked for once with the system's own consent, then each network's
    // node carried on it (tun::run_many)
    pub async fn join(router: &Arc<Router>, id: &NetId, node: &str) -> Option<(String, Held)> {
        let nets = router.networks();
        let local = router.local_nodes();
        // the interface carries every network: made when the first is joined
        let first = local.first()? == &(*id, node.to_string());
        if !first {
            return Some(("vpn".into(), Held::default()));
        }
        let mut addrs = vec![];
        let mut routes = vec![];
        let mut dns = vec![];
        for (nid, n) in &local {
            let net = nets.iter().find(|x| x.id == *nid)?;
            let me = net.nodes.iter().find(|x| x.key() == *n)?;
            addrs.push(format!("{}/128", me.v6));
            if let Some(v4) = me.v4 {
                addrs.push(format!("{v4}/32"));
                routes.push(format!("100.{}.0.0/16", nid.block4()));
            }
            let p = nid.prefix6();
            routes.push(format!("{:x}{:02x}:{:x}{:02x}:{:x}{:02x}::/48", p[0], p[1], p[2], p[3], p[4], p[5]));
            dns.push(nid.dns6().to_string());
        }
        let config = json!({ "addresses": addrs, "routes": routes, "dns": dns, "mtu": commonty_network::packet::MTU });
        let fd = tokio::task::spawn_blocking(move || phone().and_then(|p| (p.start)(&config.to_string()))).await.ok()??;
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // Android asks the VPN's name server alone, for every name
        router.set_elsewhere(std::sync::Arc::new(|q| Box::pin(async move { tokio::task::spawn_blocking(move || phone().and_then(|p| (p.names)(&q))).await.ok().flatten() })));
        let ports = local.iter().filter_map(|(i, n)| router.attach(i, n)).collect();
        let r = router.clone();
        let carried = tokio::spawn(async move {
            let e = commonty_network::tun::run_many(r, ports, fd).await;
            eprintln!("network: the VPN interface ended: {e:?}");
            if let Some(p) = phone() {
                (p.stop)();
            }
        });
        // another app took the VPN, or the person took it back: the service is
        // on its network in itself again, the forwards with it. The app is not
        // joined anew by itself, which would ask the person again
        let ends = phone().is_some_and(|p| p.service).then(|| carried.abort_handle());
        Some(("vpn".into(), Held(ends)))
    }
}

// a service of its own makes each network's adapter, with rights this app has
// not; the packets are carried here (docs/design/network-windows.md)
#[cfg(windows)]
mod system {
    use super::*;
    use commonty_adapter::ask::{self, Why};
    use commonty_adapter::{carry, Plan};
    use std::sync::atomic::{AtomicBool, Ordering};

    // an administrator was asked for and did not say yes: asked again only
    // when the switch is turned on again
    static REFUSED: AtomicBool = AtomicBool::new(false);
    static ANOTHERS: AtomicBool = AtomicBool::new(false);

    pub fn made(_: &Router, _: &NetId, _: &str) -> bool {
        false
    }

    /// Another person of this computer has the networks for every program
    pub fn anothers() -> bool {
        ANOTHERS.load(Ordering::SeqCst)
    }

    pub fn ask_again() {
        REFUSED.store(false, Ordering::SeqCst);
        ANOTHERS.store(false, Ordering::SeqCst);
    }

    pub async fn join(router: &Arc<Router>, id: &NetId, node: &str) -> Option<(String, Held)> {
        let plan = {
            let nets = router.networks();
            let me = nets.iter().find(|n| n.id == *id)?.nodes.iter().find(|x| x.key() == node)?;
            Plan::of(me.v6, me.v4)?
        };
        let mut r = ask::join(&plan).await;
        if matches!(r, Err(Why::NotSetUp)) && !REFUSED.load(Ordering::SeqCst) {
            match tokio::task::spawn_blocking(ask::set_up).await {
                Ok(Ok(())) => r = ask::join(&plan).await,
                e => {
                    ANOTHERS.store(matches!(e, Ok(Err(ask::Not::Anothers))), Ordering::SeqCst);
                    REFUSED.store(true, Ordering::SeqCst);
                    eprintln!("network: not for every program: {e:?}");
                }
            }
        }
        let s = match r {
            Ok(s) => s,
            Err(e) => {
                eprintln!("network: {} was not made: {e:?}", plan.name());
                return None;
            }
        };
        let mut port = router.attach(id, node)?;
        let (r, id, node) = (router.clone(), *id, node.to_string());
        let task = tokio::spawn(async move {
            let (tx, rx) = tokio::sync::mpsc::channel(1024);
            let out = async {
                while let Some(p) = port.rx.recv().await {
                    if tx.send(p.to_vec()).await.is_err() {
                        break;
                    }
                }
            };
            tokio::select! {
                e = carry(s, rx, |p| r.send(&id, &node, p.into())) => eprintln!("network: an adapter ended: {e:?}"),
                _ = out => {}
            }
        });
        Some((plan.name(), Held(Some(task.abort_handle()))))
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
mod system {
    use super::*;

    pub fn made(_: &Router, _: &NetId, _: &str) -> bool {
        false
    }

    pub async fn join(_: &Arc<Router>, _: &NetId, _: &str) -> Option<(String, Held)> {
        None
    }
}

#[cfg(target_os = "linux")]
pub use system::helper;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_names_are_internal_names() {
        assert!(forward_name_ok("db.blog.internal") && forward_name_ok("db.blog.alice.internal"));
        assert!(!forward_name_ok("db.blog") && !forward_name_ok(".internal") && !forward_name_ok("a..internal") && !forward_name_ok("A.internal"));
    }

    #[test]
    fn settings_are_kept_and_forwards_capped() {
        let dir = tempfile::tempdir().unwrap();
        let p = Joins::default();
        *p.dir.lock().unwrap() = Some(dir.path().to_path_buf());
        let f = p.forward("db.blog.internal", 5432).unwrap();
        assert_eq!(p.forward("db.blog.internal", 5432).unwrap(), f, "the same forward twice is one");
        assert!(p.forward("db.blog", 5432).is_err());
        p.set_system(true).unwrap();
        let back = Settings::read(dir.path()).unwrap();
        assert!(back.system && back.forwards == vec![f.clone()]);
        p.unforward(f.local).unwrap();
        assert!(Settings::read(dir.path()).unwrap().forwards.is_empty());
        // damaged: begun anew, and what was there is still there
        std::fs::write(dir.path().join(SETTINGS_FILE), b"{\"forw").unwrap();
        assert_eq!(Settings::read(dir.path()).unwrap(), Settings::default());
        let beside = |f: std::fs::DirEntry| f.file_name().to_string_lossy().contains("unreadable");
        assert!(std::fs::read_dir(dir.path()).unwrap().any(|f| beside(f.unwrap())));
    }

    #[test]
    fn a_forwards_port_is_held_from_the_start_and_one_taken_is_shown_down() {
        let dir = tempfile::tempdir().unwrap();
        let p = Joins::default();
        *p.dir.lock().unwrap() = Some(dir.path().to_path_buf());
        let f = p.forward("db.blog.internal", 5432).unwrap();
        // held: nobody else binds it between the forward and its task
        assert!(std::net::TcpListener::bind(("127.0.0.1", f.local)).is_err());
        let ports = Ports { held: p.held.clone(), down: p.down.clone() };
        assert!(std::net::UdpSocket::bind(("127.0.0.1", f.local)).is_err());
        let Some(Bound::Tcp(l)) = ports.take((f.local, Proto::Tcp)) else { panic!("the very listener held") };
        let Some(Bound::Udp(u)) = ports.take((f.local, Proto::Udp)) else { panic!("the very socket held") };
        assert_eq!((l.local_addr().unwrap().port(), u.local_addr().unwrap().port()), (f.local, f.local));
        drop((l, u));
        // saved, and its port taken by another program before the app starts
        let squatter = std::net::TcpListener::bind(("127.0.0.1", f.local)).unwrap();
        let again = Joins::default();
        again.open(dir.path());
        let st = again.status(None);
        let shown = &st["forwards"][0];
        assert_eq!(shown["local"].as_u64(), Some(f.local as u64));
        assert!(shown["state"]["down"].as_str().is_some_and(|e| !e.is_empty()), "{st}");
        assert_eq!(shown["udp"].as_str(), Some("waiting"), "the other half is its own: {st}");
        drop(squatter);
    }

    #[test]
    fn a_port_another_program_has_for_datagrams_still_takes_connections() {
        let dir = tempfile::tempdir().unwrap();
        let p = Joins::default();
        *p.dir.lock().unwrap() = Some(dir.path().to_path_buf());
        let f = p.forward("craft.alice.internal", 19132).unwrap();
        drop(p);
        let squatter = std::net::UdpSocket::bind(("127.0.0.1", f.local)).unwrap();
        let again = Joins::default();
        again.open(dir.path());
        let st = again.status(None);
        assert_eq!(st["forwards"][0]["state"].as_str(), Some("waiting"), "{st}");
        assert!(st["forwards"][0]["udp"]["down"].as_str().is_some_and(|e| !e.is_empty()), "{st}");
        drop(squatter);
        // free again: taken at the next turn, and no longer down
        let ports = Ports { held: again.held.clone(), down: again.down.clone() };
        assert!(ports.take((f.local, Proto::Udp)).is_some());
        assert!(again.down.lock().unwrap().is_empty());
    }

    // while the locked network's service has a phone's one VPN
    #[tokio::test]
    async fn what_the_app_is_on_itself_is_in_the_app_alone_while_the_phones_vpn_is_anothers() {
        use commonty_network::rules::{Entry, Kind, Network, Role};
        use commonty_transport::{mem::Hub, NodeKey, Roster};
        let entry = Entry { name: "phone".into(), owner: "alice".into(), carrier: NodeKey([1; 32]), device: None, role: Role::Full, hosted: false };
        let net = Network::new(NetId::of("member", &[7; 32]), Kind::Member, "acme", vec![entry]);
        let router = Router::new(Hub::new().node(NodeKey([1; 32]), Roster::new(), vec![commonty_network::ALPN.to_vec()]));
        router.set(vec![net.clone()]);
        let dir = tempfile::tempdir().unwrap();
        let p = Joins::default();
        p.open(dir.path());
        p.set_system(true).unwrap();
        let had = || (Joined::System("vpn".into(), Held::default()), None);
        let k = router.local_nodes()[0].clone();
        p.joined.lock().unwrap().insert(k.clone(), had());
        p.in_app_only(true);
        assert!(p.joined.lock().unwrap().is_empty(), "let go at once");
        // one that was being joined just then
        p.joined.lock().unwrap().insert(k.clone(), had());
        let ports = Ports { held: p.held.clone(), down: p.down.clone() };
        keep_joined(&router, &p.joined, &p.listening, &p.settings, &ports, false, &p.app_only).await;
        assert!(matches!(p.joined.lock().unwrap()[&k].0, Joined::InApp));
        let st = p.status(Some(&router));
        assert_eq!((st["appOnly"].as_bool(), st["system"].as_bool()), (Some(true), Some(true)), "the person's choice is kept: {st}");
        p.in_app_only(true);
        assert!(!p.joined.lock().unwrap().is_empty(), "said again, it changes nothing");
        p.in_app_only(false);
        assert!(p.joined.lock().unwrap().is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_interface_name_is_the_whole_ids() {
        let a = NetId([9; 32]);
        let mut b = [9u8; 32];
        b[20] = 1;
        assert_ne!(system::iface(&a), system::iface(&NetId(b)));
    }
}
