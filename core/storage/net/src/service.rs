use crate::arbiter::Worker;
use crate::config::{place_for, place_id, BoxConfig};
use crate::remote::{RemoteStore, Route};
use crate::removed::{Removed, UsersLog};
use crate::wire::{hex, now, Key, MOST_FRAME};
use commonty_storage::account::{Account, ACCOUNT, ACCOUNT_HEAD};
use commonty_storage::boxes::PieceStore;
use commonty_storage::boxes::Scoped;
use commonty_storage::keys::Signers;
use commonty_storage::locate::{locate_with, UNKNOWN};
use commonty_storage::repair::{run_box_batch, Arbiter, Fleet, FullCheck, Helpers, LocalArbiter, Report, Throttle, WEEK};
use commonty_storage_core::disks::{disk_place, MAX_DISKS};
use commonty_storage_core::place::Place;
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

// one disk as a box tells of it: its number, free and total bytes, and whether it is up
type DiskSaid = (u64, u64, u64, bool);

pub const RELAY_CONTEXT: &str = "commonty relay connect v1\n";

// The box on the house network: Noise over TCP (noise.rs), one frame in and
// one signed answer out at a time, as many connections as callers.
pub async fn direct(
    listener: tokio::net::TcpListener,
    server: Arc<dyn crate::disks::Handle>,
    key: SigningKey,
) -> std::io::Result<()> {
    direct_with(listener, server, key, crate::resource::network().clone()).await
}

// The same against a budget of this server's own.
pub async fn direct_with(
    listener: tokio::net::TcpListener,
    server: Arc<dyn crate::disks::Handle>,
    key: SigningKey,
    budget: crate::resource::Budget,
) -> std::io::Result<()> {
    crate::noise::serve_with(
        listener,
        key,
        Arc::new(move |frame: &[u8]| server.handle(frame)),
        budget,
    )
    .await
}

// The same, and noting for homes (observe.rs) where each box of the list
// that made a request this box took came from: one for this box, fresh and
// signed by a box in the Peer role (Handle::handle_seen), never the users
// log nor a replay. The address stays in memory.
pub async fn direct_observed(
    listener: tokio::net::TcpListener,
    server: Arc<dyn crate::disks::Handle>,
    key: SigningKey,
    observer: Arc<crate::observe::Observer>,
    listed: Arc<crate::listed::Listed>,
) -> std::io::Result<()> {
    crate::noise::serve_from(
        listener,
        key,
        Arc::new(move |frame: &[u8], from: std::net::SocketAddr| {
            let (answer, seen) = server.handle_seen(frame);
            if let Some(k) = seen.filter(|k| listed.has(k)) {
                observer.note(k, from, now());
            }
            answer
        }),
    )
    .await
}

// The relay leg: the box dials out (it is behind a home router), proves its
// key, and answers what comes down the socket. A frame is a 4-byte id and the
// request; the answer goes back under the same id.
pub async fn relay(server: Arc<dyn crate::disks::Handle>, key: SigningKey, base: String) {
    let mut wait = 1;
    loop {
        match relay_once(&server, &key, &base).await {
            Ok(()) => wait = 1,
            Err(e) => {
                eprintln!("relay: {e}");
                wait = (wait * 2).min(60);
            }
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

pub fn connect_url(key: &SigningKey, base: &str, at: u64) -> String {
    let me = hex(&key.verifying_key().to_bytes());
    let sig = key.sign(format!("{RELAY_CONTEXT}{me}\n{at}").as_bytes());
    let ws = base
        .trim_end_matches('/')
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);
    format!(
        "{ws}/relay/connect?box={me}&at={at}&sig={}",
        hex(&sig.to_bytes())
    )
}

// what an answer on its way out still holds: its slot, or its place among
// other boxes' short questions
enum Held {
    Slot { _slot: tokio::sync::OwnedSemaphorePermit },
    Glance { _pass: commonty_transport::lane::Pass },
}

// A frame off the relay is read already, so it waits here for its slot, its
// bytes counted (a small one as 64 KiB: a task each): never "busy" at once,
// which a box of 0.46 takes for a lost piece. The key a frame names only
// picks where it waits; `handle` checks the signature
async fn relay_admit(server: &Arc<dyn crate::disks::Handle>, budget: &crate::resource::Budget, frame: &[u8]) -> Option<Held> {
    let from = crate::wire::Request::said(frame).map(|(_, _, from)| from).filter(|k| server.is_box(k));
    if let Some(key) = from {
        if crate::wire::Request::glance(frame, crate::resource::GLANCE).is_some() {
            if let Some(pass) = budget.glances.take(commonty_transport::NodeKey(key)) {
                return Some(Held::Glance { _pass: pass });
            }
        }
    }
    let line = if from.is_some() { &budget.boxes_waiting } else { &budget.waiting };
    let _waiting = line.clone().try_acquire_many_owned(frame.len().max(64 << 10) as u32).ok()?;
    let slot = tokio::time::timeout(budget.busy_wait, budget.frames.clone().acquire_owned()).await.ok()?.ok()?;
    Some(Held::Slot { _slot: slot })
}

async fn relay_once(server: &Arc<dyn crate::disks::Handle>, key: &SigningKey, base: &str) -> Result<(), String> {
    let url = connect_url(key, base, now());
    let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MOST_FRAME + 64))
        .max_frame_size(Some(MOST_FRAME + 64));
    let (ws, _) = tokio::time::timeout(Duration::from_secs(20),
        tokio_tungstenite::connect_async_with_config(url, Some(config), false))
        .await.map_err(|_| "relay handshake timed out".to_string())?
        .map_err(|e| e.to_string())?;
    eprintln!("relay: connected to {base}");
    let (mut tx, mut rx) = ws.split();
    let (out, mut outq) = tokio::sync::mpsc::channel::<(Message, Option<Held>)>(4);
    let mut handlers = tokio::task::JoinSet::new();
    let mut writer = tokio::spawn(async move {
        while let Some((m, _permit)) = outq.recv().await {
            if !matches!(tokio::time::timeout(crate::resource::FRAME_TIME, tx.send(m)).await, Ok(Ok(()))) {
                break;
            }
        }
    });
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    let mut incoming_deadline = tokio::time::Instant::now() + crate::resource::FRAME_TIME;
    let result = loop {
        tokio::select! {
            _ = &mut writer => break Err("relay response writer stopped".to_string()),
            _ = tokio::time::sleep_until(incoming_deadline) => break Err("relay receive timed out".to_string()),
            _ = ping.tick() => {
                if out.send((Message::Ping(Vec::new().into()), None)).await.is_err() {
                    break Err("closed".to_string());
                }
            }
            _ = handlers.join_next(), if !handlers.is_empty() => {}
            m = rx.next() => {
                incoming_deadline = tokio::time::Instant::now() + crate::resource::FRAME_TIME;
                match m {
                Some(Ok(Message::Binary(data))) if data.len() > 4 => {
                    let s = server.clone();
                    let out = out.clone();
                    let k = key.clone();
                    handlers.spawn(async move {
                        let id: [u8; 4] = data[..4].try_into().expect("relay header checked");
                        let frame = data.slice(4..);
                        drop(data);
                        // a placement never comes through the Cloudflare relay
                        if let Ok((req, rid)) = crate::wire::Request::open(&frame) {
                            if req.op == crate::wire::Op::Place {
                                let mut msg = id.to_vec();
                                msg.extend_from_slice(&crate::wire::Answer::status(crate::wire::Status::Refused, "never through the relay").seal(&k, &rid));
                                let _ = out.send((Message::Binary(msg.into()), None)).await;
                                return;
                            }
                        }
                                                let Some(held) = relay_admit(&s, crate::resource::network(), &frame).await else {
                            let mut msg = id.to_vec();
                            msg.extend_from_slice(crate::wire::BUSY);
                            let _ = out.send((Message::Binary(msg.into()), None)).await;
                            return;
                        };
                        let Ok((answer, held)) = tokio::task::spawn_blocking(move || (s.handle(&frame), held)).await else { return; };
                        if answer.len() > MOST_FRAME { return; }
                        let mut msg = Vec::with_capacity(4 + answer.len());
                        msg.extend_from_slice(&id);
                        msg.extend_from_slice(&answer);
                        drop(answer);
                        let _ = out.send((Message::Binary(msg.into()), Some(held))).await;
                    });
                }
                Some(Ok(Message::Close(_))) | None => break Ok(()),
                Some(Ok(_)) => {}
                Some(Err(e)) => break Err(e.to_string()),
                }
            }
        }
    };
    handlers.abort_all();
    writer.abort();
    result
}

