//! The private networks on this device (docs/design/compute.md, Networking).
//! The device keeps the signed records (a `Keeper`, beside its other state):
//! what its box sends on the live change feed, every record checked here,
//! and what it reads itself, offered to the box (its users log, its
//! organisations' access records, the guests ledger, its servers' invite
//! lists). A router on its transport follows the records, and the device
//! joins each network it is on in one of two ways:
//! - in the app (the default, no permission): the app's own network stack,
//!   with ports forwarded from this computer to names on the networks;
//! - through the system (asked for, and approved): an interface per network
//!   on Linux, made by a helper the person approves (polkit), then opened
//!   unprivileged; Android's VpnService, one interface for all of them.

use commonty_network::addr::NetId;
use commonty_accounts_core::access;
use commonty_network::kept::{self, Keeper, Signers};
use commonty_network::records::Org;
use commonty_network::userspace::Stack;
use commonty_network::Router;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const RECORDS_FILE: &str = "network-records.json";
pub const SETTINGS_FILE: &str = "network.json";
/// forwarded ports, at most
pub const MOST_FORWARDS: usize = 32;

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A port on this computer carried to a name on a network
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
    pub fn read(dir: &Path) -> Settings {
        std::fs::read(dir.join(SETTINGS_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn write(&self, dir: &Path) -> Result<(), String> {
        let tmp = dir.join(format!("{SETTINGS_FILE}.tmp"));
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, dir.join(SETTINGS_FILE)).map_err(|e| e.to_string())
    }
}

/// A forward's name: letters, digits, '-' and '.', ending `.internal`
pub fn forward_name_ok(n: &str) -> bool {
    n.len() <= 200
        && n.strip_suffix(".internal").is_some_and(|h| {
            !h.is_empty() && h.split('.').all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        })
}

// what runs on one transport: a new one (an unlock) starts it again
struct Running {
    endpoint: usize,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

/// How this device is on one network now
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Joined {
    InApp,
    System(String),
}

// each (network, node) joined, how, and its in-app stack
type JoinedMap = Arc<Mutex<BTreeMap<(NetId, String), (Joined, Option<Arc<Stack>>)>>>;

// the guests ledger's records, by the server each is of (none: the whole one)
type Ledgers = BTreeMap<Option<String>, Vec<u8>>;

/// Who may join a game server by its owner's list
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerList {
    pub invited: Vec<[u8; 32]>,
    pub managers: Vec<[u8; 32]>,
}

// what one signed list is called where another names it
fn list_id(by: &str, body: &str) -> String {
    blake3::hash(format!("{by}{body}").as_bytes()).to_hex()[..32].to_string()
}

/// Whose game servers this device joins the networks of, beside this person's
/// own and those of the organisations they are a member of. An invitation from
/// anybody else is asked about first (docs/design/games.md)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LetIn {
    /// a guest: each server came by a link they opened themselves
    pub all: bool,
    /// this person's friends
    pub owners: BTreeSet<[u8; 32]>,
    /// servers this person said yes to
    pub things: BTreeSet<String>,
    /// organisations this person said yes to, by their access records' ids
    pub orgs: BTreeSet<[u8; 32]>,
}

impl LetIn {
    fn has(&self, owner: &[u8; 32], thing: &str) -> bool {
        self.all || self.owners.contains(owner) || self.things.contains(thing)
    }
}

#[derive(Default)]
struct Gate {
    me: Option<[u8; 32]>,
    // None: not known yet in this sitting, which lets nobody else in
    known: Option<LetIn>,
}

impl Gate {
    fn has(&self, orgs: &[Org], owner: &[u8; 32], thing: &str) -> Option<bool> {
        if self.me == Some(*owner) {
            return Some(true);
        }
        let org = orgs.iter().find(|o| o.key == *owner).map(|o| self.org(o));
        match (org, &self.known) {
            (Some(Some(true)), _) => Some(true),
            (_, known) => known.as_ref().map(|l| l.has(owner, thing)),
        }
    }

    // An organisation adds whom it likes, so being in one is no yes to it;
    // founding it is, for as long as they are in it
    fn org(&self, o: &Org) -> Option<bool> {
        let me = self.me?;
        if !access::belongs(&o.access, &me) {
            return Some(false);
        }
        if o.founder == me {
            return Some(true);
        }
        self.known.as_ref().map(|l| l.all || l.orgs.contains(&o.record))
    }
}

#[derive(Default)]
pub struct Privnet {
    let_in: Arc<Mutex<Gate>>,
    // one_list
    lists: Mutex<()>,
    keeper: Mutex<Option<Arc<Keeper>>>,
    running: Mutex<Option<Running>>,
    // the guests ledger as last read or answered, and when it was read
    ledger: Mutex<(Ledgers, u64)>,
    // invite lists this device signed, by thing
    invites: Mutex<BTreeMap<String, Vec<u8>>>,
    // each (network, node) joined, and how
    joined: JoinedMap,
    // the forwards listening now, by local port
    listening: Arc<Mutex<BTreeMap<u16, tokio::task::JoinHandle<()>>>>,
    // each forward's port, bound when it was made (or at start) and held
    // until its task takes it: never let go and bound again by number
    held: Arc<Mutex<BTreeMap<u16, std::net::TcpListener>>>,
    // forwards that could not take their port, and why
    down: Arc<Mutex<BTreeMap<u16, String>>>,
    // the person's choices (the same as on disk)
    settings: Arc<Mutex<Settings>>,
    dir: Mutex<Option<PathBuf>>,
}

/// The controller's key as fleet.json names it
pub fn control_key() -> Option<String> {
    let f: Value = crate::signin::fleet();
    f["controlKey"].as_str().map(str::to_string)
}

/// The keeper's signers, from fleet.json: the users log's owner and admins,
/// the names key, the controller's key
pub fn signers(owner: Option<[u8; 32]>, admins: &[String], names: Option<[u8; 32]>, control_key: Option<&str>) -> Option<Signers> {
    let mut controller = [0u8; 32];
    hex::decode_to_slice(control_key?, &mut controller).ok()?;
    Some(Signers { owner: owner?, admins: (!admins.is_empty()).then(|| admins.to_vec())?, names: names?, controller })
}

impl Privnet {
    /// The keeper, made once with the fleet's signers (None: this build
    /// does not know them, so there are no private networks)
    pub fn keeper(&self, dir: &Path, signers: Option<Signers>) -> Option<Arc<Keeper>> {
        let mut k = self.keeper.lock().unwrap_or_else(|e| e.into_inner());
        if k.is_none() {
            let s = signers?;
            let made = Arc::new(Keeper::new(s, Some(dir.join(RECORDS_FILE))));
            let let_in = self.let_in.clone();
            made.join_only(Box::new(move |f, of| {
                let gate = let_in.lock().unwrap_or_else(|e| e.into_inner());
                match of {
                    kept::Joining::Thing(h) => h.kind != commonty_network::records::HostedKind::GameServer || gate.has(&f.orgs, &h.owner, &h.thing) == Some(true),
                    kept::Joining::Org(o) => gate.org(o) == Some(true),
                }
            }));
            *k = Some(made);
            let s = Settings::read(dir);
            // the saved forwards' ports, taken now
            for f in &s.forwards {
                self.take_port(f.local);
            }
            *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = s;
            *self.dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
        }
        k.clone()
    }

    pub fn held(&self) -> Option<Arc<Keeper>> {
        self.keeper.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whose servers are joined, from now on
    pub fn let_in(&self, now: LetIn) {
        let mut l = self.let_in.lock().unwrap_or_else(|e| e.into_inner());
        if l.known.as_ref() != Some(&now) {
            l.known = Some(now);
            drop(l);
            if let Some(k) = self.held() {
                k.rule_changed();
            }
        }
    }

    /// Whose device this is: their own servers wait for nothing
    pub fn mine(&self, me: [u8; 32]) {
        let mut l = self.let_in.lock().unwrap_or_else(|e| e.into_inner());
        if l.me != Some(me) {
            l.me = Some(me);
            drop(l);
            if let Some(k) = self.held() {
                k.rule_changed();
            }
        }
    }

    /// Whether `let_in` was said in this sitting
    pub fn lets_known(&self) -> bool {
        self.let_in.lock().unwrap_or_else(|e| e.into_inner()).known.is_some()
    }

    /// Whether `owner`'s server `thing` is joined, or its invitation is still
    /// to be asked about, by the keeper's organisations. None: not known yet
    pub fn lets(&self, orgs: &[Org], owner: &[u8; 32], thing: &str) -> Option<bool> {
        self.let_in.lock().unwrap_or_else(|e| e.into_inner()).has(orgs, owner, thing)
    }

    /// The guests ledger this device was given (a step's answer, a read),
    /// whole or a server's records: kept and offered to the box
    pub fn set_ledger(&self, answer: &Value, read: bool) {
        let records = kept::guest_records(answer);
        if records.is_empty() && answer["k"].as_str() != Some("guests-list") {
            return;
        }
        let mut l = self.ledger.lock().unwrap_or_else(|e| e.into_inner());
        for r in &records {
            let of = match kept::Rec::decode(r) {
                Some(kept::Rec::GuestsAt { body, .. }) => serde_json::from_str::<Value>(&body).ok().and_then(|b| b["thing"].as_str().map(String::from)),
                _ => None,
            };
            l.0.insert(of, r.clone());
        }
        if read {
            l.1 = now();
        }
        if let Some(k) = self.held() {
            k.take(&records, now());
        }
    }

    /// A read of the ledger that failed: tried again at the next turn
    pub fn ledger_tried(&self) {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner()).1 = now();
    }

    /// Whether the guests ledger is due to be read again
    pub fn ledger_due(&self) -> bool {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner()).1 + commonty_accounts_worker::guestbook::READ_EVERY <= now()
    }

    /// A game server's invite list, signed by this device for its account's
    /// server `name`: the members it invites and those who manage it, a
    /// version past any held, kept and offered to the box
    pub fn sign_invites(&self, account: &[u8; 32], name: &str, invited: &[[u8; 32]], managers: &[[u8; 32]], device: &dyn commonty_storage::keys::KeySigner) -> Result<(), String> {
        // never below the clock, so a list made on another device is passed
        let version = self.newest_list(account, name).map_or(0, |h| h.version.saturating_add(1)).max(now());
        let list = ServerList { invited: invited.to_vec(), managers: managers.to_vec() };
        self.set_invites(self.signed_list(account, name, &list, version, device)?.1);
        Ok(())
    }

    /// A list signed and not kept yet, and its id
    pub(crate) fn signed_list(&self, account: &[u8; 32], name: &str, list: &ServerList, version: u64, device: &dyn commonty_storage::keys::KeySigner) -> Result<(String, Vec<u8>), String> {
        let thing = commonty_accounts_guests::game_thing(account, name);
        if !commonty_accounts_guests::valid_thing(&thing) || list.invited.len() + list.managers.len() > kept::MOST_INVITED {
            return Err("a server's name, and at most 1000 people".into());
        }
        let list = kept::Invites {
            thing,
            version,
            managers: list.managers.iter().map(hex::encode).collect(),
            invited: list.invited.iter().map(hex::encode).collect(),
        };
        let rec = kept::sign_invites_with(device.public(), |m| device.sign(m), &list);
        let kept::Rec::Invites { body, by, .. } = &rec else { return Err("no invite list".into()) };
        Ok((list_id(by, body), rec.encode()))
    }

    /// Held from reading an invite list to signing the next one: two changes at
    /// once would each miss the other's, and bring back whom one took off
    pub fn one_list(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lists.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The newest invite list held for `owner`'s server `name`: whom it
    /// invites, and who manages it. None: none has reached this device
    pub fn server_list(&self, owner: &[u8; 32], name: &str) -> Option<ServerList> {
        self.newest_list(owner, name).map(|h| h.list)
    }

    /// The same, with its id and version
    pub fn newest_list(&self, owner: &[u8; 32], name: &str) -> Option<crate::invites::Held> {
        let thing = commonty_accounts_guests::game_thing(owner, name);
        let mut all = self.held().map(|k| k.all()).unwrap_or_default();
        all.extend(self.invites.lock().unwrap_or_else(|e| e.into_inner()).get(&thing).cloned());
        let lists = all.iter().filter_map(|r| match kept::Rec::decode(r) {
            Some(kept::Rec::Invites { body, by, .. }) => {
                let l = serde_json::from_str::<kept::Invites>(&body).ok().filter(|l| l.thing == thing)?;
                Some((l, list_id(&by, &body)))
            }
            _ => None,
        });
        let (list, id) = lists.max_by_key(|(l, id)| (l.version, id.clone()))?;
        let keys = |v: &[String]| v.iter().filter_map(|h| commonty_accounts::users::hex32(h).ok()).collect();
        Some(crate::invites::Held { id, version: list.version, list: ServerList { invited: keys(&list.invited), managers: keys(&list.managers) } })
    }

    /// Whether the controller has `owner`'s server `name` on a box now, as far
    /// as this device was told
    pub fn has_server(&self, owner: &[u8; 32], name: &str) -> bool {
        let thing = commonty_accounts_guests::game_thing(owner, name);
        self.held().is_some_and(|k| k.facts(now()).hosted.iter().any(|h| h.thing == thing))
    }

    /// An invite list this device signed for a server of its account
    pub fn set_invites(&self, rec: Vec<u8>) {
        let Some(kept::Rec::Invites { body, .. }) = kept::Rec::decode(&rec) else { return };
        let Ok(list) = serde_json::from_str::<kept::Invites>(&body) else { return };
        if let Some(k) = self.held() {
            k.take(std::slice::from_ref(&rec), now());
        }
        self.invites.lock().unwrap_or_else(|e| e.into_inner()).insert(list.thing, rec);
    }

    /// What this device offers its box: its users log, its organisations'
    /// access records, the guests ledger it holds, the invite lists it (`me`)
    /// signed, those of before the app was last closed among them, the access
    /// records as well (`Device::hand_over`)
    pub fn offered(&self, me: &[u8; 32], log: &[commonty_accounts_worker::wire::Record], head: Option<commonty_accounts_worker::wire::SignedHead>, access: &[([u8; 32], Vec<commonty_accounts_worker::orgs::Stored>)]) -> Vec<Vec<u8>> {
        let mut out = kept::log_pages(log);
        // the head the Worker signed: boxes count the log only up to one, and
        // one that parts from theirs is the Worker's second history
        out.extend(head.map(|head| kept::Rec::Head { head }.encode()));
        for (id, changes) in access {
            out.extend(kept::access_pages(id, changes));
        }
        out.extend(self.ledger.lock().unwrap_or_else(|e| e.into_inner()).0.values().cloned());
        let signed = self.invites.lock().unwrap_or_else(|e| e.into_inner());
        out.extend(signed.values().cloned());
        let me = hex::encode(me);
        let read: std::collections::BTreeSet<String> = access.iter().map(|(id, _)| hex::encode(id)).collect();
        out.extend(self.held().map(|k| k.all()).unwrap_or_default().into_iter().filter(|r| match kept::Rec::decode(r) {
            Some(kept::Rec::Invites { by, .. }) => by == me && !signed.values().any(|s| s == r),
            Some(kept::Rec::Access { id, .. }) => !read.contains(&id),
            _ => false,
        }));
        out
    }

    /// On the transport now running: its router follows the records, and
    /// this device joins its networks as the person chose
    pub fn run(&self, router: Option<(Arc<Router>, tokio::runtime::Handle, usize)>) {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let (Some((router, rt, endpoint)), Some(keeper)) = (router, self.held()) else {
            *running = None;
            self.joined.lock().unwrap_or_else(|e| e.into_inner()).clear();
            return;
        };
        if running.as_ref().is_some_and(|r| r.endpoint == endpoint) {
            return;
        }
        self.joined.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.listening.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let follow = rt.spawn(commonty_network::follow_records(keeper, router.clone()));
        let (joined, listening, settings) = (self.joined.clone(), self.listening.clone(), self.settings.clone());
        let ports = Ports { held: self.held.clone(), down: self.down.clone() };
        let join = rt.spawn(async move {
            loop {
                keep_joined(&router, &joined, &listening, &settings, &ports).await;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        *running = Some(Running { endpoint, tasks: vec![follow, join] });
    }

    /// On lock: the networks are left with the transport
    pub fn stop(&self) {
        self.run(None);
        *self.let_in.lock().unwrap_or_else(|e| e.into_inner()) = Gate::default();
    }

    // binds a saved forward's port and holds it; one that cannot is down
    fn take_port(&self, local: u16) {
        match std::net::TcpListener::bind(("127.0.0.1", local)) {
            Ok(l) => {
                self.held.lock().unwrap_or_else(|e| e.into_inner()).insert(local, l);
                self.down.lock().unwrap_or_else(|e| e.into_inner()).remove(&local);
            }
            Err(e) => {
                self.down.lock().unwrap_or_else(|e| e.into_inner()).insert(local, e.to_string());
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
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        let local = l.local_addr().map_err(|e| e.to_string())?.port();
        let f = Forward { name: name.into(), port, local };
        s.forwards.push(f.clone());
        self.save(s)?;
        self.held.lock().unwrap_or_else(|e| e.into_inner()).insert(local, l);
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
        if let Some(h) = self.listening.lock().unwrap_or_else(|e| e.into_inner()).remove(&local) {
            h.abort();
        }
        self.held.lock().unwrap_or_else(|e| e.into_inner()).remove(&local);
        self.down.lock().unwrap_or_else(|e| e.into_inner()).remove(&local);
        self.save(s)
    }

    /// Through the system or in the app, from now on
    pub fn set_system(&self, on: bool) -> Result<(), String> {
        let mut s = self.settings();
        s.system = on;
        self.save(s)?;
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
                            Some(Joined::System(i)) => json!({ "system": i }),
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
        let up: Vec<u16> = self.listening.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect();
        let forwards: Vec<Value> = s
            .forwards
            .iter()
            .map(|f| {
                let state = match down.get(&f.local) {
                    Some(e) => json!({ "down": e }),
                    None if up.contains(&f.local) => json!("up"),
                    None => json!("waiting"),
                };
                json!({ "name": f.name, "port": f.port, "local": f.local, "state": state })
            })
            .collect();
        json!({ "networks": nets, "forwards": forwards, "system": s.system, "systemOffered": system_offered() })
    }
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
    cfg!(any(target_os = "linux", target_os = "android"))
}

// the forwards' held ports, and those down
struct Ports {
    held: Arc<Mutex<BTreeMap<u16, std::net::TcpListener>>>,
    down: Arc<Mutex<BTreeMap<u16, String>>>,
}

impl Ports {
    // the port held for a forward; one whose task ended is bound again, and
    // a port it cannot have is down with why
    fn take(&self, local: u16) -> Option<tokio::net::TcpListener> {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner()).remove(&local);
        let l = match held {
            Some(l) => Ok(l),
            None => std::net::TcpListener::bind(("127.0.0.1", local)),
        };
        let l = l.and_then(|l| l.set_nonblocking(true).map(|_| l)).and_then(tokio::net::TcpListener::from_std);
        match l {
            Ok(l) => {
                self.down.lock().unwrap_or_else(|e| e.into_inner()).remove(&local);
                Some(l)
            }
            Err(e) => {
                self.down.lock().unwrap_or_else(|e| e.into_inner()).insert(local, e.to_string());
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
    listening: &Arc<Mutex<BTreeMap<u16, tokio::task::JoinHandle<()>>>>,
    settings: &Arc<Mutex<Settings>>,
    ports: &Ports,
) {
    let s = settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let local: Vec<(NetId, String)> = router.local_nodes();
    joined.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| local.contains(k));
    let missing: Vec<(NetId, String)> = {
        let j = joined.lock().unwrap_or_else(|e| e.into_inner());
        local.iter().filter(|k| !j.contains_key(*k)).cloned().collect()
    };
    for (id, node) in missing {
        let how = if s.system { system::join(router, &id, &node).await } else { None };
        let entry = match how {
            Some(iface) => (Joined::System(iface), None),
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
    listening.lock().unwrap_or_else(|e| e.into_inner()).retain(|p, h| {
        let keep = wanted.contains(p) && !h.is_finished();
        if !keep {
            h.abort();
        }
        keep
    });
    for f in s.forwards {
        if listening.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&f.local) {
            continue;
        }
        // the network's names are whole, `.internal` and all (dns.rs)
        let Some((stack, ip)) = stacks.iter().find_map(|st| st.resolve(&f.name).map(|ip| (st.clone(), ip))) else { continue };
        let Some(l) = ports.take(f.local) else { continue };
        let h = tokio::spawn(stack.forward(l, (ip, f.port).into()));
        listening.lock().unwrap_or_else(|e| e.into_inner()).insert(f.local, h);
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;

    /// The interface's name for a network, from a hash of its whole id
    pub fn iface(id: &NetId) -> String {
        commonty_network::tun::iface_name(id)
    }

    // the interface made by the helper, approved by the person (pkexec asks
    // in the system's own words), then opened here unprivileged
    pub async fn join(router: &Arc<Router>, id: &NetId, node: &str) -> Option<String> {
        let nets = router.networks();
        let n = nets.iter().find(|n| n.id == *id)?;
        let me = n.nodes.iter().find(|x| x.key() == node)?;
        let name = iface(id);
        // an interface of that name is taken only when it was made for this
        // network and carries this node's address; anything else is made anew
        let reuse = commonty_network::tun::ours(&name, id) == Some(true) && commonty_network::tun::has_addr(&name, me.v6);
        let fd = match reuse.then(|| commonty_network::tun::open(&name)) {
            Some(Ok(fd)) => fd,
            _ => {
                let exe = std::env::current_exe().ok()?;
                let v4 = me.v4.map(|a| a.to_string()).unwrap_or_else(|| "-".into());
                let args = ["network-helper".to_string(), "create".into(), name.clone(), hex::encode(id.0), me.v6.to_string(), v4];
                let ok = tokio::task::spawn_blocking(move || std::process::Command::new("pkexec").arg(exe).args(args).status())
                    .await
                    .is_ok_and(|s| s.is_ok_and(|s| s.success()));
                if !ok {
                    eprintln!("network: {name} was not made (not approved, or no polkit)");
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
        Some(name)
    }

    /// The helper, run as root by pkexec: makes the interface for the user
    /// who asked (PKEXEC_UID), only with the network's own addresses
    pub fn helper(args: &[String]) -> Result<(), String> {
        let uid: u32 = std::env::var("PKEXEC_UID").map_err(|_| "run through pkexec")?.parse().map_err(|_| "PKEXEC_UID")?;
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
            _ => Err("network-helper create <name> <network> <v6> <v4|->".into()),
        }
    }
}

#[cfg(target_os = "android")]
mod system {
    use super::*;
    use std::os::fd::{FromRawFd, OwnedFd};

    // One VPN interface for every network (Android has one VpnService):
    // asked for once with the system's own consent, then each network's
    // node carried on it (tun::run_many)
    pub async fn join(router: &Arc<Router>, id: &NetId, node: &str) -> Option<String> {
        let nets = router.networks();
        let local = router.local_nodes();
        // the interface carries every network: made when the first is joined
        let first = local.first()? == &(*id, node.to_string());
        if !first {
            return Some("vpn".into());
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
        let fd = tokio::task::spawn_blocking(move || crate::android::vpn_start(&config.to_string())).await.ok()??;
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let ports = local.iter().filter_map(|(i, n)| router.attach(i, n)).collect();
        let r = router.clone();
        tokio::spawn(async move {
            let e = commonty_network::tun::run_many(r, ports, fd).await;
            eprintln!("network: the VPN interface ended: {e:?}");
            crate::android::vpn_stop();
        });
        Some("vpn".into())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod system {
    use super::*;

    pub async fn join(_: &Arc<Router>, _: &NetId, _: &str) -> Option<String> {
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
        let p = Privnet::default();
        *p.dir.lock().unwrap() = Some(dir.path().to_path_buf());
        let f = p.forward("db.blog.internal", 5432).unwrap();
        assert_eq!(p.forward("db.blog.internal", 5432).unwrap(), f, "the same forward twice is one");
        assert!(p.forward("db.blog", 5432).is_err());
        p.set_system(true).unwrap();
        let back = Settings::read(dir.path());
        assert!(back.system && back.forwards == vec![f.clone()]);
        p.unforward(f.local).unwrap();
        assert!(Settings::read(dir.path()).forwards.is_empty());
    }

    #[test]
    fn a_forwards_port_is_held_from_the_start_and_one_taken_is_shown_down() {
        let dir = tempfile::tempdir().unwrap();
        let p = Privnet::default();
        *p.dir.lock().unwrap() = Some(dir.path().to_path_buf());
        let f = p.forward("db.blog.internal", 5432).unwrap();
        // held: nobody else binds it between the forward and its task
        assert!(std::net::TcpListener::bind(("127.0.0.1", f.local)).is_err());
        let ports = Ports { held: p.held.clone(), down: p.down.clone() };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let l = rt.block_on(async { ports.take(f.local) }).expect("the very listener held");
        assert_eq!(l.local_addr().unwrap().port(), f.local);
        drop(l);
        // saved, and its port taken by another program before the app starts
        let squatter = std::net::TcpListener::bind(("127.0.0.1", f.local)).unwrap();
        let again = Privnet::default();
        let signers = Signers { owner: [1; 32], admins: vec!["k".into()], names: [2; 32], controller: [3; 32] };
        again.keeper(dir.path(), Some(signers)).unwrap();
        let st = again.status(None);
        let shown = &st["forwards"][0];
        assert_eq!(shown["local"].as_u64(), Some(f.local as u64));
        assert!(shown["state"]["down"].as_str().is_some_and(|e| !e.is_empty()), "{st}");
        drop(squatter);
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
