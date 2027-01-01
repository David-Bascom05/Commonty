//! Linux and Android: the networks handed to the service (`service.rs`), kept with it, and
//! taken back. Every step is on the disk before the next, so an app that
//! stopped in between goes on or goes back at its next turn.
use super::{held, now, Drive, Opened, State, Turn};
use crate::door::{self, Ask};
use crate::given::{self, ABox, Given};
use crate::own::Own;
#[cfg(target_os = "linux")]
use crate::limits;
use crate::{system, Forward, Joins, Settings};
use commonty_agent::ipc::{Closer, Halves};
use commonty_network::addr::NetId;
use commonty_network::dns::Names;
use commonty_network::kept::{Keeper, Rec, Signers};
use commonty_network::locked::mine::{self, BoxSays, Others, Phase, Which};
use commonty_network::net_records;
use commonty_network::netkey::{self, NetKey};
use commonty_network::records::Key;
use commonty_network::router::Router;
use commonty_network::rules::{Kind, Network};
use commonty_transport::{Error, NodeAddr, NodeKey, RelaySpec, Transport};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const DIAL: Duration = Duration::from_secs(12);
const HEAR: Duration = Duration::from_secs(8);
/// the boxes take a new record within this, or nothing changes over
pub const TAKEN: Duration = Duration::from_secs(45);
const STARTS: Duration = Duration::from_secs(15);
const ENDS: Duration = Duration::from_secs(5);
/// after a change-over that did not work, the next is this much later
const AGAIN: u64 = 15 * 60;

/// How the service is started: a program of its own, that outlives the app
pub trait Starts: Send + Sync {
    fn able(&self) -> bool;
    /// `key`: given on its standard input, for a device that cannot seal it
    fn start(&self, folder: &Path, socket: &Path, key: Option<&[u8; 32]>) -> Result<(), String>;
    /// the system carries the networks of one program at a time, and it is
    /// this one: a phone's VPN
    fn one_vpn(&self) -> bool {
        false
    }
}

// the app's release, said by the app itself: nothing else of this program (its
// tests, the window walk) starts a service on the person's computer
static RELEASE: OnceLock<String> = OnceLock::new();

pub fn allow(release: &str) {
    let _ = RELEASE.set(release.into());
}

pub(crate) fn release() -> Option<&'static str> {
    RELEASE.get().map(String::as_str)
}

// this very program, to be started again: an AppImage by its own path, since
// where it is mounted goes with the app. The variables may be another
// AppImage's, from which this one was opened: they count only where this
// program lies in what they name
#[cfg(target_os = "linux")]
fn this_program(running: &Path, var: impl Fn(&str) -> Option<PathBuf>) -> PathBuf {
    let mounted = var("APPDIR").and_then(|d| d.canonicalize().ok()).filter(|d| d.parent().is_some() && running.starts_with(d));
    mounted.and_then(|_| var("APPIMAGE")).filter(|i| i.is_absolute()).unwrap_or_else(|| running.to_path_buf())
}

#[cfg(target_os = "linux")]
pub(crate) fn itself() -> std::io::Result<PathBuf> {
    Ok(this_program(&std::env::current_exe()?, |v| std::env::var_os(v).map(PathBuf::from)))
}

/// This program again, in the person's own systemd session, which ends it when
/// they log out of the computer
#[cfg(target_os = "linux")]
pub struct Session;

#[cfg(target_os = "linux")]
impl Starts for Session {
    fn able(&self) -> bool {
        let there = |v: &str| std::env::var_os(v).is_some_and(|d| Path::new(&d).join("systemd/private").exists());
        release().is_some() && limits::offered() && there("XDG_RUNTIME_DIR")
    }

    fn start(&self, folder: &Path, socket: &Path, key: Option<&[u8; 32]>) -> Result<(), String> {
        use std::io::Write;
        use std::os::unix::process::CommandExt;
        static NTH: AtomicU64 = AtomicU64::new(0);
        let exe = itself().map_err(|e| e.to_string())?;
        let unit = format!("commonty-network-{}-{}", std::process::id(), NTH.fetch_add(1, SeqCst));
        let mut c = Command::new("systemd-run");
        // the slice goes out directly while everything else goes through home
        c.args(["--user", "--scope", "--quiet", "--collect", "--slice", commonty_network::out::closed::SLICE, "--unit", &unit]).arg(exe).arg("network-service").arg(folder).arg(socket);
        c.arg(if key.is_some() { "given" } else { "sealed" }).arg(release().unwrap_or_default());
        c.stdin(if key.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        c.env_clear().envs(commonty_agent::desktop::desktop_env(std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))).0);
        let mut child = limits::hands_nothing_on(&mut c).spawn().map_err(|e| format!("systemd-run: {e}"))?;
        let gave = match (child.stdin.take(), key) {
            (Some(mut i), Some(k)) => i.write_all(k).map_err(|e| e.to_string()),
            _ => Ok(()),
        };
        // nobody else waits for it
        std::thread::spawn(move || child.wait());
        gave
    }
}