// A box's own repair: its piece store, the other boxes through the network,
// and the Worker's leases.
pub struct Repairer {
    // advisory peer observations; one per daemon, shared by its disks
    pub peers: Arc<crate::resource::PeerCache>,
    pub cfg: BoxConfig,
    // the owners its sealed settings list, besides the log's members
    pub owners: Vec<Key>,
    pub stores: Vec<Arc<dyn PieceStore>>,
    pub places: Vec<commonty_storage_core::place::Place>,
    // who grants leases: the Worker, told whose each is, or this box's own
    // arbiter with no Worker
    pub arbiter: Arc<dyn Arbiter>,
    pub worker: Option<Worker>,
    // repair's share of the home connection (cfg.repair_rate)
    pub throttle: Arc<Throttle>,
    started: u64,
    // the TPM's signature over this box's key, given to the Worker until taken
    pub binding: Option<(u64, String)>,
    bound: std::sync::atomic::AtomicBool,
    // the addresses (and the relay) last told with the binding
    // and when: told again once a day, so readers know they are current
    told: Mutex<Option<Told>>,
    // the relay this box offers, when it runs one (relay_check)
    pub relay: std::sync::OnceLock<Arc<crate::relay_check::RelayRole>>,
    seen: Mutex<HashMap<u64, u64>>,
    // by place, the rounds in a row that asked it and heard nothing, and when
    // the last was asked
    missed: Mutex<HashMap<u64, (u32, std::time::Instant)>>,
    // what boxes that stay silent leave to do before anything else
    urgent: Mutex<Urgent>,
    // the other boxes silent past their time, by name, and since when
    quiet_boxes: Mutex<Vec<(String, u64)>>,
    // the doubles counted so far in this look at every stripe, and in the last
    doubles: Mutex<(usize, usize)>,
    // how long each holder has not served its piece (repair::Quiet)
    quiet: commonty_storage::repair::Quiet,
    // each place's box name, and where the Worker last said each box is
    names: Vec<String>,
    located: Mutex<HashMap<u64, (String, String)>>,
    // the owners an admin removed, and where the box learns of them
    pub removed: Arc<Removed>,
    pub users: Option<Arc<UsersLog>>,
    // accounts their owners closed, erased here after 90 days of signed time
    pub closures: Option<Arc<crate::closed::Closures>>,
    // this box's other disks: each one's place and store, None while it is
    // down (commonty_storage_core::disks)
    pub own_disks: Vec<(u64, Option<Arc<dyn PieceStore>>)>,
    // each peer's key and ways to it, to reach its other disks; and the
    // disks each last said it has, kept while it does not answer
    peer_ways: Vec<(Key, Vec<Route>)>,
    own_key: Arc<SigningKey>,
    peer_disks: Mutex<HashMap<(Key, u64), Arc<dyn PieceStore>>>,
    // the transport the other boxes are reached on first, when it runs
    pub link: Option<Arc<crate::link::Link>>,
    // the boxes the storage Worker signs for (listed.rs), and a store for
    // each as last reached, kept while its ways stay the same
    listed: Option<Arc<crate::listed::Listed>>,
    listed_stores: Mutex<HashMap<Key, Reached>>,
    // when the last round began: the next reads in full the pieces whose
    // turn fell since (FullCheck)
    scan: Mutex<Option<Scan>>,
    startup_cycles: std::sync::atomic::AtomicU8,
    // the Cloudflare relay's budget the stores made from the list count
    // against: this process's (relay_budget::global) unless given
    relay_budget: Option<Arc<crate::relay_budget::RelayBudget>>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Scan {
    owner: String,
    after: String,
    completed_since: u64,
    cycle_started: u64,
    #[serde(default)] failed: bool,
}

// a listed box's store, and the ways it was made with
type Reached = (Vec<Route>, Arc<dyn PieceStore>);

struct Members {
    stores: Vec<Arc<dyn PieceStore>>,
    places: Vec<Place>,
    names: Vec<String>,
    ways: Vec<(Key, Vec<Route>)>,
}

// the ways to a box: the transport first, then where it answers on a
// shared network, then the Cloudflare relay
fn routes_to(cfg: &BoxConfig, linked: bool, pk: &Key, addrs: &[String]) -> Vec<Route> {
    let mut routes = Vec::new();
    if linked {
        let mut net = commonty_transport::NodeAddr::new(commonty_transport::NodeKey(*pk));
        net.direct = addrs.iter().filter_map(|a| a.strip_prefix("udp://")?.parse().ok()).collect();
        net.relays = cfg.via.clone();
        if !net.direct.is_empty() || !net.relays.is_empty() {
            routes.push(Route::Net(net));
        }
    }
    routes.extend(addrs.iter().filter(|a| !a.starts_with("udp://")).cloned().map(Route::Direct));
    if let Some(r) = &cfg.relay {
        routes.push(Route::Relay(r.clone()));
    }
    routes
}

fn remote_store(key: &SigningKey, link: &Option<Arc<crate::link::Link>>, pk: &Key, routes: Vec<Route>, budget: Option<&Arc<crate::relay_budget::RelayBudget>>) -> Arc<dyn PieceStore> {
    let remote = RemoteStore::new(*pk, Arc::new(key.clone()), routes);
    let remote = match budget {
        Some(b) => remote.with_budget(b.clone()),
        None => remote,
    };
    Arc::new(match link {
        Some(l) => remote.with_link(l.clone()),
        None => remote,
    })
}

// every box's store as one owner's space of it
fn scoped(fleet: &Fleet, owner: &Key) -> Fleet {
    Fleet {
        places: fleet.places.clone(),
        stores: fleet.stores.iter().map(|s| s.clone().map(|s| Arc::new(Scoped::new(s, owner)) as Arc<dyn PieceStore>)).collect(),
    }
}

// The stripes boxes now silent leave this one to rebuild, those with no spare
// piece first: taken a batch at a time between rounds, as the ordinary look at
// every stripe, 32 a round, reaches the last of 10,000 after a day
#[derive(Default)]
struct Urgent {
    silent: BTreeSet<u64>,
    // the last round's, asked again only of the silent ones
    fleet: Option<Fleet>,
    // each with its owner
    bare: VecDeque<(Key, String)>,
    spare: VecDeque<(Key, String)>,
    homeless: usize,
}
// stripes a batch takes, as a round's
const BATCH: usize = 32;
/// Between two batches, and when the next has to wait for the repair budget.
pub const URGENT_PAUSE: std::time::Duration = std::time::Duration::from_secs(1);
pub const URGENT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

// a place asked at `at` that did not answer; one question counts once,
// however many disks' rounds share it (resource::PeerCache)
fn miss(missed: &mut HashMap<u64, (u32, std::time::Instant)>, place: u64, at: std::time::Instant) {
    let was = missed.get(&place).copied();
    if was.is_none_or(|(_, last)| at > last) {
        missed.insert(place, (was.map_or(0, |(n, _)| n).saturating_add(1), at));
    }
}

// the addresses, the relay and its check, and when they were told
type Told = (Vec<String>, Option<(commonty_transport::RelaySpec, bool)>, u64);

impl Repairer {
    pub fn new(
        cfg: &BoxConfig,
        key: &SigningKey,
        local: Arc<dyn PieceStore>,
    ) -> Result<Repairer, commonty_storage::Error> {
        Repairer::linked(cfg, key, local, None)
    }

