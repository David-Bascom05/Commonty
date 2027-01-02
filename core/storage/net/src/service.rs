use crate::arbiter::Worker;
use crate::config::{place_for, place_id, BoxConfig};
use crate::relay_budget::{sent_here, set_work, working, RelayBudget, Work};
use crate::remote::{RemoteStore, Route};
use crate::resource::{DiskSaid, Said};
use crate::turns::Turns;
use crate::removed::{Removed, UsersLog};
use crate::wire::{hex, now, Key, MOST_FRAME};
use commonty_storage::account::{Account, ACCOUNT, ACCOUNT_HEAD};
use commonty_storage::boxes::{says_absent, PieceStore, Scoped};
use commonty_storage::keys::Signers;
use commonty_storage::locate::{locate_with, UNKNOWN};
use commonty_storage::repair::{deliver, missing, run_box_batch, run_box_names, Arbiter, Asked, Fleet, Frames, FullCheck, Helpers, LocalArbiter, Report, Throttle, WEEK};
use commonty_storage_core::repair::URGENT_AFTER;
use commonty_storage_core::disks::{box_of_place, disk_of, disk_place, MAX_DISKS};
use commonty_storage_core::place::Place;
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;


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

// what the Cloudflare relay must not see: who places what, whose inbox is
// written to
fn never_relayed(op: crate::wire::Op) -> bool {
    matches!(op, crate::wire::Op::Place | crate::wire::Op::People)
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
    let (out, mut outq) = tokio::sync::mpsc::channel::<(Message, Option<tokio::sync::OwnedSemaphorePermit>)>(4);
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
                    let Some(permit) = crate::resource::network().frame() else {
                        // already received: holding it would be unbounded; say busy
                        let mut msg = data[..4].to_vec();
                        msg.extend_from_slice(crate::wire::BUSY);
                        let _ = out.send((Message::Binary(msg.into()), None)).await;
                        continue;
                    };
                    let s = server.clone();
                    let out = out.clone();
                    let k = key.clone();
                    handlers.spawn(async move {
                        let id: [u8; 4] = data[..4].try_into().expect("relay header checked");
                        let frame = data.slice(4..);
                        drop(data);
                        // a placement, what is left in an inbox and a locked
                        // phone's uploads never come through the Cloudflare relay
                        if let Ok((req, rid)) = crate::wire::Request::open(&frame) {
                            if never_relayed(req.op) || crate::server::an_upload(&req) {
                                let mut msg = id.to_vec();
                                msg.extend_from_slice(&crate::wire::Answer::status(crate::wire::Status::Refused, "never through the relay").seal(&k, &rid));
                                let _ = out.send((Message::Binary(msg.into()), Some(permit))).await;
                                return;
                            }
                        }
                        let Ok((answer, permit)) = tokio::task::spawn_blocking(move || (s.handle(&frame), permit)).await else { return; };
                        if answer.len() > MOST_FRAME { return; }
                        let mut msg = Vec::with_capacity(4 + answer.len());
                        msg.extend_from_slice(&id);
                        msg.extend_from_slice(&answer);
                        drop(answer);
                        let _ = out.send((Message::Binary(msg.into()), Some(permit))).await;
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
    // how long a round asks the others: Round::MOST, or a test's
    pub round_most: Duration,
    // and by which clock: its own, or a test's
    pub round_clock: Option<commonty_storage::round::Clock>,
    // the TPM's signature over this box's key, given to the Worker until taken
    pub binding: Option<(u64, String)>,
    bound: std::sync::atomic::AtomicBool,
    // the addresses (and the relay) last told with the binding
    // and when: told again once a day, so readers know they are current
    told: Mutex<Option<Told>>,
    // the relay this box offers, when it runs one (relay_check)
    pub relay: std::sync::OnceLock<Arc<crate::relay_check::RelayRole>>,
    // the stripes missing a piece, as this box's own records tell
    behind: Mutex<Behind>,
    // boxes that may have lost all they held
    searches: Mutex<Searches>,
    // the stripes the last round went through: one of so many is looked after
    went_through: std::sync::atomic::AtomicUsize,
    // boxes that did not take a record they were to have (repair::deliver)
    again: Mutex<commonty_storage::repair::Again>,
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
    // the boxes last found silent, each with what it had said by then
    // and when it was last asked for having spoken
    silent: Mutex<HashMap<Key, (u64, u64)>>,
    // when the last round began: the next reads in full the pieces whose
    // turn fell since (FullCheck)
    scan: Mutex<Option<Scan>>,
    startup_cycles: std::sync::atomic::AtomicU8,
    // the Cloudflare relay's budget the stores made from the list count
    // against: this process's (relay_budget::global) unless given
    relay_budget: Option<Arc<crate::relay_budget::RelayBudget>>,
}

// What this box's own records say is missing, read a part each round while a
// box is gone, with no box asked: every piece lost with it, and the stripes
// whose rebuild falls to this box, which go before anything else
#[derive(Default)]
struct Behind {
    after: (Key, String),
    counting: usize,
    // as of the last whole reading of the records
    pieces: usize,
    todo: Turns,
}

// A box that answered without a piece it was to hold may have lost them all, as
// one with a new disk has: what else it is to hold, of the stripes whose
// rebuild falls to this box, is asked for before anything is looked after
#[derive(Default)]
struct Search {
    after: (Key, String),
    read: bool,
    todo: Turns,
    // pieces it had after all, one after another
    held: u32,
}
#[derive(Default)]
struct Searches {
    on: std::collections::BTreeMap<u64, Search>,
    // a place whose search is over: not begun again on another box's word
    // before this time
    rest: HashMap<u64, u64>,
}
// so many pieces found in a row, and the box has not lost them all
const HELD_ENOUGH: u32 = 4;
const SEARCH_REST: u64 = 86_400;
const BEHIND_PAGE: usize = 512;
const BEHIND_A_ROUND: usize = 4096;
// how long a round goes on beginning rebuilds, waiting out the relay's minutes
const REBUILD_FOR: u64 = 200;
// what a search leaves for the rebuild it may lead to
const SEARCH_FRAMES: u32 = 20;
// how long one may wait for its frames, a few minutes' caps in all
const REBUILD_WAIT: u64 = 300;

// The relay's frames shared out over a round (relay_budget.rs): stripes lost
// first; then one stripe looked after, at random among the round's, when the
// day's share of checks has room and nothing lost waits for frames
struct Shared {
    budget: Arc<RelayBudget>,
    // the stripe of the round to look after, if any
    pick: Option<usize>,
    // every stripe is asked after, for as long as there are frames to mend it
    search: bool,
    // what each box said of its pieces
    said: std::cell::RefCell<Vec<(u64, bool)>>,
    // the boxes that got an owner's account
    accounts: std::cell::RefCell<std::collections::BTreeSet<(Key, u64)>>,
    at: std::cell::Cell<usize>,
    // this thread's frames when the stripe's turn came
    sent: std::cell::Cell<u64>,
    until: u64,
}
impl Frames for Shared {
    fn look(&self) {
        let at = self.at.replace(self.at.get() + 1);
        let check = self.pick == Some(at) && self.budget.may_check(now());
        self.sent.set(sent_here());
        if self.search {
            let there = self.budget.left(now()) >= SEARCH_FRAMES && now() < self.until;
            set_work(if there { Work::Rebuild(now() + REBUILD_WAIT) } else { Work::NoRelay });
            return;
        }
        set_work(if check { Work::Check } else { Work::NoRelay });
    }
    fn looked(&self) -> bool {
        sent_here() != self.sent.get()
    }
    fn notes(&self) -> bool {
        true
    }
    fn said(&self, place: u64, holds: bool) {
        self.said.borrow_mut().push((place, holds));
    }
    fn owes_account(&self, owner: &Key, place: u64) -> bool {
        self.accounts.borrow_mut().insert((*owner, place))
    }
    fn rebuild(&self, frames: u32) -> bool {
        let there = self.budget.left(now()) >= frames && now() < self.until;
        if there {
            // one begun is finished: cut short between a piece and its record,
            // the piece is on no list, and the next round sends it again
            set_work(Work::Rebuild(now() + REBUILD_WAIT));
        } else {
            set_work(Work::NoRelay);
        }
        there
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Scan {
    owner: String,
    after: String,
    completed_since: u64,
    cycle_started: u64,
    #[serde(default)] failed: bool,
    // waiting, stuck and no room: as found by the pass so far, and by the
    // last whole one
    #[serde(default)] counted: [usize; 3],
    #[serde(default)] last: [usize; 3],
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
        let peer_cache = crate::resource::PeerCache::kept_in(cfg.state());
        let quiet = commonty_storage::repair::Quiet::open(cfg.state(), "repair-quiet.json", cfg.time_scale);
        quiet.was_off(peer_cache.off);
        Ok(Repairer {
            cfg: cfg.clone(),
            owners,
            stores,
            places,
            arbiter,
            worker: worker_for(key),
            // its own allowance; a daemon gives all its disks one (commonty-storage-box)
            throttle: Arc::new(Throttle::new(cfg.repair_rate)),
            round_most: commonty_storage::round::Round::MOST,
            round_clock: None,
            binding: None,
            bound: std::sync::atomic::AtomicBool::new(false),
            told: Mutex::new(None),
            behind: Mutex::default(),
            searches: Mutex::default(),
            went_through: std::sync::atomic::AtomicUsize::new(32),
            again: Mutex::default(),
            quiet,
            names,
            located: Mutex::new(HashMap::new()),
            relay: std::sync::OnceLock::new(),
            removed: Arc::new(Removed::load(cfg.state(), cfg.removed_grace)?),
            peers: Arc::new(peer_cache),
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
            silent: Mutex::default(),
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
    // (with home-loss protection the retention service's to do)
    pub fn erase_closed(&self) -> usize {
        if commonty_storage::protection::ON { return 0 }
        let (Some(users), Some(c)) = (&self.users, &self.closures) else { return 0 };
        let closed = match users.closures() {
            Ok(v) => v,
            Err(e) => {
                eprintln!("closed: the users log, not read: {e}");
                return 0;
            }
        };
        match c.pass(self.stores[0].as_ref(), &closed) {
            Ok(n) => {
                if n > 0 {
                    eprintln!("closed: a closed account's space erased, {n} files");
                }
                n
            }
            Err(e) => {
                eprintln!("closed: {e}");
                0
            }
        }
    }

    pub fn erase_removed(&self) -> usize {
        if commonty_storage::protection::ON { return 0 }
        let Some(users) = &self.users else { return 0 };
        let decisions = match users.purges() {
            Ok(v) => v,
            Err(e) => { eprintln!("purge deferred: {e}"); return 0; }
        };
        let mut gone = 0;
        for decision in decisions {
            match self.removed.erase_decision(self.stores[0].as_ref(), &decision) {
                Ok(n) => {
                    gone += n;
                    eprintln!("removed: a removed owner's space erased, {n} files");
                }
                Err(e) => eprintln!("removed: not erased: {e}"),
            }
        }
        gone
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

    // how long a place has been silent at `t`, as of the last `fleet`
    pub fn silence(&self, place: u64, t: u64) -> u64 {
        self.peers.silences.lock().unwrap_or_else(|e| e.into_inner()).of(place, t).saturating_mul(self.cfg.time_scale.max(1))
    }

    // which boxes answer, and with how much room, asked all at once
    pub fn fleet(&self) -> Fleet {
        let members = self.members();
        let indices: Vec<_> = (0..members.stores.len()).collect();
        let hold = crate::resource::PeerCache::HOLD.div_f64(self.cfg.time_scale.max(1) as f64);
        // a box found silent that has asked this one something since is up:
        // it is asked now, whatever held its questions back
        let spoke: Vec<u64> = members.ways.iter().map(|(key, _)| self.listed.as_ref().map_or(0, |l| l.spoke(key))).collect();
        {
            let mut silent = self.silent.lock().unwrap_or_else(|e| e.into_inner());
            let (t, hour) = (now(), 3600 / self.cfg.time_scale.max(1));
            for (i, (key, _)) in members.ways.iter().enumerate() {
                // at once the first time, then hourly: a box that speaks but
                // cannot be reached must not use up the relay's day
                if let Some((then, asked)) = silent.get_mut(key).filter(|(then, asked)| *then != spoke[i] && t.saturating_sub(*asked) >= hour) {
                    (*then, *asked) = (spoke[i], t);
                    members.stores[i + 1].ask_again();
                    for ((k, _), disk) in self.peer_disks.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                        if k == key { disk.ask_again(); }
                    }
                    self.peers.again(key);
                }
            }
        }
        let observed = crate::resource::poll(&indices, |i| {
            let st = &members.stores[*i];
            if *i == 0 { return (Said::of(st.free()), Said::Silent); }
            let (key, routes) = &members.ways[*i - 1];
            let route_id = *blake3::hash(format!("{routes:?}").as_bytes()).as_bytes();
            self.peers.observe((*key, route_id), hold, || self.peers.ask(key, st.as_ref(), members.ways.len(), self.cfg.time_scale))
        });
        let free: Vec<_> = observed.iter().map(|(free, _)| *free).collect();
        let t = now();
        let mut silences = self.peers.silences.lock().unwrap_or_else(|e| e.into_inner());
        silences.begin();
        let mut told = self.peers.told.lock().unwrap_or_else(|e| e.into_inner());
        let mut note = |place: u64, said: &Said<u64>| {
            let asked = match said {
                Said::Is(_) => Asked::Answered,
                Said::Silent => Asked::Silent,
                Said::NotAsked => Asked::NotAsked,
            };
            silences.note(place, asked, t);
            silences.of(place, t) == 0
        };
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
        for (i, (p, f)) in places.iter_mut().zip(&free).enumerate() {
            let quiet = !note(p.id, f);
            let peer = i.checked_sub(1).map(|i| members.ways[i].0);
            (p.up, p.free) = match f {
                Said::Is(n) => {
                    if let Some(k) = peer { told.entry(k).or_default().free = *n; }
                    (true, *n)
                }
                Said::Silent => (false, 0),
                Said::NotAsked if quiet => (false, 0),
                // as it last said; one that never did may have room: the
                // write itself says
                Said::NotAsked => (true, peer.and_then(|k| told.get(&k)).map_or(u64::MAX, |l| l.free)),
            };
        }
        let mut stores: Vec<Option<Arc<dyn PieceStore>>> = members.stores.iter().cloned().map(Some).collect();
        // every other disk is a place too, in its box: this box's own, and
        // each peer's as it says (a peer that does not answer, its disks as
        // last said, down)
        let base = places.clone();
        for (id, st) in &self.own_disks {
            let f = st.as_ref().and_then(|st| st.free().ok());
            note(*id, &f.map_or(Said::Silent, Said::Is));
            places.push(Place { id: *id, up: f.is_some(), free: f.unwrap_or(0), ..base[0] });
            stores.push(st.clone());
        }
        // what each peer box says of its disks, or nothing from one that is down
        let said: Vec<Said<Vec<DiskSaid>>> = observed.into_iter().skip(1).map(|(_, disks)| disks).collect();
        let mut known = self.peer_disks.lock().unwrap_or_else(|e| e.into_inner());
        known.retain(|(pk, _), _| members.ways.iter().any(|(key, _)| key == pk));
        for (i, said) in (1..members.stores.len()).zip(said) {
            let (pk, routes) = &members.ways[i - 1];
            let asked = said != Said::NotAsked;
            // disks it does not name and never did, as one pulled before this
            // box started: silent for the time between two such answers. The
            // time before the first and after the last says nothing: a new
            // disk is on no list until the box is asked again
            if let Said::Is(v) = &said {
                for d in (1..MAX_DISKS).filter(|d| v.iter().all(|x| x.0 != *d) && !known.contains_key(&(*pk, *d))) {
                    note(disk_place(base[i].id, d), &Said::NotAsked);
                    note(disk_place(base[i].id, d), &Said::Silent);
                }
            }
            // not asked now: its disks as it last said them, and no word
            // against one it never named
            let said = match said {
                Said::Is(v) => {
                    told.entry(*pk).or_default().disks = v.clone();
                    Some(v)
                }
                Said::Silent => None,
                Said::NotAsked => told.get(pk).map(|l| l.disks.clone()),
            };
            if !asked {
                let named: Vec<u64> = said.iter().flatten().map(|x| x.0).collect();
                for d in (1..MAX_DISKS).filter(|d| !named.contains(d)) {
                    note(disk_place(base[i].id, d), &Said::NotAsked);
                }
            }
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
                let word = if up { Said::Is(free) } else { Said::Silent };
                let here = note(id, if asked { &word } else { &Said::NotAsked });
                places.push(Place { id, up: up && here, free, ..base[i] });
                stores.push(Some(st));
            }
        }
        {
            let mut silent = self.silent.lock().unwrap_or_else(|e| e.into_inner());
            for (i, (key, _)) in members.ways.iter().enumerate() {
                if silences.of(members.places[i + 1].id, t) == 0 {
                    silent.remove(key);
                } else {
                    silent.entry(*key).or_insert((spoke[i], 0)).0 = spoke[i];
                }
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
        let reachable = || -> std::collections::BTreeSet<Key> { listed.boxes().into_iter().filter(|b| b.key != me && !b.addrs.is_empty()).map(|b| b.key).collect() };
        let before = reachable();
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
        // an address just learned is asked at soon: the box behind it sees
        // where this one comes from only when this one connects to it
        for key in reachable().difference(&before) {
            listed.asks().meet(*key, t);
        }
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

    pub fn round(&self) -> Report {
        self.bind();
        self.learn_removals();
        self.relocate();
        let mut fleet = self.fleet();
        // the other boxes, asked for as long as a round may take and while
        // they answer (round.rs)
        let asks = match &self.round_clock {
            Some(clock) => commonty_storage::round::Round::timed(self.round_most, clock.clone()),
            None => commonty_storage::round::Round::new(self.round_most),
        };
        let own: Vec<u64> = self.own_disks.iter().map(|(id, _)| *id).chain([self.my_place()]).collect();
        for (p, s) in fleet.places.iter().zip(&mut fleet.stores) {
            if !own.contains(&p.id) {
                *s = s.take().map(|s| asks.watch(s));
            }
        }
        let t = now();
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
        let silence = |place: u64| self.silence(place, t);
        // each owner's space on its own: its records, its pieces, its signers, its leases
        let mut r = Report::default();
        // a removed owner's space is left as it is until it is erased
        let mut owners = match self.serving_checked() {
            Ok(owners) => owners,
            Err(e) => { eprintln!("repair owner inventory pending: {e}"); return Report { waiting: 1, scrub_pending: true, ..Report::default() }; }
        };
        owners.sort();
        let frames = |pick: Option<usize>| Shared {
            budget: self.relay_budget.clone().unwrap_or_else(crate::relay_budget::global),
            pick,
            search: false,
            said: Default::default(),
            accounts: Default::default(),
            at: Default::default(),
            sent: Default::default(),
            until: t + REBUILD_FOR,
        };
        // a piece sent whose record did not arrive is of no use there: before
        // anything new is begun
        let before = frames(None);
        let gone = self.gone();
        let mut again = self.again.lock().unwrap_or_else(|e| e.into_inner());
        again.round(&owners, t, |owner, again| {
            // with no account to go by, no record can be judged: the notes stay
            let read = signers_read(&Scoped::new(self.stores[0].clone(), owner), owner);
            let Some(signers) = read.ok().filter(|s| s.root.is_some() || !s.devices.is_empty()) else { return true };
            let over = || asks.over() || now() >= before.until;
            r.add(&working(Work::Any, || deliver(&scoped(&fleet, owner), &signers, &silence, &gone, &before, again, t, &over)));
            again.at.is_none()
        });
        drop(again);
        self.rebuild_first(&fleet, &owners, &silence, t, &frames(None), &asks, &mut r);
        let searching = r.put_off > 0 || self.search(&fleet, &owners, &silence, t, &Shared { search: true, ..frames(None) }, &asks, &mut r);
        // the regular scan, a stripe of it asked after over the relay
        let mut pick = [0u8; 1];
        let _ = getrandom::getrandom(&mut pick);
        let of = self.went_through.load(std::sync::atomic::Ordering::Relaxed).clamp(1, 32);
        let frames = frames((!searching && r.put_off == 0).then_some(pick[0] as usize % of));
        let mut left = 32usize;
        let mut read_left = 512u64 << 20;
        let mut complete_cycle = true;
        for owner in &owners {
            let owner_name = hex(owner);
            if owner_name < scan.owner { continue; }
            if owner_name != scan.owner { scan.owner = owner_name; scan.after.clear(); }
            if left == 0 || asks.over() { complete_cycle = false; break; }
            let helpers = Helpers { spots: commonty_storage::repair::SPOT_EVERY,
                arbiter: self.arbiter.as_ref(),
                throttle: &self.throttle,
                now: t,
                full,
                quiet: &self.quiet,
                frames: &frames,
            };
            let space = scoped(&fleet, owner);
            let local = Scoped::new(self.stores[0].clone(), owner);
            let signers = signers_in(&local, owner);
            match working(Work::Any, || run_box_batch(&space, 0, &signers, &silence, &helpers, &scan.after, left, read_left)) {
                Ok((part, next, done, bytes, visited)) => {
                    left = left.saturating_sub(visited.max(1));
                    read_left = read_left.saturating_sub(bytes);
                    scan.failed |= part.scrub_pending;
                    for (sum, n) in scan.counted.iter_mut().zip([part.waiting, part.stuck, part.no_room]) {
                        *sum += n;
                    }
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
        self.went_through.store(frames.at.get(), std::sync::atomic::Ordering::Relaxed);
        self.lost(&frames.said.take());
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
            scan.last = std::mem::take(&mut scan.counted);
        }
        // a round sees some of the records: what the others hold stands. A
        // pass not done is no piece waiting (scrub_pending says it)
        let stands = |i: usize| scan.last[i].max(scan.counted[i]);
        (r.waiting, r.stuck, r.no_room) = (r.waiting.max(stands(0)), r.stuck.max(stands(1)), r.no_room.max(stands(2)));
        r.scrub_pending |= cycle_failed || !complete_cycle || self.startup_cycles.load(std::sync::atomic::Ordering::Relaxed) > 0;
        let behind = self.behind.lock().unwrap_or_else(|e| e.into_inner()).pieces;
        if r.put_off > 0 || behind > 0 {
            r.behind = behind.max(r.put_off);
            // the word every storage Worker knows, and mails after two days
            r.waiting = r.waiting.max(r.behind);
            r.relay_only = self.relay_only(&fleet);
        }
        if let Err(e) = self.quiet.save(t) {
            eprintln!("repair holder clocks not durable: {e}"); r.waiting += 1;
        }
        // after the holders': the time off is counted from this one
        if let Err(e) = self.peers.save(self.cfg.state(), t) {
            eprintln!("repair: how long the others are silent not durable: {e}"); r.waiting += 1;
        }
        if let Ok(bytes) = serde_json::to_vec(scan) {
            if let Err(e) = commonty_storage::boxes::atomic_write(self.cfg.state(), "repair-scan.json", &bytes, None) {
                eprintln!("repair scan progress not durable: {e}"); r.waiting += 1; r.scrub_pending = true;
            }
        }
        if let Some(w) = &self.worker {
            if let Err(e) = w.report(&r) {
                eprintln!("repair: report not taken: {e}");
            }
        }
        self.erase_removed();
        self.erase_closed();
        r
    }
}

impl Repairer {
    // Whether a place is no box's any more, by a list that counts now. A disk
    // is its box's though the box has not named it since this one started
    fn gone(&self) -> impl Fn(u64) -> bool {
        let list = self.listed.as_ref().map(|l| l.boxes());
        let current = list.as_ref().is_none_or(|l| !l.is_empty());
        let own = self.places.iter().map(|p| p.id).chain(self.own_disks.iter().map(|(id, _)| *id));
        let bases: Vec<u64> = own.chain(list.iter().flatten().map(|b| place_id(&b.key))).collect();
        move |place| current && box_of_place(&bases, place).is_none()
    }

    // The stripes that miss a piece since a box went, by this box's records,
    // and as many of those it is to rebuild as there is time and frames for
    #[allow(clippy::too_many_arguments)]
    fn rebuild_first(&self, fleet: &Fleet, owners: &[Key], silence: &dyn Fn(u64) -> u64, t: u64, frames: &Shared, asks: &commonty_storage::round::Round, r: &mut Report) {
        let me = fleet.places[0].id;
        let places: Vec<u64> = self.peers.silences.lock().unwrap_or_else(|e| e.into_inner()).places().collect();
        // a number no disk ever had is no loss; one that had is in the records,
        // and the scan finds it there
        let never = |p: u64| fleet.places.iter().all(|x| x.id != p) && fleet.places.iter().any(|x| disk_of(x.id, p).is_some_and(|d| d > 0));
        let any = places.into_iter().any(|p| p != me && silence(p) >= URGENT_AFTER && !never(p));
        let mut behind = self.behind.lock().unwrap_or_else(|e| e.into_inner());
        if !any && behind.pieces == 0 {
            *behind = Behind::default();
            return;
        }
        let mut read = 0;
        let mut whole = true;
        for owner in owners.iter().filter(|o| **o >= behind.after.0).copied().collect::<Vec<_>>() {
            if owner != behind.after.0 {
                behind.after = (owner, String::new());
            }
            let local = Scoped::new(self.stores[0].clone(), &owner);
            let signers = signers_in(&local, &owner);
            loop {
                if read >= BEHIND_A_ROUND {
                    whole = false;
                    break;
                }
                match missing(&local, me, &signers, silence, &behind.after.1, BEHIND_PAGE) {
                    Ok(m) => {
                        read += BEHIND_PAGE;
                        behind.counting += m.pieces;
                        for due in m.mine {
                            behind.todo.add(&owner, due, owners.len());
                        }
                        match m.next {
                            Some(next) => behind.after.1 = next,
                            None => break,
                        }
                    }
                    Err(e) => {
                        eprintln!("repair: records not read: {e}");
                        whole = false;
                        break;
                    }
                }
            }
            if !whole {
                break;
            }
        }
        if whole {
            behind.pieces = std::mem::take(&mut behind.counting);
            behind.after = Default::default();
            behind.todo.read_whole();
        }
        let helpers = Helpers {
            spots: 0,
            arbiter: self.arbiter.as_ref(),
            throttle: &self.throttle,
            now: t,
            // read in full on the scan's turn, not here
            full: FullCheck { since: t, every: WEEK },
            quiet: &self.quiet,
            frames,
        };
        let mut refused = 0;
        // one without frames lets those by that take fewer
        let (mut below, mut back) = (u32::MAX, true);
        while let Some(item) = behind.todo.next(below) {
            let (owner, name) = (item.0, item.1 .1.clone());
            let space = scoped(fleet, &owner);
            let signers = signers_in(&Scoped::new(self.stores[0].clone(), &owner), &owner);
            let (mut part, _) = working(Work::Any, || run_box_names(&space, 0, &signers, silence, &helpers, std::slice::from_ref(&name)));
            // not looked at, the round is over: the next begins with it
            if part.stripes == 0 && asks.over() {
                behind.todo.put_back(item, back);
                break;
            }
            part.stripes = 0;
            self.back(&frames.said.take(), t);
            refused += part.lease_refused;
            r.add(&part);
            behind.pieces = behind.pieces.saturating_sub(part.rebuilt);
            if part.put_off + part.throttled > 0 {
                below = item.2;
                behind.todo.put_back(item, std::mem::take(&mut back));
            }
            // repair's own rate spent, a Worker that grants nothing, or no
            // time in this round
            if part.throttled > 0 || refused >= 8 || now() >= frames.until {
                break;
            }
        }
    }

    // A box thought gone that has just shown a piece it holds is back: nothing
    // more is begun on its silence, each piece asking it the same again, and
    // the next round asks it for its room and disks whether or not their time
    // has come
    fn back(&self, said: &[(u64, bool)], t: u64) {
        for (place, _) in said.iter().filter(|(p, holds)| *holds && self.silence(*p, t) > 0) {
            self.peers.silences.lock().unwrap_or_else(|e| e.into_inner()).note(*place, Asked::Answered, t);
            let boxes = self.listed.as_ref().map(|l| l.boxes()).unwrap_or_default();
            if let Some(b) = boxes.iter().find(|b| disk_of(place_id(&b.key), *place).is_some()) {
                self.peers.again(&b.key);
            }
        }
    }

    // a box's own word that a piece it was to hold is not there
    fn lost(&self, said: &[(u64, bool)]) {
        let mut all = self.searches.lock().unwrap_or_else(|e| e.into_inner());
        for (place, _) in said.iter().filter(|(p, holds)| !holds && !self.own_disks.iter().any(|(id, _)| id == p)) {
            all.on.entry(*place).or_default();
        }
    }

    // What a box that lost a piece is to hold besides, asked for and rebuilt at
    // once: whether any is left for the next round
    #[allow(clippy::too_many_arguments)]
    fn search(&self, fleet: &Fleet, owners: &[Key], silence: &dyn Fn(u64) -> u64, t: u64, frames: &Shared, asks: &commonty_storage::round::Round, r: &mut Report) -> bool {
        use commonty_storage::repair::EMPTIED;
        let me = fleet.places[0].id;
        let mut all = self.searches.lock().unwrap_or_else(|e| e.into_inner());
        all.rest.retain(|_, until| *until > t);
        // found by others (server.rs, put_from_box)
        for owner in owners {
            let local = Scoped::new(self.stores[0].clone(), owner);
            for name in local.list(EMPTIED).unwrap_or_default() {
                let place = name.strip_prefix(EMPTIED).and_then(|p| p.parse::<u64>().ok());
                if let Some(p) = place.filter(|p| *p != me && !all.rest.contains_key(p) && !self.own_disks.iter().any(|(id, _)| id == p)) {
                    all.on.entry(p).or_default();
                }
                let _ = local.delete(&name);
            }
        }
        // one that fell silent is behind's (rebuild_first)
        all.on.retain(|p, _| silence(*p) < URGENT_AFTER);
        let helpers = Helpers {
            spots: 0,
            arbiter: self.arbiter.as_ref(),
            throttle: &self.throttle,
            now: t,
            full: FullCheck { since: t, every: WEEK },
            quiet: &self.quiet,
            frames,
        };
        let mut over = false;
        let places: Vec<u64> = all.on.keys().copied().collect();
        for place in places {
            let Some(s) = all.on.get_mut(&place) else { continue };
            if !s.read {
                self.read_for(s, owners, me, &|p| if p == place { u64::MAX } else { silence(p) });
            }
            while let Some(item) = (!over).then(|| s.todo.next(u32::MAX)).flatten() {
                let (owner, name) = (item.0, item.1 .1.clone());
                let space = scoped(fleet, &owner);
                let signers = signers_in(&Scoped::new(self.stores[0].clone(), &owner), &owner);
                let (mut part, _) = working(Work::Any, || run_box_names(&space, 0, &signers, silence, &helpers, std::slice::from_ref(&name)));
                part.stripes = 0;
                let said = frames.said.take();
                let holds = said.iter().find(|(p, _)| *p == place).map(|x| x.1);
                match holds {
                    Some(true) => s.held += 1,
                    Some(false) => s.held = 0,
                    None => {}
                }
                let later = part.put_off + part.throttled + part.lease_refused > 0;
                // no word of it: no frames left, or the round is over
                let spent = holds.is_none() && frames.budget.left(now()) < SEARCH_FRAMES;
                if later || spent || holds.is_none() && (asks.over() || now() >= frames.until) {
                    s.todo.put_back(item, true);
                    over = true;
                }
                r.add(&part);
                // likely lost, and left for want of frames: the box says so
                if spent && s.held == 0 {
                    r.put_off += s.todo.len();
                }
                if s.held >= HELD_ENOUGH {
                    s.todo = Turns::default();
                    s.read = true;
                }
                over |= now() >= frames.until || asks.over();
            }
            if s.read && s.todo.is_empty() {
                all.on.remove(&place);
                all.rest.insert(place, t + SEARCH_REST);
            }
        }
        !all.on.is_empty()
    }

    // a part of this box's records, for the stripes a search is to ask after
    fn read_for(&self, s: &mut Search, owners: &[Key], me: u64, silence: &dyn Fn(u64) -> u64) {
        let mut read = 0;
        for owner in owners.iter().filter(|o| **o >= s.after.0).copied().collect::<Vec<_>>() {
            if owner != s.after.0 {
                s.after = (owner, String::new());
            }
            let local = Scoped::new(self.stores[0].clone(), &owner);
            let signers = signers_in(&local, &owner);
            loop {
                if read >= BEHIND_A_ROUND {
                    return;
                }
                let Ok(m) = missing(&local, me, &signers, silence, &s.after.1, BEHIND_PAGE) else { return };
                read += BEHIND_PAGE;
                m.mine.into_iter().for_each(|due| s.todo.add(&owner, due, owners.len()));
                match m.next {
                    Some(next) => s.after.1 = next,
                    None => break,
                }
            }
        }
        s.read = true;
    }

    // the boxes that only the Cloudflare relay reaches now, by name
    fn relay_only(&self, fleet: &Fleet) -> Vec<String> {
        let told = self.peers.told.lock().unwrap_or_else(|e| e.into_inner());
        let members = self.members();
        let mut out: Vec<String> = members.ways.iter().zip(members.names.iter().skip(1))
            .filter(|((k, _), _)| told.get(k).is_some_and(|x| x.relay) && fleet.places.iter().any(|p| p.id == place_id(k) && p.up))
            .map(|(_, n)| n.clone())
            .collect();
        out.sort();
        out
    }
}

// the fleet as one owner's space on every box
fn scoped(fleet: &Fleet, owner: &Key) -> Fleet {
    Fleet {
        places: fleet.places.clone(),
        stores: fleet.stores.iter().map(|s| s.clone().map(|s| Arc::new(Scoped::new(s, owner)) as Arc<dyn PieceStore>)).collect(),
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
    signers_read(store, owner).unwrap_or(Signers { owner: *owner, root: None, devices: vec![], left: Default::default() })
}

// the same, or an error when the store could not be read
pub fn signers_read(store: &dyn PieceStore, owner: &Key) -> std::io::Result<Signers> {
    let held = match store.get(ACCOUNT) {
        Ok(b) => Account::decode(&b).ok().filter(|a| a.owner == *owner && a.valid()),
        Err(e) if says_absent(&e) => None,
        Err(e) => return Err(e),
    };
    Ok(match held {
        Some(a) => a.signers(),
        None if store.exists(ACCOUNT_HEAD)? => Signers { owner: *owner, root: None, devices: vec![], left: Default::default() },
        None => Signers::root(*owner),
    })
}

pub fn describe(r: &Report) -> String {
    let mut s = format!(
        "{} stripe(s): rebuilt {}, removed {}, retained {}, bad {}, waiting {}, stuck {}, no room {}, lease refused {}",
        r.stripes, r.rebuilt, r.removed, r.retained, r.bad_pieces, r.waiting, r.stuck, r.no_room, r.lease_refused
    );
    // read by the box's alerts (os/base/alerts/report.sh)
    if r.behind > 0 {
        let by: Vec<&str> = r.relay_only.iter().map(String::as_str).collect();
        s.push_str(&format!(", behind: {}", crate::status::behind_words(r.behind, &by)));
    }
    s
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
    fn a_placement_and_an_inbox_are_refused_through_the_relay() {
        use crate::wire::Op;
        assert!(super::never_relayed(Op::Place) && super::never_relayed(Op::People) && !super::never_relayed(Op::Get));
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
