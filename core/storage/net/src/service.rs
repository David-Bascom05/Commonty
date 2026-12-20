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
use commonty_storage::repair::{run_box, Arbiter, Fleet, FullCheck, Helpers, LocalArbiter, Report, Throttle, WEEK};
use commonty_storage_core::disks::{disk_place, MAX_DISKS};
use commonty_storage_core::place::Place;
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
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
    crate::noise::serve(
        listener,
        key,
        Arc::new(move |frame: &[u8]| server.handle(frame)),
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

async fn relay_once(server: &Arc<dyn crate::disks::Handle>, key: &SigningKey, base: &str) -> Result<(), String> {
    let url = connect_url(key, base, now());
    let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MOST_FRAME + 64))
        .max_frame_size(Some(MOST_FRAME + 64));
    let (ws, _) = tokio_tungstenite::connect_async_with_config(url, Some(config), false)
        .await
        .map_err(|e| e.to_string())?;
    eprintln!("relay: connected to {base}");
    let (mut tx, mut rx) = ws.split();
    let (out, mut outq) = tokio::sync::mpsc::channel::<Message>(16);
    let writer = tokio::spawn(async move {
        while let Some(m) = outq.recv().await {
            if tx.send(m).await.is_err() {
                break;
            }
        }
    });
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    let result = loop {
        tokio::select! {
            _ = ping.tick() => {
                if out.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break Err("closed".to_string());
                }
            }
            m = rx.next() => match m {
                Some(Ok(Message::Binary(data))) if data.len() > 4 => {
                    let s = server.clone();
                    let out = out.clone();
                    let k = key.clone();
                    tokio::spawn(async move {
                        let id = data.slice(..4);
                        let frame = data.slice(4..);
                        // a placement never comes through the Cloudflare relay
                        if let Ok((req, rid)) = crate::wire::Request::open(&frame) {
                            if req.op == crate::wire::Op::Place {
                                let mut msg = id.to_vec();
                                msg.extend_from_slice(&crate::wire::Answer::status(crate::wire::Status::Refused, "never through the relay").seal(&k, &rid));
                                let _ = out.send(Message::Binary(msg.into())).await;
                                return;
                            }
                        }
                        let answer = tokio::task::spawn_blocking(move || s.handle(&frame))
                            .await
                            .unwrap_or_default();
                        let mut msg = id.to_vec();
                        msg.extend_from_slice(&answer);
                        let _ = out.send(Message::Binary(msg.into())).await;
                    });
                }
                Some(Ok(Message::Close(_))) | None => break Ok(()),
                Some(Ok(_)) => {}
                Some(Err(e)) => break Err(e.to_string()),
            }
        }
    };
    writer.abort();
    result
}