    // with the transport: each other box on it first, then as before
    pub fn linked(
        cfg: &BoxConfig,
        key: &SigningKey,
        local: Arc<dyn PieceStore>,
        link: Option<Arc<crate::link::Link>>,
    ) -> Result<Repairer, commonty_storage::Error> {
        let me = key.verifying_key().to_bytes();
        let mut stores: Vec<Arc<dyn PieceStore>> = vec![local];
        let mut places = vec![cfg.place(&me)];
        let mut names = vec![cfg.name.clone()];
        let mut peer_ways = Vec::new();
        for p in &cfg.peers {
            names.push(p.name.clone());
            let pk = p.key()?;
            let routes = routes_to(cfg, link.is_some(), &pk, &p.addrs);
            stores.push(remote_store(key, &link, &pk, routes.clone(), None));
            peer_ways.push((pk, routes));
            places.push(place_for(&pk, &p.region, &p.home, &p.name));
        }
        let receipts = cfg.worker_key()?;
        let worker_for = |k: &SigningKey| {
            cfg.worker.as_ref().map(|w| {
                let mut w = Worker::new(w, Arc::new(k.clone()));
                w.receipts = receipts;
                w
            })
        };
        let owners = cfg.owner_keys()?;
        // one arbiter for every owner: each lease names its owner
        let arbiter: Arc<dyn Arbiter> = match worker_for(key) {
            Some(w) => Arc::new(w),
            None => Arc::new(LocalArbiter::new()?),
        };
        Ok(Repairer {
            cfg: cfg.clone(),
            owners,
            stores,
            places,
            arbiter,
            worker: worker_for(key),
            // its own allowance; a daemon gives all its disks one (commonty-storage-box)
            throttle: Arc::new(Throttle::new(cfg.repair_rate)),
            started: now(),
            binding: None,
            bound: std::sync::atomic::AtomicBool::new(false),
            told: Mutex::new(None),
            seen: Mutex::new(HashMap::new()),
            missed: Mutex::new(HashMap::new()),
            urgent: Mutex::new(Urgent::default()),
            quiet_boxes: Mutex::new(Vec::new()),
            doubles: Mutex::new((0, 0)),
            quiet: commonty_storage::repair::Quiet::open(cfg.state(), "repair-quiet.json", cfg.time_scale),
            names,
            located: Mutex::new(HashMap::new()),
            relay: std::sync::OnceLock::new(),
            removed: Arc::new(Removed::load(cfg.state(), cfg.removed_grace)?),
            peers: Arc::new(crate::resource::PeerCache::default()),
            users: cfg.users_log()?.map(Arc::new),
            closures: match cfg.users {
                // beside removed.json, in the server's own state: with retention the
                // store's root is the retention authority's
                Some(_) => Some(Arc::new(crate::closed::Closures::load(cfg.state(), cfg.time_policy(), Box::new(crate::closed::Roughtime))?)),
                None => None,
            },
            own_disks: Vec::new(),
            peer_ways,
            own_key: Arc::new(key.clone()),
            peer_disks: Mutex::new(HashMap::new()),
            link,
            listed: None,
            listed_stores: Mutex::new(HashMap::new()),
            scan: Mutex::new(None),
            startup_cycles: std::sync::atomic::AtomicU8::new(1),
            relay_budget: None,
        })
    }

    // the stores made from the list count against `budget` (a test's)
    pub fn with_relay_budget(mut self, budget: Arc<crate::relay_budget::RelayBudget>) -> Repairer {
        self.relay_budget = Some(budget);
        self
    }

    fn budgeted(&self, r: RemoteStore) -> RemoteStore {
        match &self.relay_budget {
            Some(b) => r.with_budget(b.clone()),
            None => r,
        }
    }

    // the other boxes the storage Worker signs for, besides the settings' peers
    pub fn with_listed(mut self, listed: Arc<crate::listed::Listed>) -> Repairer {
        self.listed = Some(listed);
        self
    }

    // This box, the peers its settings name, then every other box the
    // Worker lists now: stores, places, names and ways to each, in the same
    // order (index 0 is this box, with no way)
    fn members(&self) -> Members {
        let mut m = Members {
            stores: self.stores.clone(),
            places: self.places.clone(),
            names: self.names.clone(),
            ways: self.peer_ways.clone(),
        };
        let Some(listed) = &self.listed else {
            return m;
        };
        let me = self.own_key.verifying_key().to_bytes();
        let mut cache = self.listed_stores.lock().unwrap_or_else(|e| e.into_inner());
        let boxes = listed.boxes();
        // a box the list no longer holds goes from the cache too
        cache.retain(|k, _| boxes.iter().any(|b| &b.key == k));
        for b in boxes {
            if b.key == me || m.ways.iter().any(|(k, _)| *k == b.key) {
                continue;
            }
            let routes = routes_to(&self.cfg, self.link.is_some(), &b.key, &b.addrs);
            let store = match cache.get(&b.key) {
                Some((r, st)) if *r == routes => st.clone(),
                _ => {
                    let st = remote_store(self.own_key.as_ref(), &self.link, &b.key, routes.clone(), self.relay_budget.as_ref());
                    cache.insert(b.key, (routes.clone(), st.clone()));
                    st
                }
            };
            m.stores.push(store);
            m.places.push(place_for(&b.key, UNKNOWN, UNKNOWN, &b.name));
            m.names.push(b.name);
            m.ways.push((b.key, routes));
        }
        m
    }

    // every box as the fleet's public files reach it (public_fetch.rs):
    // this one through `local` (its own gate), then the others, each with its key
    pub fn public_boxes(&self, local: Arc<dyn PieceStore>) -> Vec<(String, Arc<dyn PieceStore>)> {
        let m = self.members();
        let me = hex(&self.own_key.verifying_key().to_bytes());
        let mut out = vec![(me, local)];
        out.extend(m.ways.iter().zip(m.stores.iter().skip(1)).map(|((k, _), s)| (hex(k), s.clone())));
        out
    }

    // The owners whose spaces this box repairs, but those removed: the
    // owners its settings list and, with the users service, every space it
    // holds (it took writes there only for one it served; a removal is
    // learned at the start of each round)
    pub fn serving(&self) -> Vec<Key> { self.serving_checked().unwrap_or_default() }

    fn serving_checked(&self) -> std::io::Result<Vec<Key>> {
        let mut all = self.owners.clone();
        if self.users.is_some() { all.extend(spaces_checked(self.stores[0].as_ref())?); }
        all.sort(); all.dedup();
        let mut served = Vec::new();
        for owner in all {
            if self.removed.has(&owner) { continue; }
            if let Some(users) = &self.users {
                if !users.allows(&owner, commonty_accounts_core::policy::Purpose::InternalRepair, now()).map_err(std::io::Error::other)? { continue; }
            }
            served.push(owner);
        }
        Ok(served)
    }

    // Members an admin removed, from the users service's log checked whole:
    // noted the first time, never forgotten. Kept as it was when the log
    // does not come or does not check out.
    pub fn learn_removals(&self) {
        let Some(u) = &self.users else {
            return;
        };
        match u.removed() {
            Ok(roots) => match self.removed.note(&roots, now()) {
                Ok(new) if !new.is_empty() => eprintln!(
                    "removed: {} legacy member(s) removed; erasure requires an accepted terminal policy",
                    new.len()
                ),
                Ok(_) => {}
                Err(e) => eprintln!("removed: not kept: {e}"),
            },
            Err(e) => eprintln!("removed: {e}"),
        }
    }