/// Android's VPN service in a process of its own, kept by the system when the
/// app goes (Vpn.kt)
#[cfg(target_os = "android")]
pub struct InPhone;

#[cfg(target_os = "android")]
impl Starts for InPhone {
    fn able(&self) -> bool {
        release().is_some() && crate::phone().is_some_and(|p| !p.service)
    }

    fn start(&self, folder: &Path, socket: &Path, key: Option<&[u8; 32]>) -> Result<(), String> {
        // the system passes no input to a service, and what it is started with
        // is the system's to keep: never a key
        if key.is_some() {
            return Err("this phone's keystore did not take the network key".into());
        }
        (crate::phone().ok_or("no phone")?.serve)(folder, socket, release().unwrap_or_default())
    }

    fn one_vpn(&self) -> bool {
        true
    }
}

/// The program's own start, by its arguments after `network-service`
pub fn started(args: &[String]) -> Result<(), String> {
    let [folder, socket, key, release] = args else { return Err("network-service <folder> <socket> <given|sealed> <release>".into()) };
    let key = if key == "given" { crate::service::KeyAt::Given } else { crate::service::KeyAt::Sealed };
    allow(release);
    #[cfg(target_os = "linux")]
    use crate::service::main;
    // no limits of the kernel's for a part of an app: its own code alone
    #[cfg(target_os = "android")]
    use crate::service::without_the_kernel as main;
    main(Path::new(folder), Path::new(socket), key).map(|_| ())
}

/// The person's boxes, and the way to them now
pub struct Way<'a> {
    pub signers: Signers,
    pub boxes: Vec<ABox>,
    /// one that carries something here and is not among them
    pub at: &'a (dyn Fn(&NodeKey) -> ABox + Sync),
    pub relays: Vec<String>,
    pub pinned: Vec<RelaySpec>,
    pub transport: Arc<dyn Transport>,
    pub rt: tokio::runtime::Handle,
}

// how many there were, and those still open
type Through = (u64, Vec<(u64, Closer)>);

pub struct Carrying {
    starts: Box<dyn Starts>,
    socket: OnceLock<PathBuf>,
    taken: Duration,
    // where no hardware keeps the key: until this app ends
    memory: Mutex<Option<Zeroizing<[u8; 32]>>>,
    // the app's own connections through the service, ended at a lock
    open: Arc<Mutex<Through>>,
    not_before: Mutex<u64>,
    // the person was asked for an interface in this sitting
    asked: Mutex<bool>,
    #[cfg(target_os = "linux")]
    sign_in: crate::signin::SignIn,
}

impl Default for Carrying {
    fn default() -> Carrying {
        #[cfg(target_os = "linux")]
        return Carrying::with(Box::new(Session), door::address().ok(), TAKEN);
        // where it is, the app's folder says (`at`)
        #[cfg(target_os = "android")]
        Carrying::with(Box::new(InPhone), None, TAKEN)
    }
}