// A box's own repair: its piece store, the other boxes through the network,
// and the Worker's leases.
pub struct Repairer {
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
    pub throttle: Throttle,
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
    last_round: Mutex<Option<u64>>,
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

fn remote_store(key: &SigningKey, link: &Option<Arc<crate::link::Link>>, pk: &Key, routes: Vec<Route>) -> Arc<dyn PieceStore> {
    let remote = RemoteStore::new(*pk, Arc::new(key.clone()), routes);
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
            stores.push(remote_store(key, &link, &pk, routes.clone()));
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
            throttle: Throttle::new(cfg.repair_rate),
            started: now(),
            binding: None,
            bound: std::sync::atomic::AtomicBool::new(false),
            told: Mutex::new(None),
            seen: Mutex::new(HashMap::new()),
            names,
            located: Mutex::new(HashMap::new()),
            relay: std::sync::OnceLock::new(),
            removed: Arc::new(Removed::load(&cfg.data, cfg.removed_grace)?),
            users: cfg.users_log()?.map(Arc::new),
            closures: match cfg.users {
                Some(_) => Some(Arc::new(crate::closed::Closures::load(&cfg.data, cfg.time_policy(), Box::new(crate::closed::Roughtime))?)),
                None => None,
            },
            own_disks: Vec::new(),
            peer_ways,
            own_key: Arc::new(key.clone()),
            peer_disks: Mutex::new(HashMap::new()),
            link,
            listed: None,
            listed_stores: Mutex::new(HashMap::new()),
            last_round: Mutex::new(None),
        })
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
                    let st = remote_store(self.own_key.as_ref(), &self.link, &b.key, routes.clone());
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
    pub fn serving(&self) -> Vec<Key> {
        let mut all = self.owners.clone();
        if self.users.is_some() {
            all.extend(spaces(&self.cfg.data));
        }
        all.sort();
        all.dedup();
        all.into_iter().filter(|o| !self.removed.has(o) && self.users.as_ref().is_none_or(|u|
            u.allows(o, commonty_accounts_core::policy::Purpose::InternalRepair, now()).unwrap_or(false))).collect()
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

    pub fn my_place(&self) -> u64 {
        self.places[0].id
    }

    // which boxes answer, and with how much room, asked all at once
    pub fn fleet(&self) -> Fleet {
        let members = self.members();
        let free: Vec<Option<u64>> = std::thread::scope(|s| {
            let asks: Vec<_> = members
                .stores
                .iter()
                .map(|st| s.spawn(move || st.free().ok()))
                .collect();
            asks.into_iter().map(|a| a.join().ok().flatten()).collect()
        });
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
        for (p, f) in places.iter_mut().zip(&free) {
            p.up = f.is_some();
            p.free = f.unwrap_or(0);
            if p.up {
                seen.insert(p.id, t);
            }
        }
        let mut stores: Vec<Option<Arc<dyn PieceStore>>> = members.stores.iter().cloned().map(Some).collect();
        // every other disk is a place too, in its box: this box's own, and
        // each peer's as it says (a peer that does not answer, its disks as
        // last said, down)
        let base = places.clone();
        for (id, st) in &self.own_disks {
            let f = st.as_ref().and_then(|st| st.free().ok());
            places.push(Place { id: *id, up: f.is_some(), free: f.unwrap_or(0), ..base[0] });
            stores.push(st.clone());
        }
        // what each peer box says of its disks, or nothing from one that is down
        let said: Vec<Option<Vec<DiskSaid>>> = std::thread::scope(|s| {
            let asks: Vec<_> = (1..members.stores.len())
                .map(|i| {
                    let st = &members.stores[i];
                    let up = base[i].up;
                    s.spawn(move || if up { st.disks().ok() } else { None })
                })
                .collect();
            asks.into_iter().map(|a| a.join().ok().flatten()).collect()
        });
        let mut known = self.peer_disks.lock().unwrap_or_else(|e| e.into_inner());
        for (i, said) in (1..members.stores.len()).zip(said) {
            let (pk, routes) = &members.ways[i - 1];
            if let Some(disks) = &said {
                for (d, ..) in disks.iter().filter(|x| x.0 > 0 && x.0 < MAX_DISKS) {
                    known.entry((*pk, *d)).or_insert_with(|| {
                        Arc::new({
                            let r = RemoteStore::new(*pk, self.own_key.clone(), routes.clone()).on_disk(*d);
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
        let (Some(listed), Ok(Some(worker))) = (&self.listed, self.cfg.worker_key()) else {
            return 0;
        };
        let me = self.own_key.verifying_key().to_bytes();
        let mut others: Vec<_> = listed.boxes().into_iter().filter(|b| b.key != me).collect();
        let mut taken = 0;
        for _ in 0..2 {
            if others.is_empty() {
                break;
            }
            let mut r = [0u8; 8];
            let _ = getrandom::getrandom(&mut r);
            let b = others.swap_remove((u64::from_le_bytes(r) % others.len() as u64) as usize);
            let routes = routes_to(&self.cfg, self.link.is_some(), &b.key, &b.addrs);
            let mut store = RemoteStore::new(b.key, self.own_key.clone(), routes);
            if let Some(l) = &self.link {
                store = store.with_link(l.clone());
            }
            match crate::reach::ask(&store, &worker) {
                Ok(book) => taken += listed.take_book(book),
                Err(e) => eprintln!("reach book: not from {}: {e}", b.name),
            }
        }
        taken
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
        let fleet = self.fleet();
        let t = now();
        // each piece read in full once a week, those whose turn fell since the
        // last round began; the first round after a start reads every piece in
        // full (what changed while the box was down is found at once)
        let full = {
            let mut last = self.last_round.lock().unwrap_or_else(|e| e.into_inner());
            let since = last.unwrap_or(0);
            *last = Some(t);
            FullCheck { since, every: WEEK }
        };
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let scale = self.cfg.time_scale.max(1);
        let started = self.started;
        let silence = |place: u64| -> u64 {
            let last = seen.get(&place).copied().unwrap_or(started);
            t.saturating_sub(last).saturating_mul(scale)
        };
        // each owner's space on its own: its records, its pieces, its signers, its leases
        let mut r = Report::default();
        // a removed owner's space is left as it is until it is erased
        for owner in &self.serving() {
            let helpers = Helpers {
                arbiter: self.arbiter.as_ref(),
                throttle: &self.throttle,
                now: t,
                full,
            };
            let space = Fleet {
                places: fleet.places.clone(),
                stores: fleet
                    .stores
                    .iter()
                    .map(|s| {
                        s.clone()
                            .map(|s| Arc::new(Scoped::new(s, owner)) as Arc<dyn PieceStore>)
                    })
                    .collect(),
            };
            let local = Scoped::new(self.stores[0].clone(), owner);
            let signers = signers_in(&local, owner);
            r.add(&run_box(&space, 0, &signers, &silence, &helpers));
            // the Worker learns the owner's account (a revoke) from every box
            if let (Some(w), Ok(a)) = (&self.worker, local.get(ACCOUNT)) {
                let _ = w.account(&a);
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

// the owners whose spaces the piece store at `data` holds ("o/<owner hex>/")
pub fn spaces(data: &std::path::Path) -> Vec<Key> {
    let mut out: Vec<Key> = std::fs::read_dir(data.join("o"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| crate::wire::unhex32(&e.file_name().to_string_lossy()))
        .collect();
    out.sort();
    out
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

pub fn describe(r: &Report) -> String {
    format!(
        "{} stripe(s): rebuilt {}, removed {}, bad {}, waiting {}, stuck {}, no room {}, lease refused {}",
        r.stripes, r.rebuilt, r.removed, r.bad_pieces, r.waiting, r.stuck, r.no_room, r.lease_refused
    )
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
    let mut out = Vec::new();
    if let Some(IpAddr::V4(ip)) = source("0.0.0.0:0", "192.0.2.1:9") {
        if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() {
            out.push(format!("http://{ip}:{port}"));
        }
    }
    if let Some(IpAddr::V6(ip)) = source("[::]:0", "[2001:db8::1]:9") {
        let link_local = (ip.segments()[0] & 0xffc0) == 0xfe80;
        if !ip.is_loopback() && !ip.is_unspecified() && !link_local {
            out.push(format!("http://[{ip}]:{port}"));
        }
    }
    out
}

#[cfg(test)]
mod lan_tests {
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