    // No local grace timer authorizes deletion. A terminal purge in the same
    // ordered log as extensions cannot be followed by an accepted extension.
    // Closed accounts (closed.rs): noted when first seen, erased from this
    // disk once the log holds the expiry and signed time says 90 days passed
    pub fn erase_closed(&self) -> u64 {
        let (Some(users), Some(c)) = (&self.users, &self.closures) else { return 0 };
        let closed = match users.closures() {
            Ok(v) => v,
            Err(e) => {
                eprintln!("closed: the users log, not read: {e}");
                return 0;
            }
        };
        match c.pass(&self.cfg.data, &closed) {
            Ok(n) => {
                if n > 0 {
                    eprintln!("closed: a closed account's space erased, {n} bytes");
                }
                n
            }
            Err(e) => {
                eprintln!("closed: {e}");
                0
            }
        }
    }

    pub fn erase_removed(&self) -> u64 {
        let Some(users) = &self.users else { return 0 };
        let decisions = match users.purges() {
            Ok(v) => v,
            Err(e) => { eprintln!("purge deferred: {e}"); return 0; }
        };
        let mut freed = 0;
        for decision in decisions {
            match self.removed.erase_decision(&self.cfg.data, &decision) {
                Ok(n) => {
                    freed += n;
                    eprintln!("removed: a removed owner's space erased, {n} bytes");
                }
                Err(e) => eprintln!("removed: not erased: {e}"),
            }
        }
        freed
    }

    // the repair of one of the box's disks: its place is that disk's
    pub fn on_disk(mut self, disk: u64) -> Repairer {
        self.places[0].id = disk_place(self.places[0].id, disk);
        self
    }

    /// One daemon's disks share its peer observations and its repair allowance.
    pub fn sharing_daemon(mut self, peers: &Arc<crate::resource::PeerCache>, throttle: &Arc<Throttle>) -> Repairer {
        self.peers = peers.clone();
        self.throttle = throttle.clone();
        self
    }

    pub fn my_place(&self) -> u64 {
        self.places[0].id
    }

    // which boxes answer, and with how much room, asked all at once
    pub fn fleet(&self) -> Fleet {
        let members = self.members();
        let indices: Vec<_> = (0..members.stores.len()).collect();
        let observed = crate::resource::poll(&indices, |i| {
            let st = &members.stores[*i];
            if *i == 0 {
                return crate::resource::PeerObservation { free: st.free().ok(), disks: None, asked: true, at: std::time::Instant::now() };
            }
            let (key, routes) = &members.ways[*i - 1];
            let route_id = *blake3::hash(format!("{routes:?}").as_bytes()).as_bytes();
            self.peers.observe((*key, route_id), || {
                let at = std::time::Instant::now();
                let free = st.free();
                let asked = !free.as_ref().is_err_and(crate::relay_budget::held_back);
                let disks = if free.is_ok() { st.disks().ok() } else { None };
                crate::resource::PeerObservation { free: free.ok(), disks, asked, at }
            })
        });
        let free: Vec<_> = observed.iter().map(|o| o.free).collect();
        let asked: Vec<_> = observed.iter().map(|o| (o.asked, o.at)).collect();
        let t = now();
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut places = members.places.clone();
        // with a Worker, a box is where it saw it, or in the unknown region
        // and home: never where the config says
        if self.worker.as_ref().is_some_and(|w| w.receipts.is_some()) {
            let located = self.located.lock().unwrap_or_else(|e| e.into_inner());
            let unknown = (UNKNOWN.to_string(), UNKNOWN.to_string());
            for (p, name) in places.iter_mut().zip(&members.names) {
                let (region, home) = located.get(&p.id).unwrap_or(&unknown);
                let at = place_for(&[0; 32], region, home, name);
                (p.region, p.home, p.box_id) = (at.region, at.home, at.box_id);
            }
        }
        let mut missed = self.missed.lock().unwrap_or_else(|e| e.into_inner());
        for ((p, f), (asked, at)) in places.iter_mut().zip(&free).zip(&asked) {
            p.up = f.is_some();
            p.free = f.unwrap_or(0);
            if p.up {
                seen.insert(p.id, t);
                missed.remove(&p.id);
            } else if *asked {
                miss(&mut missed, p.id, *at);
            }
        }
        let mut stores: Vec<Option<Arc<dyn PieceStore>>> = members.stores.iter().cloned().map(Some).collect();
        // every other disk is a place too, in its box: this box's own, and
        // each peer's as it says (a peer that does not answer, its disks as
        // last said, down)
        let base = places.clone();
        for (id, st) in &self.own_disks {
            let f = st.as_ref().and_then(|st| st.free().ok());
            match f {
                Some(_) => { missed.remove(id); }
                None => miss(&mut missed, *id, std::time::Instant::now()),
            }
            places.push(Place { id: *id, up: f.is_some(), free: f.unwrap_or(0), ..base[0] });
            stores.push(st.clone());
        }
        // what each peer box says of its disks, or nothing from one that is down
        let said: Vec<Option<Vec<DiskSaid>>> = observed.into_iter().skip(1).map(|o| o.disks).collect();
        let mut known = self.peer_disks.lock().unwrap_or_else(|e| e.into_inner());
        known.retain(|(pk, _), _| members.ways.iter().any(|(key, _)| key == pk));
        for (i, said) in (1..members.stores.len()).zip(said) {
            let (pk, routes) = &members.ways[i - 1];
            if let Some(disks) = &said {
                for (d, ..) in disks.iter().filter(|x| x.0 > 0 && x.0 < MAX_DISKS) {
                    known.entry((*pk, *d)).or_insert_with(|| {
                        Arc::new({
                            let r = self.budgeted(RemoteStore::new(*pk, self.own_key.clone(), routes.clone()).on_disk(*d));
                            match &self.link {
                                Some(l) => r.with_link(l.clone()),
                                None => r,
                            }
                        })
                    });
                }
            }
            let mut mine: Vec<_> = known.iter().filter(|((j, _), _)| j == pk).map(|((_, d), st)| (*d, st.clone())).collect();
            mine.sort_by_key(|x| x.0);
            for (d, st) in mine {
                // never a place another box or disk already is (admit_disk)
                let taken: Vec<u64> = places.iter().map(|p| p.id).collect();
                let Some(id) = commonty_storage_core::disks::admit_disk(&taken, base[i].id, d) else {
                    continue;
                };
                let now_said = said.as_ref().and_then(|v| v.iter().find(|x| x.0 == d));
                let (up, free) = match now_said {
                    Some((_, f, _, up)) => (*up, if *up { *f } else { 0 }),
                    None => (false, 0),
                };
                if up {
                    seen.insert(id, t);
                    missed.remove(&id);
                } else if asked[i].0 {
                    miss(&mut missed, id, asked[i].1);
                }
                places.push(Place { id, up, free, ..base[i] });
                stores.push(Some(st));
            }
        }
        Fleet { places, stores }
    }

    // The reach book from up to two other boxes of the list, picked at
    // random, merged into this box's (docs/design/addresses.md, Reach
    // records): over the transport or a shared network where the book
    // already says how, else through the Cloudflare relay, sealed. Returns
    // how many records were newer.
    pub fn pull_book(&self) -> usize {
        self.pull_book_at(now(), true)
    }