impl Carrying {
    fn with(starts: Box<dyn Starts>, socket: Option<PathBuf>, taken: Duration) -> Carrying {
        let socket = socket.map(OnceLock::from).unwrap_or_default();
        Carrying { starts, socket, taken, memory: Mutex::default(), open: Arc::default(), not_before: Mutex::default(), asked: Mutex::default(), #[cfg(target_os = "linux")] sign_in: Default::default() }
    }

    #[cfg(target_os = "android")]
    pub fn at(&self, socket: PathBuf) {
        let _ = self.socket.set(socket);
    }

    pub fn one_vpn(&self) -> bool {
        self.starts.one_vpn()
    }

    pub fn able(&self) -> bool {
        self.socket.get().is_some() && self.starts.able()
    }

    pub fn in_memory(&self) -> bool {
        held(&self.memory).is_some()
    }

    fn state(&self) -> Option<Value> {
        door::ask(self.socket.get()?, &Ask::State).ok()?.ok()
    }

    // whether the service answers, with this key
    fn runs(&self, key: &str) -> bool {
        self.state().is_some_and(|v| v["key"] == key)
    }

    // one of another release than the app's: the app was updated under it
    fn older(&self) -> bool {
        release().is_some_and(|r| self.state().is_some_and(|v| v["release"] != r))
    }
}

/// Until it is over: a lock closes what is still open
pub struct Ends(Arc<Mutex<Through>>, u64);

impl Drop for Ends {
    fn drop(&mut self) {
        held(&self.0).1.retain(|(n, _)| *n != self.1);
    }
}

// one connection of the service's, between `from` and `into`
pub(super) fn carried_by_it((mut back, mut out): Halves, _ends: Ends, mut from: Box<dyn std::io::Read + Send>, mut into: Box<dyn std::io::Write + Send>) {
    let up = std::thread::spawn(move || copied(&mut *from, &mut *out));
    copied(&mut *back, &mut *into);
    // the other side told the end, which ends its reads and ours
    drop(into);
    let _ = up.join();
}

// plain reads and writes, each sent on at once
fn copied(from: &mut dyn std::io::Read, into: &mut dyn std::io::Write) {
    let mut b = vec![0u8; 16384];
    while let Ok(n) = from.read(&mut b) {
        if n == 0 || into.write_all(&b[..n]).and_then(|_| into.flush()).is_err() {
            break;
        }
    }
}

// what a box says of these records, and the number of this device's it holds
async fn asked(t: Arc<dyn Transport>, at: NodeAddr, account: Key, device: Key) -> (BoxSays, u64) {
    let conn = match tokio::time::timeout(DIAL, t.dial(&at, net_records::ALPN)).await {
        Ok(Ok(c)) => c,
        Ok(Err(Error::NoProtocol)) => return (BoxSays::Older, 0),
        _ => return (BoxSays::Nothing, 0),
    };
    let all = tokio::sync::Notify::new();
    let mut back: Vec<NetKey> = vec![];
    let heard = net_records::follow(&conn, |recs, whole| {
        back.extend(recs.iter().filter_map(|r| match Rec::decode(r)? {
            Rec::NetKey { body, sig, own } => netkey::check(&body, &sig, own.as_deref(), now()).ok(),
            _ => None,
        }));
        if whole {
            all.notify_one();
        }
    });
    tokio::select! {
        _ = heard => {}
        _ = all.notified() => {}
        _ = tokio::time::sleep(HEAR) => {}
    }
    conn.close("heard");
    (BoxSays::Knows, mine::accepted(&back, &account, &device, now()))
}

impl Way<'_> {
    fn a_box(&self, k: &NodeKey) -> ABox {
        self.boxes.iter().find(|b| b.at.key == *k).cloned().unwrap_or_else(|| (self.at)(k))
    }

    // each box asked, all at once
    fn all_asked(&self, boxes: &[ABox], account: Key, device: Key) -> Vec<(BoxSays, u64)> {
        self.rt.block_on(async {
            let all: Vec<_> = boxes.iter().map(|b| tokio::spawn(asked(self.transport.clone(), b.at.clone(), account, device))).collect();
            let mut out = vec![];
            for a in all {
                out.push(a.await.unwrap_or((BoxSays::Nothing, 0)));
            }
            out
        })
    }
}

const OFF: &str = "turned off";

// the networks this device is on by `carrier`
fn on<'a>(nets: &'a [Network], device: &'a NodeKey, carrier: impl Fn(&NodeKey) -> bool + 'a) -> impl Iterator<Item = (&'a Network, &'a commonty_network::rules::Node)> + 'a {
    nets.iter().filter_map(move |n| n.nodes.iter().find(|x| x.device == Some(*device) && carrier(&x.carrier)).map(|x| (n, x)))
}

// whether a forward to `name` is the app's own still: one to a network the
// device's own key carries, an organisation's
fn the_apps(nets: &[Network], device: &NodeKey, name: &str) -> bool {
    let knows = |own: bool| on(nets, device, move |c| (c == device) == own).any(|(n, me)| Names::for_node(nets, &n.id, &me.key()).lookup(name).is_some());
    // one that waits for its name goes by whose name it is
    let theirs = || on(nets, device, |c| c == device).any(|(n, _)| name.ends_with(&format!(".{}.internal", n.label)));
    !knows(false) && (knows(true) || theirs())
}