    // An hour's round of it at `t`, or between two only from the boxes whose
    // time to be asked again has come (book_asks.rs)
    pub fn pull_book_at(&self, t: u64, round: bool) -> usize {
        let (Some(listed), Ok(Some(worker))) = (&self.listed, self.cfg.worker_key()) else {
            return 0;
        };
        let me = self.own_key.verifying_key().to_bytes();
        let boxes: Vec<_> = listed.boxes().into_iter().filter(|b| b.key != me).collect();
        let keys: Vec<Key> = boxes.iter().map(|b| b.key).collect();
        let ask = {
            let mut asks = listed.asks();
            if round {
                asks.round(&keys)
            } else {
                asks.know(&keys, &listed.missing(&me), t);
                asks.due(t)
            }
        };
        let mut taken = 0;
        for key in ask {
            let Some(b) = boxes.iter().find(|b| b.key == key) else { continue };
            let routes = routes_to(&self.cfg, self.link.is_some(), &b.key, &b.addrs);
            // first contact may go through the Cloudflare relay: urgent, as
            // the book is what takes this box's traffic off it
            let mut store = self.budgeted(RemoteStore::new(b.key, self.own_key.clone(), routes)).urgency(crate::relay_budget::Urgency::Urgent);
            if let Some(l) = &self.link {
                store = store.with_link(l.clone());
            }
            match crate::reach::ask(&store, &worker) {
                Ok(book) => {
                    taken += listed.take_book(book);
                    // one whose own record does not count (its clock is days
                    // off) is not asked every few seconds for it
                    if listed.missing(&me).contains(&key) {
                        listed.asks().failed(key, t);
                    } else {
                        listed.asks().answered(&key);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => listed.asks().held_back(key, t),
                Err(e) => {
                    eprintln!("reach book: not from {}: {e}", b.name);
                    listed.asks().failed(key, t);
                }
            }
        }
        listed.asks().know(&keys, &listed.missing(&me), t);
        taken
    }

    // when the next box is to be asked again, if any is
    pub fn book_next(&self) -> Option<u64> {
        self.listed.as_ref()?.asks().next()
    }

    // tells the Worker which network key is this box's, once it takes it,
    // and again whenever the addresses it answers on change
    pub fn bind(&self) {
        use std::sync::atomic::Ordering;
        let (Some(w), Some((at, sig))) = (&self.worker, &self.binding) else {
            return;
        };
        let mut addrs = lan_addrs(&self.cfg.listen);
        if let Some(link) = &self.link {
            let found = link.transport().map(|t| t.addr().direct).unwrap_or_default();
            addrs = with_transport(addrs, &found);
        }
        let t = now();
        let relay = self.relay.get().and_then(|r| r.record(t));
        let told = self.told.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let same = told.as_ref().is_some_and(|(a, r, at)| *a == addrs && *r == relay && t.saturating_sub(*at) < 24 * 60 * 60);
        if self.bound.load(Ordering::Relaxed) && same {
            return;
        }
        match w.bind(&self.cfg.name, *at, sig, &addrs, relay.as_ref()) {
            Ok(own) => {
                // this box's own record, for the book it hands out
                if let Some(listed) = &self.listed {
                    listed.take_own(own);
                }
                self.bound.store(true, Ordering::Relaxed);
                *self.told.lock().unwrap_or_else(|e| e.into_inner()) = Some((addrs, relay, t));
            }
            Err(e) => eprintln!("bind: not taken: {e}"),
        }
    }

    // a box's home, as the Worker last signed where it is
    pub fn home_of(&self, key: &Key) -> Option<String> {
        let unknown = commonty_storage::locate::UNKNOWN;
        self.located
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&place_id(key))
            .map(|(_, h)| h.clone())
            .filter(|h| h != unknown)
    }

    // Where the boxes are, as the Worker signed it, with homes any served
    // owner's device named. Kept as it was when the Worker does not answer.
    pub fn relocate(&self) {
        let Some(w) = &self.worker else {
            return;
        };
        let Some(worker_key) = w.receipts else {
            return;
        };
        // regions from the Worker; homes from what the boxes saw of each
        // other and the owners' names, both in the reach book
        let seen = match w.where_now() {
            Ok((seen, _)) => seen,
            Err(e) => {
                eprintln!("where: not heard: {e}");
                return;
            }
        };
        let (homes, named) = self.listed.as_ref().map(|l| l.homes()).unwrap_or_default();
        // a name counts only from the fleet owner's devices (the owners the
        // box's sealed settings list), never another member's
        // the book's names are checked already (Listed::homes, by the piece
        // server's fleet_named_ok); again here, never an owner removed
        let signers: Vec<Signers> = self
            .owners
            .iter()
            .filter(|o| !self.removed.has(o))
            .map(|o| signers_in(&Scoped::new(self.stores[0].clone(), o), o))
            .collect();
        let t = now();
        let located = locate_with(&seen, &named, &worker_key, &|n| {
            crate::reach::named_ok(n, t) && signers.iter().any(|s| n.valid(s))
        }, &homes);
        *self.located.lock().unwrap_or_else(|e| e.into_inner()) = located.into_iter().collect();
    }

    // How long each place has been silent, at `t`. Two rounds in a row have
    // to ask in vain before the time counts: one miss was silence for as long
    // as rounds are apart, which is past ten minutes when a round takes five
    // or the fleet is quiet (relay_budget::stretch), and a round the relay's
    // budget held back asked nobody. `held`: nobody is silent (stay_silent)
    fn silence(&self, t: u64, held: bool) -> impl Fn(u64) -> u64 {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let missed = self.missed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (scale, started) = (self.cfg.time_scale.max(1), self.started);
        move |place| {
            if held || missed.get(&place).is_none_or(|(n, _)| *n < 2) {
                return 0;
            }
            let last = seen.get(&place).copied().unwrap_or(started);
            t.saturating_sub(last).saturating_mul(scale)
        }
    }

    // The other boxes' places silent long enough to rebuild around. Each is
    // asked once more first, itself and now: what a round heard may be half a
    // minute old (resource::PeerCache), and one that came back meanwhile was
    // rebuilt around. When most of the others are silent it is more likely
    // this box's own link: none is rebuilt around, and how many is said
    fn stay_silent(&self, fleet: &mut Fleet, t: u64) -> (BTreeSet<u64>, usize) {
        use commonty_storage_core::repair::URGENT_AFTER;
        let own: BTreeSet<u64> = self.places.first().into_iter().map(|p| p.id).chain(self.own_disks.iter().map(|(id, _)| *id)).collect();
        let long = {
            let silence = self.silence(t, false);
            move |p: &Place| !own.contains(&p.id) && !p.up && silence(p.id) >= URGENT_AFTER
        };
        for i in 0..fleet.places.len() {
            if !long(&fleet.places[i]) {
                continue;
            }
            let Some(Ok(free)) = fleet.stores[i].as_ref().map(|s| s.free()) else { continue };
            let p = &mut fleet.places[i];
            (p.up, p.free) = (true, free);
            self.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(p.id, now());
            self.missed.lock().unwrap_or_else(|e| e.into_inner()).remove(&p.id);
        }
        let silent: BTreeSet<u64> = fleet.places.iter().filter(|p| long(p)).map(|p| p.id).collect();
        let members = self.members();
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        *self.quiet_boxes.lock().unwrap_or_else(|e| e.into_inner()) = members.places.iter().zip(&members.names).skip(1)
            .filter(|(p, _)| silent.contains(&p.id))
            .map(|(p, name)| (name.clone(), seen.get(&p.id).copied().unwrap_or(self.started)))
            .collect();
        let boxes = |of: &dyn Fn(&Place) -> bool| fleet.places.iter().filter(|p| of(p)).map(|p| p.box_id).collect::<BTreeSet<_>>();
        let mine = fleet.places[0].box_id;
        let others = boxes(&|p| p.box_id != mine).len();
        let gone = boxes(&|p| silent.contains(&p.id)).len();
        if gone >= 2 && gone * 2 > others {
            return (BTreeSet::new(), gone);
        }
        (silent, 0)
    }

    // the records looked through for what the silent boxes leave in danger:
    // when that is another set of boxes, and again each round after, as what
    // could not be done waits there
    fn look_for_urgent(&self, fleet: &Fleet, silent: &BTreeSet<u64>, t: u64) {
        let mut u = self.urgent.lock().unwrap_or_else(|e| e.into_inner());
        if silent.is_empty() {
            *u = Urgent::default();
            return;
        }
        if u.silent == *silent && !u.bare.is_empty() {
            u.fleet = Some(fleet.clone());
            return;
        }
        let day: BTreeSet<u64> = {
            let silence = self.silence(t, false);
            silent.iter().copied().filter(|p| silence(*p) >= commonty_storage_core::repair::RELAXED_AFTER).collect()
        };
        *u = Urgent { silent: silent.clone(), fleet: Some(fleet.clone()), ..Urgent::default() };
        for owner in self.serving() {
            match commonty_storage::repair::endangered(&scoped(fleet, &owner), 0, silent) {
                Ok(found) => {
                    u.homeless += found.homeless;
                    u.bare.extend(found.bare.into_iter().map(|n| (owner, n)));
                    // one with a spare piece waits a day, as in any round
                    if !day.is_empty() {
                        u.spare.extend(found.spare.into_iter().map(|n| (owner, n)));
                    }
                }
                Err(e) => eprintln!("repair: what a silent box leaves not looked up: {e}"),
            }
        }
        if !u.bare.is_empty() || !u.spare.is_empty() {
            eprintln!("repair: {} box place(s) silent: {} stripe(s) with no spare first, then {} with one", silent.len(), u.bare.len(), u.spare.len());
        }
    }

    /// The other boxes silent past their time, by name, and since when.
    pub fn quiet_boxes(&self) -> Vec<(String, u64)> {
        self.quiet_boxes.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn urgent_left(&self) -> usize {
        let u = self.urgent.lock().unwrap_or_else(|e| e.into_inner());
        u.bare.len() + u.spare.len()
    }

    /// The next batch of what silent boxes leave to do, and how long to wait
    /// before another; None when nothing is left. The silent boxes are asked
    /// once more before it, and nobody else.
    pub fn urgent_batch(&self) -> Option<(Report, std::time::Duration)> {
        let mut u = self.urgent.lock().unwrap_or_else(|e| e.into_inner());
        if u.bare.is_empty() && u.spare.is_empty() {
            return None;
        }
        let t = now();
        let mut fleet = u.fleet.clone()?;
        let (silent, held) = self.stay_silent(&mut fleet, t);
        if held > 0 || silent != u.silent {
            // another state of things: the next round looks again
            *u = Urgent::default();
            return None;
        }
        let silence = self.silence(t, false);
        // With no spare left and every box in this house, nobody's upload is
        // spent: as fast as it goes, half of the time (a pause as long as the
        // batch took; ZFS heeds no I/O priority). Else at the box's setting
        let free = Throttle::new(0);
        let began = std::time::Instant::now();
        let fast = !u.bare.is_empty() && self.one_house(&fleet);
        let helpers = Helpers { spots: commonty_storage::repair::SPOT_EVERY,
            arbiter: self.arbiter.as_ref(),
            throttle: if fast { &free } else { &self.throttle },
            now: t,
            // these are looked at for the silent box; the ordinary round reads
            // each of this box's own in full when its time comes
            full: FullCheck { since: t, every: WEEK },
            quiet: &self.quiet,
        };
        let mut r = Report::default();
        for _ in 0..BATCH {
            let bare = !u.bare.is_empty();
            if fast && !bare {
                break;
            }
            let Some((owner, name)) = u.bare.pop_front().or_else(|| u.spare.pop_front()) else { break };
            let space = scoped(&fleet, &owner);
            let signers = signers_in(&Scoped::new(self.stores[0].clone(), &owner), &owner);
            let part = commonty_storage::repair::run_box_stripes(&space, 0, &signers, &silence, &helpers, std::slice::from_ref(&name));
            let paid = part.throttled == 0;
            r.add(&part);
            if !paid {
                if bare { u.bare.push_front((owner, name)) } else { u.spare.push_front((owner, name)) }
                return Some((r, URGENT_WAIT));
            }
        }
        Some((r, if fast { URGENT_PAUSE.max(began.elapsed()) } else { URGENT_PAUSE }))
    }

    // whether every box that answers is in this one's home, where the Worker
    // knows it to be
    fn one_house(&self, fleet: &Fleet) -> bool {
        let known = self.located.lock().unwrap_or_else(|e| e.into_inner()).get(&fleet.places[0].id).is_some_and(|(_, home)| home != UNKNOWN);
        known && fleet.places.iter().filter(|p| p.up).all(|p| p.home == fleet.places[0].home)
    }

    pub fn round(&self) -> Report {
        self.bind();
        self.learn_removals();
        self.relocate();
        let mut fleet = self.fleet();
        let t = now();
        let (silent, held) = self.stay_silent(&mut fleet, t);
        self.look_for_urgent(&fleet, &silent, t);
        // Persist only completed batches. Restarting resumes its lexical
        // cursor; two startup cycle boundaries cover a partially resumed cycle
        // plus one complete validation of everything changed while offline.
        let mut scan_guard = self.scan.lock().unwrap_or_else(|e| e.into_inner());
        let scan = scan_guard.get_or_insert_with(|| {
            use std::io::Read;
            let mut bytes = Vec::new();
            let loaded = std::fs::File::open(self.cfg.state().join("repair-scan.json")).ok()
                .and_then(|file| file.take(4097).read_to_end(&mut bytes).ok())
                .filter(|_| bytes.len() <= 4096)
                .and_then(|_| serde_json::from_slice::<Scan>(&bytes).ok())
                .filter(|s| (s.owner.is_empty() || crate::wire::unhex32(&s.owner).is_some())
                    && (s.after.is_empty() || (s.after.starts_with("stripes/") && crate::server::name_ok(&s.after)))
                    && s.completed_since <= t && s.cycle_started <= t).unwrap_or_default();
            if !loaded.owner.is_empty() { self.startup_cycles.store(2, std::sync::atomic::Ordering::Relaxed); }
            loaded
        });
        if scan.cycle_started == 0 { scan.cycle_started = t; }
        let full = FullCheck {
            since: if self.startup_cycles.load(std::sync::atomic::Ordering::Relaxed) > 0 { 0 } else { scan.completed_since },
            every: WEEK,
        };
        let silence = self.silence(t, held > 0);
        // each owner's space on its own: its records, its pieces, its signers, its leases
        let mut r = Report { held, ..Report::default() };
        {
            let gone: Vec<&Place> = fleet.places.iter().filter(|p| silent.contains(&p.id)).collect();
            r.silent = gone.iter().map(|p| p.box_id).collect::<BTreeSet<_>>().len();
            r.silent_homes = gone.iter().map(|p| p.home).collect::<BTreeSet<_>>().len();
        }
        // a removed owner's space is left as it is until it is erased
        let mut owners = match self.serving_checked() {
            Ok(owners) => owners,
            Err(e) => { eprintln!("repair owner inventory pending: {e}"); return Report { waiting: 1, scrub_pending: true, ..Report::default() }; }
        };
        owners.sort();
        let mut left = 32usize;
        let mut read_left = 512u64 << 20;
        let mut complete_cycle = true;
        for owner in &owners {
            let owner_name = hex(owner);
            if owner_name < scan.owner { continue; }
            if owner_name != scan.owner { scan.owner = owner_name; scan.after.clear(); }
            if left == 0 { complete_cycle = false; break; }
            let helpers = Helpers { spots: commonty_storage::repair::SPOT_EVERY,
                arbiter: self.arbiter.as_ref(),
                throttle: &self.throttle,
                now: t,
                full,
                quiet: &self.quiet,
            };
            let space = scoped(&fleet, owner);
            let local = Scoped::new(self.stores[0].clone(), owner);
            let signers = signers_in(&local, owner);
            match run_box_batch(&space, 0, &signers, &silence, &helpers, &scan.after, left, read_left) {
                Ok((part, next, done, bytes, visited)) => {
                    left = left.saturating_sub(visited.max(1));
                    read_left = read_left.saturating_sub(bytes);
                    scan.failed |= part.scrub_pending;
                    r.add(&part);
                    scan.after = next;
                    if !done { complete_cycle = false; break; }
                }
                Err(e) => { eprintln!("repair scan pending: {e}"); r.waiting += 1; scan.failed = true; complete_cycle = false; break; }
            }
            // the Worker learns the owner's account (a revoke) from every box
            if let (Some(w), Ok(a)) = (&self.worker, local.get(ACCOUNT)) {
                let _ = w.account(&a);
            }
        }
        let cycle_failed = scan.failed;
        if complete_cycle {
            scan.owner.clear(); scan.after.clear();
            if !cycle_failed {
                scan.completed_since = scan.cycle_started;
                let startup = self.startup_cycles.load(std::sync::atomic::Ordering::Relaxed);
                self.startup_cycles.store(startup.saturating_sub(1), std::sync::atomic::Ordering::Relaxed);
            }
            scan.cycle_started = t;
            scan.failed = false;
        }
        // (a round that has stripes left for the next is no piece waiting:
        // scrub_pending says it)
        r.scrub_pending |= cycle_failed || !complete_cycle || self.startup_cycles.load(std::sync::atomic::Ordering::Relaxed) > 0;
        if let Err(e) = self.quiet.save(t) {
            eprintln!("repair holder clocks not durable: {e}"); r.waiting += 1;
        }
        if let Ok(bytes) = serde_json::to_vec(scan) {
            if let Err(e) = commonty_storage::boxes::atomic_write(self.cfg.state(), "repair-scan.json", &bytes, None) {
                eprintln!("repair scan progress not durable: {e}"); r.waiting += 1; r.scrub_pending = true;
            }
        }
        r.waiting += self.urgent_left();
        r.unhoused = r.unhoused.max(self.urgent.lock().unwrap_or_else(|e| e.into_inner()).homeless);
        {
            let mut d = self.doubles.lock().unwrap_or_else(|e| e.into_inner());
            d.0 += r.doubles;
            if complete_cycle {
                *d = (0, d.0);
            }
            r.doubles = d.1.max(d.0);
        }
        if let Some(w) = &self.worker {
            if let Err(e) = w.report(&r, &self.quiet_boxes()) {
                eprintln!("repair: report not taken: {e}");
            }
        }
        self.erase_removed();
        self.erase_closed();
        r
    }
}

// the owners whose spaces the piece store at `data` holds ("o/<owner hex>/")
pub fn spaces(data: &std::path::Path) -> Vec<Key> {
    let Ok(store) = commonty_storage::boxes::DirStore::reading(data) else { return Vec::new() };
    spaces_in(&store)
}

pub fn spaces_in(store: &dyn PieceStore) -> Vec<Key> { spaces_checked(store).unwrap_or_default() }
fn spaces_checked(store: &dyn PieceStore) -> std::io::Result<Vec<Key>> {
    let mut owners = std::collections::BTreeSet::new();
    let mut after = String::new();
    loop {
        let page = store.list_page("o/", &after, 1024)?;
        let Some(last) = page.last() else { return Ok(owners.into_iter().collect()); };
        if last <= &after { return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "nonprogressing owner inventory")); }
        after = last.clone();
        for name in page {
            if let Some(owner) = name.strip_prefix("o/").and_then(|rest| rest.split('/').next()).and_then(crate::wire::unhex32) { owners.insert(owner); }
        }
    }
}

// who signs for `owner`, by the account in `store`: its root alone when the
// store never held an account of that owner. A store that took one (its
// head is kept) but has no valid chain now takes nobody: never the first
// root back, which may be a replaced recovery key
pub fn signers_in(store: &dyn PieceStore, owner: &Key) -> Signers {
    let held = store
        .get(ACCOUNT)
        .ok()
        .and_then(|b| Account::decode(&b).ok())
        .filter(|a| a.owner == *owner && a.valid());
    match held {
        Some(a) => a.signers(),
        None if store.exists(ACCOUNT_HEAD).unwrap_or(true) => Signers {
            owner: *owner,
            root: None,
            devices: vec![],
        },
        None => Signers::root(*owner),
    }
}

/// What a round leaves for a person to do, in words, if anything: `quiet`,
/// the boxes that do not answer and since when.
pub fn asks(r: &Report, quiet: &[(String, u64)], t: u64) -> Option<String> {
    let mut out = Vec::new();
    if !quiet.is_empty() {
        let who: Vec<String> = quiet.iter().map(|(n, at)| format!("{n} has not answered for {}", span(t.saturating_sub(*at)))).collect();
        out.push(format!("{}.", who.join(", ")));
    }
    if r.stuck > 0 {
        out.push(format!("{} parts of files cannot be opened until a box comes back.", r.stuck));
    } else if r.unhoused > 0 {
        out.push("Your files still open. If another box is lost before this one is back or a new one is added, files are lost. Bring the box back, or add one.".into());
    }
    if r.no_room > 0 {
        out.push("The other boxes are full: add room, or files keep no spare.".into());
    }
    (r.stuck + r.unhoused + r.no_room > 0).then(|| out.join(" "))
}

fn span(s: u64) -> String {
    match s {
        0..=7199 => format!("{} minutes", s / 60),
        7200..=172_799 => format!("{} hours", s / 3600),
        _ => format!("{} days", s / 86_400),
    }
}

pub fn describe(r: &Report) -> String {
    format!(
        "{} stripe(s): rebuilt {}, removed {}, retained {}, bad {}, waiting {}, stuck {}, no room {}, lease refused {}",
        r.stripes, r.rebuilt, r.removed, r.retained, r.bad_pieces, r.waiting, r.stuck, r.no_room, r.lease_refused
    ) + &(if r.silent > 1 && r.silent_homes == 1 { format!("; {} boxes of one home silent: its power or its line, more likely than as many boxes lost", r.silent) } else { String::new() })
        + &(if r.held > 0 { format!("; {} other boxes silent: this one's own link, more likely, so none is rebuilt around", r.held) } else { String::new() })
}

pub fn my_place(key: &SigningKey) -> u64 {
    place_id(&key.verifying_key().to_bytes())
}

// Where this box answers directly: its address on the house network (the
// one its default route leaves from) and a global IPv6 address when it has
// one, on the piece server's port. No packet is sent: a UDP socket is only
// pointed at documentation addresses to ask the kernel which source it
// would use. A device or box there still checks the box's key (Noise).
// What a box names, at most four (the Worker's limit): its http house
// addresses, then on the transport the address its router mapped for it
// (UPnP, NAT-PMP or PCP, which iroh asks for) or that the relay saw, then its
// house address on the transport's port
pub fn with_transport(http: Vec<String>, found: &[std::net::SocketAddr]) -> Vec<String> {
    let lan = udp_addrs(&http);
    let public = found.iter().filter(|a| match a.ip() {
        std::net::IpAddr::V4(ip) => !ip.is_private() && !ip.is_loopback() && !ip.is_link_local(),
        std::net::IpAddr::V6(ip) => (ip.segments()[0] & 0xe000) == 0x2000,
    });
    let mut out = http;
    for a in public.map(|a| format!("udp://{a}")).chain(lan) {
        if out.len() >= 4 {
            break;
        }
        if crate::arbiter::addr_ok(&a) && !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

// The same hosts on the transport's UDP port (link::PORT)
pub fn udp_addrs(http: &[String]) -> Vec<String> {
    http.iter()
        .filter_map(|a| a.strip_prefix("http://")?.parse::<std::net::SocketAddr>().ok())
        .map(|mut a| {
            a.set_port(crate::link::PORT);
            format!("udp://{a}")
        })
        .collect()
}

pub fn lan_addrs(listen: &str) -> Vec<String> {
    use std::net::{IpAddr, UdpSocket};
    let Some(port) = listen.rsplit(':').next().and_then(|p| p.parse::<u16>().ok()) else {
        return vec![];
    };
    let source = |bind: &str, to: &str| -> Option<IpAddr> {
        let s = UdpSocket::bind(bind).ok()?;
        s.connect(to).ok()?;
        Some(s.local_addr().ok()?.ip())
    };
    let found = [source("0.0.0.0:0", "192.0.2.1:9"), source("[::]:0", "[2001:db8::1]:9")];
    found.into_iter().flatten().filter(|ip| others_take(*ip)).map(|ip| format!("http://{}", std::net::SocketAddr::new(ip, port))).collect()
}

// An address the others refuse is not signed: a box or app of 0.46 refuses
// the whole list for one, the good ones too, and all it asks this box then
// goes through the Cloudflare relay
fn others_take(ip: std::net::IpAddr) -> bool {
    crate::arbiter::addr_ok(&format!("http://{}", std::net::SocketAddr::new(ip, crate::arbiter::PIECE_PORT)))
}

#[cfg(test)]
mod lan_tests {
    // a NixOS test network's IPv6 (storage-mixed-direct, 2026-12-23)
    #[test]
    fn a_box_signs_no_address_the_others_refuse() {
        let takes = |ip: &str| super::others_take(ip.parse().unwrap());
        for good in ["192.168.1.20", "10.1.0.11", "100.64.0.9", "2a00:1450:4001:80b::1", "fd00::20"] {
            assert!(takes(good), "{good}");
        }
        for bad in ["2001:db8:1::1", "192.0.2.7", "127.0.0.1", "169.254.1.1", "::1", "fe80::1", "0.0.0.0"] {
            assert!(!takes(bad), "{bad}");
        }
    }

    #[test]
    fn a_box_names_only_addresses_on_its_port() {
        let http = vec!["http://192.168.1.20:7480".to_string()];
        let found = ["203.0.113.9:7481".parse().unwrap(), "100.64.0.9:7481".parse().unwrap(), "8.8.8.8:7481".parse().unwrap(),
            "8.8.4.4:9999".parse().unwrap(), "192.168.1.20:7481".parse().unwrap()];
        // the mapped public address first; never another port or a documentation range; four at most
        assert_eq!(
            super::with_transport(http.clone(), &found),
            vec!["http://192.168.1.20:7480", "udp://100.64.0.9:7481", "udp://8.8.8.8:7481", "udp://192.168.1.20:7481"]
        );
        assert_eq!(super::with_transport(http, &[]), vec!["http://192.168.1.20:7480", "udp://192.168.1.20:7481"]);
        for a in super::lan_addrs("0.0.0.0:7480") {
            assert!(crate::arbiter::addr_ok(&a) && a.ends_with(":7480"), "{a}");
            assert!(!a.contains("127.0.0.1") && !a.contains("[::1]") && !a.contains("[fe80"), "{a}");
        }
        assert!(super::lan_addrs("no port").is_empty());
    }
}

#[cfg(test)]
mod asks_tests {
    use super::*;

    #[test]
    fn a_round_says_in_words_what_a_person_can_do_and_nothing_when_there_is_nothing() {
        let quiet = [("home2".to_string(), 1_000)];
        assert_eq!(asks(&Report::default(), &quiet, 9_000), None, "being rebuilt around: nothing to do");
        let lost = asks(&Report { unhoused: 4, ..Report::default() }, &quiet, 2_200).unwrap();
        assert!(lost.starts_with("home2 has not answered for 20 minutes. Your files still open. If another box is lost before this one is back"), "{lost}");
        let full = asks(&Report { no_room: 4, ..Report::default() }, &[], 0).unwrap();
        assert!(full.contains("full") && !full.contains("still open"), "{full}");
        // too much gone: not "still open"
        let stuck = asks(&Report { stuck: 2, unhoused: 1, ..Report::default() }, &quiet, 200_000).unwrap();
        assert!(stuck.contains("cannot be opened") && !stuck.contains("still open") && stuck.contains("2 days"), "{stuck}");
    }
}

#[cfg(test)]
mod relay_line_tests {
    use super::*;
    use crate::resource::Budget;
    use crate::wire::{Op, Request};

    struct Knows([u8; 32]);
    impl crate::disks::Handle for Knows {
        fn handle(&self, _: &[u8]) -> Vec<u8> {
            vec![]
        }
        fn is_box(&self, key: &crate::wire::Key) -> bool {
            *key == self.0
        }
    }
    fn frame(key: &SigningKey, op: Op, body: usize) -> Vec<u8> {
        Request::new(op, "pieces/x", 0, 4096, [8; 32], vec![0; body]).seal(key, 1).unwrap()
    }

    // "busy" at once on the relay was a lost piece to a box of 0.46, which
    // sent the box the piece it already had (storage-mixed)
    #[tokio::test(start_paused = true)]
    async fn a_frame_off_the_relay_waits_for_its_slot() {
        let (sibling, device) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
        let server: Arc<dyn crate::disks::Handle> = Arc::new(Knows(sibling.verifying_key().to_bytes()));
        let budget = Budget::new(1, 1);
        let slot = budget.frame().unwrap();
        // another box's short question goes past the line, two at once
        let short = frame(&sibling, Op::Range, 0);
        let one = relay_admit(&server, &budget, &short).await;
        let two = relay_admit(&server, &budget, &short).await;
        assert!(matches!((&one, &two), (Some(Held::Glance { .. }), Some(Held::Glance { .. }))));
        // a third waits like the rest, up to 45 s
        let (s, b, f) = (server.clone(), budget.clone(), short.clone());
        let third = tokio::spawn(async move { relay_admit(&s, &b, &f).await });
        let (s, b, f) = (server.clone(), budget.clone(), frame(&device, Op::Range, 0));
        let theirs = tokio::spawn(async move { relay_admit(&s, &b, &f).await });
        tokio::time::sleep(Duration::from_secs(40)).await;
        assert!(!third.is_finished() && !theirs.is_finished());
        drop(slot);
        assert!(matches!(third.await.unwrap(), Some(Held::Slot { .. })));
        assert!(matches!(theirs.await.unwrap(), Some(Held::Slot { .. })));
        // past the wait: busy
        let slot = budget.frame().unwrap();
        let began = tokio::time::Instant::now();
        assert!(relay_admit(&server, &budget, &frame(&device, Op::Get, 0)).await.is_none());
        assert_eq!(began.elapsed().as_secs(), 45);
        drop(slot);
    }

    // what waits is counted: a flood of devices' frames is refused past one
    // full frame's worth, and takes none of the other boxes' share
    #[tokio::test(start_paused = true)]
    async fn waiting_frames_are_bounded_and_devices_never_fill_the_boxes_share() {
        let (sibling, device) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
        let server: Arc<dyn crate::disks::Handle> = Arc::new(Knows(sibling.verifying_key().to_bytes()));
        let budget = Budget::new(1, 1);
        let slot = budget.frame().unwrap();
        let small = frame(&device, Op::Range, 0);
        let mut waiting = Vec::new();
        for _ in 0..600 {
            let (s, b, f) = (server.clone(), budget.clone(), small.clone());
            waiting.push(tokio::spawn(async move { relay_admit(&s, &b, &f).await.is_some() }));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        let refused = waiting.iter().filter(|w| w.is_finished()).count();
        assert_eq!(refused, 600 - (MOST_FRAME + 4096) / (64 << 10), "a small frame counts as 64 KiB");
        let (s, b, f) = (server.clone(), budget.clone(), frame(&sibling, Op::Put, 1 << 20));
        let theirs = tokio::spawn(async move { relay_admit(&s, &b, &f).await.is_some() });
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!theirs.is_finished(), "another box's frame waits, whatever devices send");
        for w in &waiting { w.abort(); }
        drop(slot);
        assert!(theirs.await.unwrap());
    }
}