// the service's records as they are now: what was there may be damaged, or of
// a clock that ran ahead
fn records_anew(own: &Own, t: &Turn, rec: &Rec) -> Result<(), String> {
    let at = given::records(own).map_err(|e| e.to_string())?;
    let name = at.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let stem = name.trim_end_matches(".json").to_string();
    for f in std::fs::read_dir(own.path()).map_err(|e| e.to_string())?.flatten() {
        if f.file_name().to_string_lossy().starts_with(&stem) {
            std::fs::remove_file(f.path()).map_err(|e| e.to_string())?;
        }
    }
    let k = Keeper::new(t.way.signers.clone(), Some(at));
    let mut recs = t.keeper.for_networks(&t.mine.device, now());
    recs.push(rec.encode());
    k.take(&recs, now());
    match k.net_key_of(&t.mine.account, &t.mine.device) {
        Some((_, r)) if r.encode() == rec.encode() => Ok(()),
        _ => Err("this device's own records do not take its new key".into()),
    }
}

fn made() -> Result<Zeroizing<[u8; 32]>, String> {
    let mut k = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(&mut k[..]).map_err(|e| e.to_string())?;
    Ok(k)
}

fn public(k: &SigningKey) -> String {
    hex::encode(k.verifying_key().to_bytes())
}

impl Drive {
    /// For the tests: another way to start the service, another socket, and
    /// boxes given up on sooner
    pub fn starting(starts: Box<dyn Starts>, socket: PathBuf, taken: Duration) -> Drive {
        Drive { carrying: Carrying::with(starts, Some(socket), taken), ..Drive::default() }
    }

    fn own(&self) -> Result<Own, String> {
        let dir = held(&self.dir).clone().ok_or("no folder")?;
        Own::make(&dir).map_err(|e| e.to_string())
    }

    // sealed for this device alone where it can be, else in this app's memory
    fn keep(&self, own: &Own, key: &Zeroizing<[u8; 32]>) -> Result<(), String> {
        *held(&self.carrying.memory) = None;
        if let Some(a) = commonty_app_keystore::alone(own.path()) {
            match a.put(given::KEY, &key[..]) {
                Ok(()) => return Ok(()),
                Err(e) => eprintln!("network key: not sealed, held in memory: {e}"),
            }
        }
        *held(&self.carrying.memory) = Some(key.clone());
        Ok(())
    }

    fn kept_key(&self, own: &Own) -> Option<Zeroizing<[u8; 32]>> {
        if let Some(k) = held(&self.carrying.memory).clone() {
            return Some(k);
        }
        let k = commonty_app_keystore::alone(own.path())?.get(given::KEY).ok()??;
        Some(Zeroizing::new(k.as_slice().try_into().ok()?))
    }

    fn forget_key(&self, own: &Own) -> Result<(), String> {
        *held(&self.carrying.memory) = None;
        match commonty_app_keystore::alone(own.path()) {
            Some(a) => a.forget(given::KEY).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    // the service ended, and its port and socket free again
    fn end(&self, forget: bool) {
        let Some(s) = self.carrying.socket.get() else { return };
        if let Ok(Err(e)) = door::ask(s, &Ask::End { forget }) {
            eprintln!("network key: the service: {e}");
        }
        let began = Instant::now();
        while began.elapsed() < ENDS && door::ask(s, &Ask::State).is_ok() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn start(&self, own: &Own, public: &str) -> Result<(), String> {
        let socket = self.carrying.socket.get().ok_or("this session has no place for its socket")?;
        let off = || !self.state().is_some_and(|s| s.on);
        // turned off since this turn began
        if off() {
            return Err(OFF.into());
        }
        let memory = held(&self.carrying.memory).clone();
        self.carrying.starts.start(own.path(), socket, memory.as_deref())?;
        let began = Instant::now();
        while began.elapsed() < STARTS {
            if self.carrying.runs(public) {
                // the switch found nothing there to end yet
                if off() {
                    self.end(true);
                    self.forget_key(own)?;
                    return Err(OFF.into());
                }
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("the network's service did not start".into())
    }

    // the game servers' networks this device joins, once it is known which
    fn games(&self, t: &Turn) -> Option<BTreeSet<NetId>> {
        // before and after: a lock between makes them nobody's
        let known = (t.lets_known)();
        let nets = t.keeper.networks(now());
        (known && (t.lets_known)()).then(|| nets.iter().filter(|n| n.kind == Kind::Game).map(|n| n.id).collect())
    }

    fn given(&self, t: &Turn, need: &[ABox], games: BTreeSet<NetId>) -> Given {
        let mut boxes = t.way.boxes.clone();
        boxes.extend(need.iter().filter(|n| !t.way.boxes.iter().any(|b| b.at.key == n.at.key)).cloned());
        Given { mine: t.mine, signers: t.way.signers.clone(), boxes, relays: t.way.relays.clone(), pinned: t.way.pinned.clone(), games }
    }

    pub(super) fn carried(&self, t: &Turn, s: &State) -> Result<(), String> {
        let able = self.carrying.able();
        let want = s.on && able;
        if t.unlocked {
            *held(&self.carrying.asked) = false;
        }
        let carries = mine::boxes(t.keeper.facts(now()), &t.keeper.networks(now()), &t.mine.account, &t.mine.device);
        let need: Vec<ABox> = carries.iter().flatten().map(|k| t.way.a_box(k)).collect();
        let says = if want { t.way.all_asked(&need, t.mine.account, t.mine.device) } else { vec![] };
        *held(&self.accepted) = says.iter().map(|(_, n)| *n).max().unwrap_or(0);
        let others = Others {
            devices: t.others.iter().map(|(k, n)| (n.clone(), t.keeper.knows_net_keys(&t.mine.account, k))).collect(),
            boxes: need.iter().zip(&says).map(|(b, (s, _))| (b.name.clone(), *s)).collect(),
        };
        let phase = mine::phase(want, &others, s.over.is_some());
        held(&self.said).0 = if let Phase::Waits(w) = &phase { w.clone() } else { vec![] };
        match (phase, &s.over) {
            (Phase::On, Some(key)) => self.kept_up(t, s, key, &need),
            (_, Some(_)) => self.back(t),
            (Phase::On, None) if carries.is_some() && (t.lets_known)() && *held(&self.carrying.not_before) <= now() => {
                let r = self.over(t, &need);
                held(&self.said).1 = r.as_ref().err().cloned();
                if r.is_err() {
                    *held(&self.carrying.not_before) = now() + AGAIN;
                }
                r
            }
            _ => match mine::due(&s.signed, false, t.unlocked, now()) {
                Some(_) => self.without(t),
                None => Ok(()),
            },
        }
    }

    // the change-over
    fn over(&self, t: &Turn, need: &[ABox]) -> Result<(), String> {
        let own = self.own()?;
        // one left from before, of which the app knows nothing any more
        self.end(true);
        let secret = made()?;
        let key = SigningKey::from_bytes(&secret);
        let games = self.games(t).ok_or("locked meanwhile")?;
        self.given(t, need, games).write(&own).map_err(|e| e.to_string())?;
        self.keep(&own, &secret)?;
        let rec = self.sign(t, Which::New, Some(&key))?;
        records_anew(&own, t, &rec)?;
        // from here on the next turn goes on with it, or back
        self.change(|s| s.over = Some(public(&key)))?;
        match self.handed(t, &own, need, &rec, &key) {
            Ok(()) => Ok(()),
            // locked meanwhile: the next unlock looks again
            Err(e) if !(t.still)() => Err(e),
            Err(e) => self.back(t).and(Err(e)),
        }
    }

    fn handed(&self, t: &Turn, own: &Own, need: &[ABox], rec: &Rec, key: &SigningKey) -> Result<(), String> {
        let Rec::NetKey { body, sig, own: o } = rec else { return Err("not a network key's record".into()) };
        let number = netkey::check(body, sig, o.as_deref(), now()).map_err(|e| format!("{e:?}"))?.number;
        *held(&self.pending) = Some(rec.encode());
        (t.offer)();
        let began = Instant::now();
        // at a lock the service is started all the same: the record is out
        while (t.still)() && !t.way.all_asked(need, t.mine.account, t.mine.device).iter().all(|(_, n)| *n >= number) {
            if !self.state().is_some_and(|s| s.on) {
                return Err(OFF.into());
            }
            if began.elapsed() > self.carrying.taken {
                return Err("your boxes did not take this device's network key. Is this device's clock right?".into());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        // the app's own router lets go of them by this
        self.tell(t, rec);
        self.forwards_over(t, own)?;
        self.leaves_the_vpn(t.joins);
        self.start(own, &public(key))
    }

    // the forwards on these networks, each on the port it had
    fn forwards_over(&self, t: &Turn, own: &Own) -> Result<(), String> {
        let nets = t.keeper.networks(now());
        let device = NodeKey(t.mine.device);
        let s = t.joins.settings();
        let forwards: Vec<Forward> = s.forwards.into_iter().filter(|f| !the_apps(&nets, &device, &f.name)).collect();
        // on the service's disk before they leave the app's
        Settings { system: s.system, forwards: forwards.clone() }.write(own.path())?;
        for f in forwards {
            t.joins.unforward(f.local)?;
        }
        Ok(())
    }

    // carried by the device's own key again, the forwards with it
    fn back(&self, t: &Turn) -> Result<(), String> {
        let own = self.own()?;
        self.end(true);
        self.forget_key(&own)?;
        let had = Settings::read(own.path()).map_err(|e| format!("the forwards: {e}"))?;
        for f in &had.forwards {
            if let Err(e) = t.joins.forward_at(&f.name, f.port, Some(f.local)) {
                eprintln!("network: a forward not taken back: {}:{}: {e}", f.name, f.port);
            }
        }
        Settings { system: had.system, forwards: vec![] }.write(own.path())?;
        self.without(t)?;
        self.change(|s| s.over = None)?;
        Ok(())
    }

    // the service has them: its record renewed, and itself there
    fn kept_up(&self, t: &Turn, s: &State, key: &str, need: &[ABox]) -> Result<(), String> {
        let own = self.own()?;
        let had = Given::read(&own).ok();
        // not known yet: those it had
        let games = self.games(t).or_else(|| had.as_ref().map(|g| g.games.clone())).unwrap_or_default();
        let given = self.given(t, need, games);
        given.write(&own).map_err(|e| e.to_string())?;
        // where a box is, the service finds out by itself; which there are not
        let who = |g: &Given| {
            let mut k: Vec<NodeKey> = g.boxes.iter().map(|b| b.at.key).collect();
            k.sort();
            (k, g.relays.clone(), g.pinned.iter().map(|p| p.to_string()).collect::<Vec<_>>())
        };
        let mut anew = had.as_ref().map(who) != Some(who(&given));
        // signed by a clock that ran ahead, its records are of no use now
        anew |= s.signed.number > now().saturating_add(netkey::AHEAD);
        let mut key = key.to_string();
        let secret = self.kept_key(&own).map(|k| SigningKey::from_bytes(&k)).filter(|k| public(k) == key);
        let due = mine::due(&s.signed, true, t.unlocked, now());
        if secret.is_none() || due == Some(Which::New) {
            let secret = made()?;
            let k = SigningKey::from_bytes(&secret);
            let rec = self.sign(t, Which::New, Some(&k))?;
            self.end(true);
            self.keep(&own, &secret)?;
            records_anew(&own, t, &rec)?;
            key = public(&k);
            self.change(|s| s.over = Some(key.clone()))?;
            self.tell(t, &rec);
            anew = false;
            self.start(&own, &key)?;
        } else if let (Some(which), Some(k)) = (due, &secret) {
            // the service hears it from the boxes
            let rec = self.sign(t, which, Some(k))?;
            self.tell(t, &rec);
        }
        if anew || self.carrying.older() {
            self.end(false);
        }
        if !self.carrying.runs(&key) {
            // another one, or one that does not answer
            self.end(false);
            let (_, rec) = t.keeper.net_key_of(&t.mine.account, &t.mine.device).ok_or("this device's record is not held")?;
            records_anew(&own, t, &rec)?;
            self.start(&own, &key)?;
        }
        self.interfaces(t);
        Ok(())
    }

    // through the system: the person is asked once in a sitting, and the
    // service, which can ask nobody, opens what is there
    fn interfaces(&self, t: &Turn) {
        if !t.joins.settings().system || !(t.still)() {
            return;
        }
        let device = NodeKey(t.mine.device);
        for (n, me) in on(&t.keeper.networks(now()), &device, |c| *c != device) {
            if !system::carries(&n.id, me.v6) {
                if std::mem::replace(&mut *held(&self.carrying.asked), true) {
                    return;
                }
                *held(&self.carrying.asked) = !system::make(&n.id, me.v6, me.v4);
            }
        }
    }

    /// The switch in Settings, Devices. Off: the service and its key go now,
    /// and the others are told at the next turn, which needs the device's own
    /// key. So it may be turned off while locked
    pub fn switch(&self, on: bool) -> Result<(), String> {
        // the service carries it, and without it the internet would stop
        #[cfg(target_os = "linux")]
        if !on && crate::way_out::on() {
            return Err("Internet through home needs it. Turn that off first".into());
        }
        self.change(|s| s.on = on)?;
        *held(&self.carrying.not_before) = 0;
        if !on {
            self.end(true);
            self.forget_key(&self.own()?)?;
        }
        Ok(())
    }

    /// Internet through home: all of this computer's, through that box of the
    /// person's. The system asks for an administrator the first time
    #[cfg(target_os = "linux")]
    pub fn way_out(&self, by: &NodeKey) -> Result<(), String> {
        let first = !crate::way_out::on();
        let s = self.door().filter(|_| self.up()).ok_or("your private network is not on while this device is locked")?;
        if first {
            system::close()?;
        }
        let r = door::ask(s, &Ask::WayOut { through: Some(by.hex()) }).map_err(|_| "the private network is starting".to_string()).and_then(|r| r);
        if r.is_err() && first {
            crate::way_out::end()?;
        }
        r?;
        crate::notice::begin(s);
        Ok(())
    }

    /// "Use this connection instead": also when nobody carries it any more
    #[cfg(target_os = "linux")]
    pub fn way_out_ends(&self) -> Result<(), String> {
        match self.carrying.socket.get().map(|s| door::ask(s, &Ask::WayOut { through: None })) {
            Some(Ok(r)) => r.map(|_| ()),
            _ => crate::way_out::end(),
        }
    }

    /// "Sign in to this Wi-Fi": only while the internet is stopped. Ends by
    /// itself once the box answers
    #[cfg(target_os = "linux")]
    pub fn sign_in(&self, homes: &[String], sits: impl Fn() -> bool + Send + 'static) -> Result<(), String> {
        if self.way_out_now().is_none_or(|w| w["is"] == "through") {
            return Err("the internet is not stopped".into());
        }
        let s = self.carrying.socket.get().ok_or("your private network is not on")?.clone();
        self.carrying.sign_in.begin(homes, sits, move || {
            if !crate::way_out::on() {
                return Some(crate::signin::Over::Off);
            }
            let said = door::ask(&s, &Ask::State).ok()?.ok()?;
            (said["wayOut"]["is"] == "through").then_some(crate::signin::Over::SignedIn)
        })
    }

    #[cfg(target_os = "linux")]
    pub fn sign_in_ends(&self) {
        self.carrying.sign_in.end();
    }

    #[cfg(target_os = "linux")]
    pub fn signing_in(&self) -> bool {
        self.carrying.sign_in.open()
    }

    /// None while it is off; else through which box, and how it goes, or
    /// nothing of that while nobody carries it and the internet is stopped
    #[cfg(target_os = "linux")]
    pub fn way_out_now(&self) -> Option<Value> {
        if !crate::way_out::on() {
            return None;
        }
        let now = self.carrying.state().map(|s| s["wayOut"].clone()).filter(|w| !w.is_null());
        Some(now.unwrap_or_else(|| json!({ "box": self.own().ok().and_then(|o| crate::way_out::chosen(&o)).map(|k| k.hex()), "is": null })))
    }

    /// At the app's own start, locked: the networks back up after the
    /// computer was restarted, where hardware kept the key
    pub fn begin(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        if let Some(s) = self.carrying.socket.get().filter(|_| self.carrying.able() && crate::way_out::on()) {
            crate::notice::begin(s);
        }
        let Ok(_one) = self.turning.try_lock() else { return Ok(()) };
        let Some(State { on: true, over: Some(key), .. }) = self.state() else { return Ok(()) };
        if !self.carrying.able() || self.carrying.runs(&key) {
            return Ok(());
        }
        let own = self.own()?;
        if self.kept_key(&own).is_none() {
            return Ok(());
        }
        self.start(&own, &key)
    }

    /// At a lock: the app's own connections through the service end
    pub fn lock(&self) {
        #[cfg(target_os = "linux")]
        self.carrying.sign_in.end();
        for (_, c) in held(&self.carrying.open).1.drain(..) {
            c.close();
        }
    }

    /// Whether the service has the networks and answers
    pub fn up(&self) -> bool {
        self.state().and_then(|s| s.over).is_some_and(|k| self.carrying.runs(&k))
    }

    fn door(&self) -> Option<&Path> {
        self.state()?.over?;
        self.carrying.socket.get().map(PathBuf::as_path)
    }

    /// A connection to a name and port, by the app or by the service
    pub fn connect(&self, joins: &Joins, rt: tokio::runtime::Handle, name: &str, port: u16) -> Result<Opened, String> {
        if let Some((stack, ip)) = joins.reach(name) {
            return Ok(Opened::App(rt, stack, (ip, port).into()));
        }
        let none = || format!("{name} is not on a network this device is on");
        let (halves, closer) = door::connect(self.door().ok_or_else(none)?, name, port).map_err(|_| none())??;
        let mut o = held(&self.carrying.open);
        o.0 += 1;
        let n = o.0;
        o.1.push((n, closer));
        drop(o);
        Ok(Opened::Service(halves, Ends(self.carrying.open.clone(), n)))
    }

    pub fn forward(&self, joins: &Joins, keeper: &Keeper, device: &Key, name: &str, port: u16) -> Result<Forward, String> {
        match self.door().filter(|_| !the_apps(&keeper.networks(now()), &NodeKey(*device), name)) {
            Some(s) => door::forward(s, name, port, None).map_err(|_| "the private network is starting".to_string())?,
            None => joins.forward(name, port),
        }
    }

    pub fn unforward(&self, joins: &Joins, local: u16) -> Result<(), String> {
        if joins.settings().forwards.iter().any(|f| f.local == local) {
            return joins.unforward(local);
        }
        let Some(s) = self.door() else { return Ok(()) };
        door::ask(s, &Ask::Unforward { local }).map_err(|_| "the private network is starting".to_string())?.map(|_| ())
    }

    /// Through the system or in the app; the interfaces are made at the next
    /// turn
    pub fn set_system(&self, joins: &Joins, on: bool) -> Result<(), String> {
        joins.set_system(on)?;
        *held(&self.carrying.asked) = false;
        if let Some(s) = self.door() {
            door::ask(s, &Ask::System { on }).map_err(|_| "the private network is starting".to_string())??;
        }
        Ok(())
    }

    /// The networks and forwards of both, as the window shows them
    pub fn status(&self, joins: &Joins, router: Option<&Arc<Router>>) -> Value {
        let mut v = joins.status(router);
        if self.door().is_some() {
            let theirs = self.carrying.state().map(|s| s["status"].clone());
            // one that does not answer: its forwards are still the person's
            let theirs = theirs.or_else(|| {
                let s = Settings::read(self.own().ok()?.path()).ok()?;
                Some(json!({ "networks": [], "forwards": s.forwards.iter().map(|f| json!({ "name": f.name, "port": f.port, "local": f.local, "state": "waiting", "udp": "waiting" })).collect::<Vec<_>>() }))
            });
            for what in ["networks", "forwards"] {
                let mut add: Vec<Value> = theirs.as_ref().and_then(|t| t[what].as_array().cloned()).unwrap_or_default();
                for a in &mut add {
                    a["stays"] = json!(true);
                }
                if let Some(l) = v[what].as_array_mut() {
                    l.splice(0..0, add);
                }
            }
        }
        v["locked"] = json!(self.shown());
        v
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn it_starts_itself_again_and_no_appimage_it_was_opened_from() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let (mount, link) = (dir.join("mount"), dir.join("link"));
        std::fs::create_dir(&mount).unwrap();
        std::os::unix::fs::symlink(&mount, &link).unwrap();
        let image = PathBuf::from("/home/d/Commonty.AppImage");
        let of = |appdir: Option<&Path>, running: &Path| {
            this_program(running, |v| if v == "APPDIR" { appdir.map(Path::to_path_buf) } else { Some(image.clone()) })
        };
        let inside = mount.join("usr/bin/commonty-app");
        assert_eq!(of(Some(&mount), &inside), image);
        assert_eq!(of(Some(&link), &inside), image);
        let own = PathBuf::from("/usr/bin/commonty-app");
        for appdir in [Some(mount.as_path()), Some(Path::new("/")), None] {
            assert_eq!(of(appdir, &own), own, "{appdir:?}");
        }
        assert_eq!(of(Some(&dir.join("mou")), &inside), inside);
    }
}
