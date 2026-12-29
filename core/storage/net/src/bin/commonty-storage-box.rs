use clap::{Parser, Subcommand};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::Error;
use commonty_storage_net::config::{load_or_make_key, BoxConfig};
use commonty_storage_net::disks::{DiskServers, Handle, Watched};
use commonty_storage_net::removed::Removed;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::{describe, relay, Repairer};
use commonty_storage_net::status;
use commonty_storage_net::wire::{hex, unhex32};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "commonty-storage-box",
    about = "A box's piece server and its repair"
)]
struct Cli {
    #[arg(
        long,
        env = "COMMONTY_STORAGE_BOX_CONFIG",
        default_value = "/etc/commonty-storage/box.json"
    )]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print this box's public key, making the key on first use
    Key,
    /// Serve the piece store, keep the relay open and repair on a timer
    Serve,
    /// One repair round now
    Repair,
    /// Storage alerts: missing pieces, files below their ratio, history's room
    Status {
        /// machine-readable, for the box report
        #[arg(long)]
        json: bool,
    },
    /// The storing boxes the storage Worker lists, one name a line: only
    /// entries signed with its key (the box's settings' worker_key); fails
    /// when the Worker or its key is not known, or no answer that reads came
    /// within 15 s
    Peers,
    /// Looks at the home this box stands in, and connects there, for the
    /// storage service on this socket (home.rs); reads no settings
    #[cfg(target_os = "linux")]
    Home { socket: PathBuf },
    /// Opens the connections of the box owner's devices to the internet, for
    /// the storage service on this socket (way_out.rs); reads no settings
    #[cfg(target_os = "linux")]
    WayOut { socket: PathBuf },
    /// The firewall that program runs behind, for `nft -f -`
    #[cfg(target_os = "linux")]
    WayOutFirewall { uid: u32 },
    /// The home's networks and name servers in that firewall, as they are now
    #[cfg(target_os = "linux")]
    WayOutHome,
}

fn open(cfg: &BoxConfig) -> Result<(Arc<DirStore>, ed25519_dalek::SigningKey), Error> {
    let key = load_or_make_key(&cfg.key_file)?;
    Ok((Arc::new(cfg.store(false)?), key))
}

// when the TPM vouched for this box's key, and its signature, written beside it before the
// server starts (os/services/storage/bind.sh); without one, owners and the Worker
// do not take this box
fn tpm_binding(cfg: &BoxConfig) -> Option<(u64, String)> {
    let mut path = cfg.key_file.clone().into_os_string();
    path.push(".tpm");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let parsed = text
        .split_once(' ')
        .and_then(|(at, sig)| Some((at.parse().ok()?, sig.trim().to_string())));
    match parsed {
        Some(b) => Some(b),
        None => {
            eprintln!(
                "no TPM signature over this box's key at {}",
                PathBuf::from(path).display()
            );
            None
        }
    }
}

fn keys(list: &[String]) -> Result<Vec<[u8; 32]>, Error> {
    list.iter()
        .map(|k| unhex32(k).ok_or_else(|| Error::Refused(format!("not a key: {k}"))))
        .collect()
}

fn run(cli: Cli) -> Result<(), Error> {
    #[cfg(target_os = "linux")]
    if let Command::Home { socket } = &cli.command {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        return rt.block_on(commonty_storage_net::home::serve(socket)).map_err(Error::Refused);
    }
    #[cfg(target_os = "linux")]
    match &cli.command {
        Command::WayOut { socket } => {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
            return rt.block_on(commonty_storage_net::way_out::program::run(socket)).map_err(Error::Refused);
        }
        Command::WayOutFirewall { uid } => {
            print!("{}", commonty_storage_net::way_out::program::firewall(*uid));
            return Ok(());
        }
        Command::WayOutHome => {
            print!("{}", commonty_storage_net::way_out::program::home().map_err(Error::Refused)?);
            return Ok(());
        }
        _ => {}
    }
    let cfg = BoxConfig::load(&cli.config)?;
    match cli.command {
        Command::Key => {
            let key = load_or_make_key(&cfg.key_file)?;
            println!("{}", hex(&key.verifying_key().to_bytes()));
        }
        #[cfg(target_os = "linux")]
        Command::Home { .. } | Command::WayOut { .. } | Command::WayOutFirewall { .. } | Command::WayOutHome => unreachable!("answered before the settings are read"),
        Command::Peers => {
            let base = cfg
                .worker
                .as_deref()
                .ok_or_else(|| Error::Refused("no storage Worker in the settings".into()))?;
            let key = cfg
                .worker_key
                .as_deref()
                .and_then(unhex32)
                .ok_or_else(|| Error::Refused("no storage Worker key in the settings".into()))?;
            // the box report waits for this: tries of 7 s within 15 s
            let (total, each) = (std::time::Duration::from_secs(15), std::time::Duration::from_secs(7));
            for b in commonty_storage_net::arbiter::fleet_boxes_within(base, &key, total, each).map_err(Error::Refused)? {
                println!("{}", b.name);
            }
        }
        Command::Repair => {
            let (store, key) = open(&cfg)?;
            let mut r = Repairer::new(&cfg, &key, store)?;
            // the other boxes as the Worker signs them, as the server's rounds see them
            if let (Some(base), Some(wk)) = (cfg.worker.as_deref(), cfg.worker_key()?) {
                match commonty_storage_net::arbiter::Worker::new(base, Arc::new(key.clone())).boxes_signed(&wk) {
                    Ok(list) => r = r.with_listed(Arc::new(commonty_storage_net::listed::Listed::new(list))),
                    Err(e) => eprintln!("repair: the signed boxes list, not heard: {e}"),
                }
            }
            let report = r.round();
            let _ = status::save_round(&cfg, commonty_storage_net::wire::now(), &report);
            println!("{}", describe(&report));
        }
        Command::Status { json } => {
            let store = Arc::new(cfg.store(true)?) as Arc<dyn PieceStore>;
            // an owner an admin removed is no one's alert: its pieces wait to be erased
            let removed = Removed::load(cfg.state(), cfg.removed_grace)?;
            // with the users service, every member's space held here
            let mut all = cfg.owner_keys()?;
            if cfg.users.is_some() {
                all.extend(commonty_storage_net::service::spaces_in(store.as_ref()));
            }
            all.sort();
            all.dedup();
            let owners: Vec<[u8; 32]> = all.into_iter().filter(|o| !removed.has(o)).collect();
            let mut s = status::now_status(&cfg, store, &owners);
            let mut payload = 0u64;
            let mut metadata = 0u64;
            let mut pending = 0u64;
            let mut snapshot_logical = 0u64;
            let mut snapshot_physical = 0u64;
            let mut accounting_ok = true;
            let mut cleanup_warnings = 0usize;
            for disk in 0..=cfg.disks.len() {
                match cfg.on_disk(disk as u64).store(true).and_then(|store| Ok((store.retained_usage()?, store.retention_status()?))) {
                    Ok((usage, lifecycle)) => {
                        for row in usage.values() {
                            // no snapshot is held while protection is off
                            accounting_ok &= row.snapshot_accounting_complete || !commonty_storage::protection::ON;
                            payload = payload.saturating_add(row.payload_bytes);
                            metadata = metadata.saturating_add(row.metadata_bytes);
                            snapshot_logical = snapshot_logical.saturating_add(row.snapshot_bytes);
                            snapshot_physical = snapshot_physical.saturating_add(row.snapshot_physical_bytes);
                        }
                        pending = pending.saturating_add(lifecycle["pending"].as_u64().unwrap_or(0));
                        cleanup_warnings += lifecycle["warnings"].as_array().map_or(0, Vec::len);
                    }
                    Err(_) => accounting_ok = false,
                }
            }
            s["retention"] = serde_json::json!({
                "payload_bytes": payload, "metadata_bytes": metadata,
                "snapshot_attributable_logical_bytes": snapshot_logical, "snapshot_dataset_physical_bytes": snapshot_physical,
                "accounting_complete": accounting_ok, "pending_cleanup": pending,
                "cleanup_warnings": cleanup_warnings, "reserve_bytes_per_disk": cfg.retention_reserve_bytes,
            });
            if commonty_storage::retention_rpc::below_memory_floor() || commonty_storage_net::resource::network().frames.available_permits() == 0 {
                if let Some(alerts) = s["alerts"].as_array_mut() {
                    alerts.push(serde_json::json!(commonty_storage::retention_rpc::MEMORY_FLOOR_MESSAGE));
                }
            }
            if !accounting_ok || cleanup_warnings > 0 {
                if let Some(alerts) = s["alerts"].as_array_mut() {
                    alerts.push(serde_json::json!("retention cleanup or accounting needs attention; retained bytes remain protected and charged"));
                }
            }
            if json {
                println!("{s}");
            } else {
                let alerts = s["alerts"].as_array().cloned().unwrap_or_default();
                println!(
                    "{} missing piece(s), {} file(s) below their ratio, history {} bytes ({:.0}%)",
                    s["missing_pieces"],
                    s["under_target_files"],
                    s["history_bytes"],
                    s["history_share"].as_f64().unwrap_or(0.0) * 100.0
                );
                for a in alerts {
                    println!("ALERT: {}", a.as_str().unwrap_or(""));
                }
            }
        }
        Command::Serve => {
            // below the storage memory floor the box still runs: every frame
            // answers busy and its status alerts (capability.nix keeps such boxes
            // from being given storage at all)
            if commonty_storage_net::resource::network().frames.available_permits() == 0 {
                eprintln!("ALERT: {}", commonty_storage::retention_rpc::MEMORY_FLOOR_MESSAGE);
            }
            if cfg.relay_counted {
                commonty_storage_net::relay_budget::count_stand_ins();
            }
            let (store, key) = open(&cfg)?;
            let owners = cfg.owner_keys()?;
            let peers: Vec<[u8; 32]> = cfg
                .peers
                .iter()
                .map(|p| p.key())
                .collect::<Result<_, _>>()?;
            let checkers = keys(&cfg.checkers)?;
            // disk 0 is the data directory; each other disk is served while
            // its store opens, and down (its place only) when it does not: a
            // disk's store is made only where the box set its directory up,
            // on the mounted disk (os/services/storage)
            let mut stores = vec![(0u64, Some(store))];
            for (i, dir) in cfg.disks.iter().enumerate() {
                let d = i as u64 + 1;
                let s = if cfg.retention_socket.is_some() || dir.is_dir() {
                    cfg.on_disk(d).store(false).map_err(|e| eprintln!("disk {d} ({}): {e}", dir.display())).ok()
                } else {
                    eprintln!("disk {d} ({}) is not here", dir.display());
                    None
                };
                stores.push((d, s.map(Arc::new)));
            }
            // the transport (docs/design/transport.md): its runtime and link
            // first, so every disk's repair reaches the other boxes on it
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4).max_blocking_threads(96).enable_all().build()?;
            let link = cfg.transport.then(|| commonty_storage_net::link::Link::new(rt.handle().clone()));
            let mut servers = Vec::new();
            let mut repairers = Vec::new();
            // what this box sees of the others, for homes: in memory only
            let observer = Arc::new(commonty_storage_net::observe::Observer::new(key.verifying_key().to_bytes()));
            // the boxes the storage Worker signs for, filled by the refresh below
            let listed = Arc::new(match (cfg.worker_key()?, cfg.key_file.parent()) {
                (Some(wk), Some(dir)) => commonty_storage_net::listed::Listed::kept_at(dir.join(commonty_storage_net::listed::FILE), &wk),
                _ => commonty_storage_net::listed::Listed::default(),
            });
            listed.set_peers(peers.clone());
            // one daemon: its disks share peer observations and one repair allowance
            let peer_cache = Arc::new(commonty_storage_net::resource::PeerCache::kept_in(cfg.state()));
            let throttle = Arc::new(commonty_storage::repair::Throttle::new(cfg.repair_rate));
            for (d, store) in stores {
                let Some(store) = store else {
                    servers.push((d, None));
                    continue;
                };
                let dcfg = cfg.on_disk(d);
                let moved = if cfg.retention_socket.is_none() { commonty_storage_net::server::move_to_owner_space(&dcfg.data, &owners)? } else { 0 };
                if moved > 0 {
                    eprintln!("disk {d}: moved {moved} directories into the owner's space");
                }
                // its repair reads its own store only while its disk is whole
                let state = (d > 0).then(|| cfg.disk_states.get(d as usize - 1).cloned()).flatten();
                let local: Arc<dyn PieceStore> = match &state {
                    Some(st) => Arc::new(Watched { inner: store.clone(), state: st.clone() }),
                    None => store.clone(),
                };
                let mut repairer = Repairer::linked(&dcfg, &key, local, link.clone())?.on_disk(d).with_listed(listed.clone()).sharing_daemon(&peer_cache, &throttle);
                repairer.binding = tpm_binding(&cfg);
                let s = PieceServer::new(store, key.clone(), &owners, &peers, &checkers, cfg.staged_limit)
                    .with_time_scale(cfg.time_scale)
                    .with_removed(repairer.removed.clone())
                    .with_listed(listed.clone())
                    .on_disk(d);
                let s = match dcfg.shared_gate(key.verifying_key().to_bytes())? {
                    Some(gate) => s.with_shared(Arc::new(gate)),
                    None => s,
                };
                let s = match dcfg.tv_gate()? {
                    Some(gate) => s.with_tvs(Arc::new(gate)),
                    None => s,
                };
                // chains only at the root the users log holds, when the box reads it
                // one users log for both: the removals and the roots
                let s = match &repairer.users {
                    Some(log) => s.with_roots(Arc::new(
                        commonty_storage_net::removed::RootGate::new(Box::new(log.clone()), 10)
                            .kept_in(dcfg.state().join("roots-gone")),
                    )),
                    None => s,
                };
                let s = match cfg.worker_key()? {
                    Some(k) => s.with_arbiter(k),
                    None => s,
                };
                // the fleet's public files, signed by its admins (storage.md)
                let s = if cfg.admin_keys.is_empty() { s } else { s.with_public(cfg.admin_keys.clone()) };
                let s = match tpm_binding(&cfg) {
                    Some((at, sig)) => s.with_binding(&cfg.name, at, &sig),
                    None => s,
                };
                servers.push((d, Some(s)));
                repairers.push((d, dcfg, repairer, state));
            }
            // each disk's repair sees the box's other disks as places of their own
            let base = commonty_storage_net::service::my_place(&key);
            let states: Vec<(u64, PathBuf)> =
                cfg.disk_states.iter().enumerate().map(|(i, p)| (i as u64 + 1, p.clone())).collect();
            let all: Vec<(u64, Option<Arc<dyn PieceStore>>)> = servers
                .iter()
                .map(|(d, s)| {
                    let st = s.as_ref().map(|s| {
                        let inner = s.store.clone() as Arc<dyn PieceStore>;
                        match states.iter().find(|(o, _)| o == d) {
                            Some((_, state)) => Arc::new(Watched { inner, state: state.clone() }) as Arc<dyn PieceStore>,
                            None => inner,
                        }
                    });
                    (*d, st)
                })
                .collect();
            let repairers: Vec<_> = repairers
                .into_iter()
                .map(|(d, dcfg, mut r, state)| {
                    r.own_disks = all
                        .iter()
                        .filter(|(o, _)| *o != d)
                        .map(|(o, st)| (commonty_storage_core::disks::disk_place(base, *o), st.clone()))
                        .collect();
                    (d, dcfg, Arc::new(r), state)
                })
                .collect();
            let boxed = DiskServers::new(key.clone(), servers, states);
            let disk_servers: Vec<Arc<PieceServer>> = boxed.servers();
            // the reach book keeps only names the fleet owner's devices signed
            if let Some(first) = disk_servers.first().cloned() {
                listed.set_names_ok(Arc::new(move |n| first.fleet_named_ok(n)));
            }
            let server: Arc<dyn Handle> = Arc::new(boxed);
            // copies across homes (copies.rs): this box's room, the fleet
            // services it runs where the book names it, members' copies
            let copies = cfg.copies.clone().map(|c| {
                let copies = commonty_storage_net::copies::Copies::new(
                    Arc::new(key.clone()),
                    listed.clone(),
                    c,
                    owners.clone(),
                    cfg.key_file.parent().map(PathBuf::from),
                );
                for s in &disk_servers {
                    let _ = s.copies.set(copies.clone());
                }
                // copies for other members are paid with allowance tokens,
                // checked with the users Worker in padded hourly batches
                let allowance = match (cfg.users.clone(), cfg.key_file.parent()) {
                    (Some(users), Some(dir)) => {
                        let a = Arc::new(commonty_storage_net::allowance::Allowance::at(dir));
                        let _ = copies.payment.set(a.clone() as Arc<dyn commonty_storage_net::copies::Payment>);
                        copies.migrate_payment();
                        Some((a, users, dir.join(commonty_storage_net::listed::FILE)))
                    }
                    _ => None,
                };
                let signing = key.clone();
                let seen = observer.clone();
                let again = copies.clone();
                let every = Duration::from_secs(again.cfg.every.clamp(5, 600));
                let puller = repairers.iter().find(|r| r.0 == 0).map(|r| r.2.clone());
                std::thread::spawn(move || {
                    let mut last_pull = std::time::Instant::now();
                    let mut last_seen: Option<std::time::Instant> = None;
                    loop {
                        // what this box saw of the others, signed into its
                        // book every two minutes: homes follow soon
                        if last_seen.is_none_or(|at| at.elapsed() >= Duration::from_secs(120)) {
                            let k = signing.clone();
                            again.listed.take_statements(seen.statements(commonty_storage_net::wire::now(), &|m| ed25519_dalek::Signer::sign(&k, m).to_bytes()), vec![]);
                            last_seen = Some(std::time::Instant::now());
                        }
                        if let Some((a, users, list)) = &allowance {
                            // this box's entry in the storage Worker's signed list
                            let text = std::fs::read_to_string(list).unwrap_or_default();
                            let listed = text.split_once('\n').map(|(_, t)| t).unwrap_or_default();
                            match commonty_storage_net::allowance::own_entry(listed, &signing.verifying_key().to_bytes()) {
                                Some(entry) => {
                                    if let Err(e) = a.check_due(users, &signing, &entry) {
                                        eprintln!("allowance: tokens not checked: {e}");
                                    }
                                }
                                None => eprintln!("allowance: this box is not in the signed list yet"),
                            }
                        }
                        let run = again.round();
                        eprintln!("copies: running {run:?}");
                        // rooms run out in an hour: the book is pulled every
                        // five minutes while this box places copies
                        if last_pull.elapsed() >= Duration::from_secs(300) {
                            if let Some(p) = &puller {
                                p.pull_book();
                            }
                            last_pull = std::time::Instant::now();
                        }
                        std::thread::sleep(every);
                    }
                });
                copies
            });
            // members' inboxes for what other people send them (people.rs), on
            // the first disk; an ask's stamp is checked with the users Worker
            // while one waits, once a minute at most
            let people = match (disk_servers.first(), cfg.users.clone(), cfg.key_file.parent().map(PathBuf::from)) {
                (Some(first), Some(users), Some(dir)) => {
                    let p = commonty_storage_net::people::Inboxes::at(&dir, first.store.clone());
                    if let Err(e) = &p {
                        eprintln!("people: no inboxes on this box: {e}");
                    }
                    p.ok().map(|p| {
                        let p = Arc::new(p);
                        let _ = first.people.set(p.clone());
                        let (signing, again) = (key.clone(), p.clone());
                        std::thread::spawn(move || {
                            let me = signing.verifying_key().to_bytes();
                            // this box's entry in the storage Worker's signed list
                            let entry = || {
                                let text = String::from_utf8(commonty_storage::kept::read(&dir.join(commonty_storage_net::listed::FILE)).ok()??).ok()?;
                                commonty_storage_net::allowance::own_entry(text.split_once('\n')?.1, &me)
                            };
                            loop {
                                let wait = match again.check_due(&users, &signing, &entry) {
                                    Ok(()) => 5,
                                    Err(e) => {
                                        eprintln!("people: stamps not checked: {e}");
                                        60
                                    }
                                };
                                std::thread::sleep(Duration::from_secs(wait));
                            }
                        });
                        p
                    })
                }
                _ => None,
            };
            // the fleet's boxes, as the settings and the signed boxes list name
            // them: whom the transport and the relay take as boxes
            let mut named: Vec<(String, [u8; 32])> = cfg
                .peers
                .iter()
                .map(|p| p.key().map(|k| (p.name.clone(), k)))
                .collect::<Result<_, _>>()?;
            // itself: its own relay serves it, before the list says so
            named.push((cfg.name.clone(), key.verifying_key().to_bytes()));
            let boxes = commonty_transport::Roster::new();
            boxes.replace(commonty_storage_net::link::roster_of(&named));
            // the relay, when this box runs one: checked again on each refresh
            type GateCell = Arc<std::sync::OnceLock<Arc<commonty_storage_net::relay_gate::RelayGate>>>;
            let relay_gate: GateCell = Default::default();
            // the transport and the relays it goes through, once made
            type Cell<T> = Arc<std::sync::OnceLock<Arc<T>>>;
            let transport: Cell<commonty_transport::iroh::IrohTransport> = Default::default();
            let relays = Arc::new(commonty_storage_net::relay_check::RelaySet::default());
            let first = repairers.iter().find(|r| r.0 == 0).map(|r| r.2.clone());
            let me = commonty_transport::NodeKey(key.verifying_key().to_bytes());
            // the live change feed (docs/design/feed.md): told of every change
            // the disks store, and by the box's other programs on a local
            // socket; devices away are woken through the storage Worker
            let wake = cfg.worker.as_ref().map(|base| {
                Arc::new(commonty_storage_net::feed::WorkerWake {
                    worker: commonty_storage_net::arbiter::Worker::new(base, Arc::new(key.clone())),
                    hub: std::sync::OnceLock::new(),
                })
            });
            let batcher = wake.clone().map(|w| commonty_feed::wake::Batcher::new(w));
            let feed = commonty_feed::Hub::new(
                me,
                Arc::new(commonty_storage_net::feed::BoxGate { servers: disk_servers.clone() }),
                batcher.clone(),
                cfg.key_file.parent().map(|d| d.join("feed-parked")),
            );
            if let Some(w) = &wake {
                let _ = w.hub.set(Arc::downgrade(&feed));
            }
            // the private networks' records, carried by the feed and checked
            // here (network.rs); their router once the transport is up
            let keeper = commonty_storage_net::network::signers(&cfg).map(|s| {
                let k = Arc::new(commonty_network::kept::Keeper::new(s, cfg.key_file.parent().map(|d| d.join("network-records.json"))));
                feed.set_carry(k.clone());
                // the users log read from it while the Worker cannot be, and
                // served from it to anyone, as the Worker serves it
                for r in &repairers {
                    if let Some(log) = &r.2.users {
                        log.set_copy(k.clone());
                    }
                }
                for s in &disk_servers {
                    s.set_users_log(k.clone());
                }
                k
            });
            if keeper.is_none() {
                eprintln!("network: no private networks (the settings lack users_owner, admin_keys, users_names_key or control_key)");
            } else if std::path::Path::new(commonty_network::NODE_FILE).parent().is_some_and(|d| d.is_dir()) {
                // the control agent names it when it asks for this box's placements
                if let Err(e) = std::fs::write(commonty_network::NODE_FILE, format!("{}\n", hex::encode(me.0))) {
                    eprintln!("network: the node key not written: {e}");
                }
            }
            let net_trust = commonty_network::NetTrust::new();
            for s in &disk_servers {
                s.set_feed(feed.clone());
            }
            if let Some(p) = &people {
                p.set_feed(feed.clone());
            }
            if let Some(b) = batcher {
                rt.spawn(b.run());
            }
            rt.spawn(feed.clone().sweep());
            {
                let feed = feed.clone();
                rt.spawn(async move {
                    if let Err(e) = commonty_feed::local::listen(std::path::Path::new(commonty_feed::local::SOCKET), feed).await {
                        eprintln!("feed: the local socket: {e}");
                    }
                });
            }
            if let (Some(base), Some(wk)) = (cfg.worker.clone(), cfg.worker_key()?) {
                let (boxes, named, relay_gate, listed) = (boxes.clone(), named.clone(), relay_gate.clone(), listed.clone());
                let (observer, signing) = (observer.clone(), key.clone());
                let (transport, relays, first, rt, secret) = (transport.clone(), relays.clone(), first.clone(), rt.handle().clone(), key.to_bytes());
                let asker = commonty_storage_net::arbiter::Worker::new(&base, Arc::new(key.clone()));
                let every = Duration::from_secs(cfg.relay_check_every.max(60));
                // one Worker request a round (an hour) for the list of keys;
                // where boxes answer and their relays come from the boxes
                // themselves, in the reach book (reach.rs), those that did
                // not answer asked again sooner (book_asks.rs). A list not
                // heard (the box is up before the home's router) is asked for
                // again sooner too, and meanwhile the one kept on disk counts
                std::thread::spawn(move || {
                    let unheard = commonty_storage_net::backoff::Backoff::new();
                    // when the list is asked for next, and a round of the book
                    let (mut next, mut book) = (0, 0);
                    let checking = Arc::new(tokio::sync::Mutex::new(()));
                    loop {
                        let t = commonty_storage_net::wire::now();
                        let mut news = false;
                        if t >= next {
                            next = t + every.as_secs();
                            let heard = asker.boxes_signed_text(&wk).or_else(|e| {
                                eprintln!("transport: the signed boxes list, not heard ({e}); the plain one");
                                commonty_storage_net::arbiter::fleet_boxes_text(&base, &wk)
                            });
                            match heard {
                                Ok((text, list)) => {
                                    listed.heard(&text, list);
                                    unheard.ok();
                                    news = true;
                                }
                                Err(e) => {
                                    eprintln!("transport: the fleet's boxes, not heard: {e}");
                                    next = next.min(t + unheard.failed(t, None));
                                }
                            }
                        }
                        let round = news || t >= book;
                        if round {
                            book = t + every.as_secs();
                            // what this box saw of the others, signed, before
                            // the book from two others (statements and records)
                            let signing = signing.clone();
                            listed.take_statements(observer.statements(t, &|m| ed25519_dalek::Signer::sign(&signing, m).to_bytes()), vec![]);
                        }
                        if let Some(f) = first.as_ref() {
                            news |= f.pull_book_at(t, round) > 0;
                        }
                        if news {
                            // the list with where each box answers, from the book
                            let list = listed.boxes();
                            let mut all = named.clone();
                            all.extend(list.iter().map(|b| (b.name.clone(), b.key)));
                            boxes.replace(commonty_storage_net::link::roster_of(&all));
                            if let Some(g) = relay_gate.get() {
                                g.recheck();
                            }
                            // the relays that passed, and those of other homes checked from here
                            if let Some(t) = transport.get() {
                                let mine = first.as_ref().and_then(|r| r.home_of(&me.0));
                                let listed: Vec<_> = list
                                    .iter()
                                    .filter(|b| b.key != me.0)
                                    .filter_map(|b| b.relay.as_ref().filter(|r| r.ok).map(|r| r.spec.clone()))
                                    .collect();
                                let others: Vec<_> = list
                                    .iter()
                                    .filter_map(|b| {
                                        let r = b.relay.as_ref()?;
                                        let k = commonty_transport::NodeKey(b.key);
                                        Some((k, first.as_ref().and_then(|f| f.home_of(&b.key)), r.spec.clone()))
                                    })
                                    .collect();
                                // beside this loop, one at a time: a box that does
                                // not answer takes a minute, and the asking for the
                                // book goes on after seconds
                                let (t, relays, checking) = (t.clone(), relays.clone(), checking.clone());
                                rt.spawn(async move {
                                    let _one = checking.lock().await;
                                    relays.listed(&t, listed).await;
                                    commonty_storage_net::relay_check::check_others(t, &relays, secret, mine, others).await;
                                });
                            }
                        }
                        let again = first.as_ref().and_then(|f| f.book_next()).map_or(next, |b| b.min(next));
                        listed.wait(Duration::from_secs(again.saturating_sub(commonty_storage_net::wire::now()).max(1)));
                    }
                });
            }
            // every relay server this box runs, for the gate's kicks
            let servers: Arc<Mutex<Vec<std::sync::Weak<commonty_transport::relay::Relay>>>> = Default::default();
            let tunnel = cfg.relay_listen.is_some() && cfg.relay_url.is_some();
            if tunnel || (cfg.relay_public && link.is_some()) {
                // the users log, for the members whose devices it serves
                let members = repairers.iter().find(|r| r.0 == 0).and_then(|r| r.2.users.clone()).map(|log| {
                    Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(log), 10))
                });
                let gate = commonty_storage_net::relay_gate::RelayGate::kept(
                    boxes.clone(),
                    members,
                    disk_servers.first().map(|s| s.store.clone() as Arc<dyn PieceStore>),
                    // beside the key, outside the piece store
                    cfg.key_file.parent().map(|d| d.join("relay-chains")),
                );
                // guests by the signed guests ledger the keeper holds; with no
                // keeper, no guests
                let gate = match &keeper {
                    Some(k) => gate.with_guests(k.clone()),
                    None => gate,
                };
                let _ = relay_gate.set(gate.clone());
                let kicked = servers.clone();
                gate.on_kick(Arc::new(move |k| {
                    for s in kicked.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|w| w.upgrade()) {
                        s.kick(k);
                    }
                }));
                // every key it serves checked against what is known every two
                // seconds, and against the users log every five minutes
                let again = gate.clone();
                std::thread::spawn(move || {
                    let mut round = 0u64;
                    loop {
                        std::thread::sleep(Duration::from_secs(2));
                        round += 1;
                        let n = if round % 150 == 0 { again.recheck() } else { again.sweep() };
                        if n > 0 {
                            eprintln!("relay: {n} key(s) no longer served");
                        }
                    }
                });
            }
            // the tunnel's relay, kept for the life of the process
            let mut keep = Vec::new();
            if let (Some(listen), Some(url), Some(gate)) = (&cfg.relay_listen, &cfg.relay_url, relay_gate.get()) {
                let listen: std::net::SocketAddr = listen
                    .parse()
                    .map_err(|e| Error::Refused(format!("relay_listen {listen}: {e}")))?;
                let relay = rt
                    .block_on(commonty_transport::relay::Relay::spawn(listen, url, gate.clone(), cfg.relay_rate))
                    .map_err(|e| Error::Refused(format!("relay: {e}")))?;
                let relay = Arc::new(relay);
                servers.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::downgrade(&relay));
                keep.push(relay);
                eprintln!("relay on {listen} as {url}");
            }
            // the transport, before the binding names its addresses
            if let Some(link) = &link {
                let trust = Arc::new(commonty_network::boxside::Either {
                    first: Arc::new(commonty_storage_net::link::BoxTrust { boxes: boxes.clone(), servers: disk_servers.clone() }),
                    net: net_trust.clone(),
                });
                #[cfg(target_os = "linux")]
                let way = Arc::new(std::sync::OnceLock::new());
                #[cfg(target_os = "linux")]
                let trust = Arc::new(commonty_storage_net::way_out::Trusts { others: trust, way: way.clone() });
                let mut c = commonty_transport::iroh::Config::new(key.to_bytes(), trust);
                c.alpns = vec![
                    commonty_storage_net::link::ALPN.to_vec(),
                    commonty_storage_net::relay_check::CHECK_ALPN.to_vec(),
                    commonty_feed::ALPN.to_vec(),
                ];
                if keeper.is_some() {
                    c.alpns.push(commonty_network::ALPN.to_vec());
                    c.alpns.push(commonty_network::net_records::ALPN.to_vec());
                }
                if cfg.convert_socket.is_some() {
                    c.alpns.push(commonty_storage_net::convert::ALPN.to_vec());
                }
                if keeper.is_some() && cfg.compute_now.is_some() {
                    c.alpns.push(commonty_storage_net::compute_now::ALPN.to_vec());
                }
                if keeper.is_some() && cfg.compute_game.is_some() {
                    c.alpns.push(commonty_storage_net::game::ALPN.to_vec());
                }
                #[cfg(target_os = "linux")]
                if keeper.is_some() && cfg.home_devices.is_some() {
                    c.alpns.push(commonty_storage_net::home::ALPN.to_vec());
                }
                #[cfg(target_os = "linux")]
                if keeper.is_some() && cfg.way_out.is_some() && cfg.home_owner.is_some() {
                    c.alpns.push(commonty_network::out::link::ALPN.to_vec());
                    c.alpns.push(commonty_network::out::SAY.to_vec());
                }
                if cfg.ai.is_some() {
                    c.alpns.push(commonty_storage_net::ai::ALPN.to_vec());
                }
                if copies.is_some() {
                    c.alpns.push(commonty_storage_net::replica::ALPN.to_vec());
                    c.alpns.push(commonty_storage_net::front::ALPN.to_vec());
                }
                c.relays = cfg.via.clone();
                let port = commonty_storage_net::link::PORT;
                c.bind = vec![([0, 0, 0, 0], port).into(), (std::net::Ipv6Addr::UNSPECIFIED, port).into()];
                let t = rt
                    .block_on(commonty_transport::iroh::IrohTransport::bind(c))
                    .map_err(|e| Error::Refused(format!("transport: {e}")))?;
                eprintln!("transport on udp {port}");
                link.set(t.clone());
                let _ = transport.set(t.clone());
                // links to the fleet's other boxes for the spaces followed here
                let fleet = boxes.clone();
                rt.spawn(feed.clone().keep_links(
                    t.clone(),
                    Arc::new(move || fleet.boxes().into_iter().map(commonty_transport::NodeAddr::new).collect()),
                ));
                // its own relay on the internet, when it can be reached there
                let role = match (cfg.relay_public, relay_gate.get(), &first) {
                    (true, Some(gate), Some(first)) => {
                        let dir = cfg.key_file.parent().map(|d| d.join("relay-tls")).unwrap_or_else(|| PathBuf::from("relay-tls"));
                        let cert = commonty_transport::relay::RelayCert::load_or_make(&dir).map_err(Error::Refused)?;
                        let homes = first.clone();
                        let role = commonty_storage_net::relay_check::RelayRole::new(
                            me,
                            cert.clone(),
                            3 * cfg.relay_check_every.max(60),
                            Box::new(move |k: &commonty_transport::NodeKey| homes.home_of(&k.0)),
                        );
                        let _ = first.relay.set(role.clone());
                        let (gate, rate, servers, named) = (gate.clone(), cfg.relay_rate, servers.clone(), cfg.relay_address);
                        let (t, relays, first, role2) = (t.clone(), relays.clone(), first.clone(), role.clone());
                        rt.spawn(async move {
                            let mapping = commonty_transport::relay::Mapping::new(
                                commonty_storage_net::relay_check::RELAY_TCP,
                                commonty_storage_net::relay_check::RELAY_UDP,
                            );
                            let start = move |spec: &commonty_transport::RelaySpec| -> futures_util::future::BoxFuture<'static, Result<commonty_transport::relay::Relay, String>> {
                                let any: std::net::IpAddr = match spec.addr().map(|a| a.ip()) {
                                    Some(std::net::IpAddr::V6(_)) => std::net::Ipv6Addr::UNSPECIFIED.into(),
                                    _ => std::net::Ipv4Addr::UNSPECIFIED.into(),
                                };
                                let urls = vec![spec.url.clone(), commonty_storage_net::relay_check::own_alias(cert.pin()).url];
                                let (cert, gate) = (cert.clone(), gate.clone());
                                Box::pin(async move {
                                    let r = commonty_transport::relay::Relay::spawn_public(
                                        (any, commonty_storage_net::relay_check::RELAY_TCP).into(),
                                        (any, commonty_storage_net::relay_check::RELAY_UDP).into(),
                                        &cert,
                                        &urls,
                                        gate,
                                        rate,
                                    )
                                    .await?;
                                    Ok(r)
                                })
                            };
                            let mut running: Option<commonty_storage_net::relay_check::Running> = None;
                            let mut last = None;
                            loop {
                                commonty_storage_net::relay_check::tend(&role2, &mapping, &t, &relays, named, &mut running, &start).await;
                                if let Some(r) = &running {
                                    let mut s = servers.lock().unwrap_or_else(|e| e.into_inner());
                                    s.retain(|w| w.strong_count() > 0);
                                    if !s.iter().any(|w| w.ptr_eq(&Arc::downgrade(&r.relay))) {
                                        s.push(Arc::downgrade(&r.relay));
                                    }
                                }
                                // the binding told again when the offer or its check moved
                                let now_rec = role2.record(commonty_storage_net::wire::now());
                                if now_rec != last {
                                    last = now_rec;
                                    let f = first.clone();
                                    let _ = tokio::task::spawn_blocking(move || f.bind()).await;
                                }
                                tokio::time::sleep(Duration::from_secs(60)).await;
                            }
                        });
                        Some(role)
                    }
                    _ => None,
                };
                // converting videos for owners' devices, read from each
                // owner's places as the first disk's repair sees them
                let convert: Option<commonty_storage_net::link::Other> = match (&cfg.convert_socket, &first) {
                    (Some(sock), Some(first)) => {
                        let first = first.clone();
                        let stores: commonty_storage_net::convert::Stores = Arc::new(move |owner: &[u8; 32]| {
                            let f = first.fleet();
                            f.places
                                .iter()
                                .zip(f.stores)
                                .filter_map(|(p, s)| {
                                    s.map(|s| (p.id, Arc::new(commonty_storage::boxes::Scoped::new(s, owner)) as Arc<dyn PieceStore>))
                                })
                                .collect()
                        });
                        let c = commonty_storage_net::convert::Convert::new(me.0, sock.clone(), disk_servers.clone(), stores);
                        eprintln!("converting videos through {}", sock.display());
                        Some(Arc::new(move |conn| Box::pin(c.clone().answer(conn))))
                    }
                    _ => None,
                };
                let router = keeper.clone().map(|k| {
                    let r = commonty_network::Router::new(t.clone());
                    net_trust.set(&r);
                    rt.spawn(commonty_network::boxside::follow_records(k.clone(), r.clone()));
                    #[cfg(target_os = "linux")]
                    if let Some(path) = &cfg.network_attach {
                        let gid = cfg.network_attach_group.as_deref().and_then(commonty_network::boxside::group);
                        let _g = rt.enter();
                        match commonty_network::boxside::attach_socket(path, gid) {
                            Ok(l) => {
                                rt.spawn(commonty_network::vm::serve_attach(r.clone(), l));
                                eprintln!("network: VMs attach at {}", path.display());
                            }
                            Err(e) => eprintln!("network: the attach socket {}: {e}", path.display()),
                        }
                    }
                    if let Some(users) = cfg.users.clone() {
                        let stores: Vec<Arc<dyn PieceStore>> = disk_servers.iter().map(|s| s.store.clone() as Arc<dyn PieceStore>).collect();
                        let (hub, k, data) = (feed.clone(), k.clone(), cfg.data.clone());
                        let every = Duration::from_secs(cfg.users_every.clamp(30, 3600));
                        std::thread::spawn(move || commonty_storage_net::network::feed_own(hub, k, users, stores, data, every));
                    }
                    // a packet for an asleep game server here wakes it
                    #[cfg(unix)]
                    if let Some(sock) = &cfg.compute_wake {
                        r.set_wake(commonty_storage_net::game::wake_hook(Arc::downgrade(&r), sock.clone()));
                        eprintln!("network: asleep game servers woken through {}", sock.display());
                    }
                    eprintln!("network: the router on the transport");
                    r
                });
                let compute_now: Option<commonty_storage_net::link::Other> = match (&cfg.compute_now, &router) {
                    (Some(sock), Some(r)) => {
                        let c = Arc::new(commonty_storage_net::compute_now::ComputeNow { socket: sock.clone(), router: r.clone() });
                        eprintln!("computers: what they do now through {}", sock.display());
                        Some(Arc::new(move |conn| Box::pin(c.clone().answer(conn))))
                    }
                    _ => None,
                };
                let game: Option<commonty_storage_net::link::Other> = match (&cfg.compute_game, &router, &keeper) {
                    (Some(sock), Some(r), Some(k)) => {
                        let g = Arc::new(commonty_storage_net::game::Game { socket: sock.clone(), router: r.clone(), keeper: k.clone() });
                        eprintln!("game servers: the app's asks through {}", sock.display());
                        Some(Arc::new(move |conn| Box::pin(g.clone().answer(conn))))
                    }
                    _ => None,
                };
                let mut extra: Vec<(&'static [u8], commonty_storage_net::link::Other)> = Vec::new();
                if let Some(k) = &keeper {
                    let r = commonty_network::net_records::Records::new(k.clone());
                    extra.push((commonty_network::net_records::ALPN, Arc::new(move |conn| Box::pin(r.clone().answer(conn)))));
                }
                #[cfg(target_os = "linux")]
                if let (Some(sock), Some(owner), Some(r), Some(k)) = (&cfg.home_devices, &cfg.home_owner, &router, &keeper) {
                    let h = commonty_storage_net::home::Home::new(sock.clone(), owner.clone(), r.clone(), k.clone());
                    rt.spawn(h.clone().follow());
                    eprintln!("home: devices the owner switched on, through {}", sock.display());
                    extra.push((commonty_storage_net::home::ALPN, Arc::new(move |conn| Box::pin(h.clone().answer(conn)))));
                }
                #[cfg(target_os = "linux")]
                if let (Some(sock), Some(owner), Some(k)) = (&cfg.way_out, &cfg.home_owner, &keeper) {
                    let t = t.clone();
                    let w = commonty_storage_net::way_out::WayOut::new(sock.clone(), owner.clone(), cfg.key_file.with_file_name("way-out.json"), k.clone(), Arc::new(move || commonty_transport::Transport::addr(&*t).direct.iter().map(|a| a.ip()).collect()));
                    let _ = way.set(w.clone());
                    eprintln!("way out: the owner's devices, once allowed, through {}", sock.display());
                    for alpn in [commonty_network::out::link::ALPN, commonty_network::out::SAY] {
                        let w = w.clone();
                        extra.push((alpn, Arc::new(move |conn| Box::pin(w.clone().answer(conn)))));
                    }
                }
                if let Some(paths) = cfg.ai.clone() {
                    eprintln!("AI: the owner's asks through {}", paths.answer.display());
                    let of = disk_servers.clone();
                    let ai = commonty_storage_net::ai::Ai::new(paths, Arc::new(move |space, device| of.iter().any(|s| s.may_read(space, device))));
                    extra.push((commonty_storage_net::ai::ALPN, Arc::new(move |conn| Box::pin(ai.clone().answer(conn)))));
                }
                if let Some(c) = &copies {
                    // a newer placement passed on by another copy counts as
                    // the owner's device signed it, by the owner's account here
                    let first = disk_servers.first().cloned();
                    let signers: commonty_storage_net::replica::SignersOf = Arc::new(move |o: &[u8; 32]| first.as_ref().map(|s| s.signers_now(o)));
                    let replicas = commonty_storage_net::replica::Replicas::new(c.clone(), t.clone(), signers, cfg.key_file.parent().map(PathBuf::from));
                    rt.spawn(replicas.clone().beat());
                    extra.push((commonty_storage_net::replica::ALPN, Arc::new(move |conn| Box::pin(replicas.clone().answer(conn)))));
                    let c2 = c.clone();
                    extra.push((commonty_storage_net::front::ALPN, Arc::new(move |conn| Box::pin(commonty_storage_net::front::answer(c2.clone(), conn)))));
                    if let Some(at) = c.cfg.front.clone() {
                        let (c3, t3) = (c.clone(), t.clone() as Arc<dyn commonty_transport::Transport>);
                        rt.spawn(async move {
                            match tokio::net::TcpListener::bind(&at).await {
                                Ok(l) => {
                                    eprintln!("front door on {at}");
                                    commonty_storage_net::front::listen(l, c3, Some(t3)).await
                                }
                                Err(e) => eprintln!("front door {at}: {e}"),
                            }
                        });
                    }
                }
                rt.spawn(commonty_storage_net::link::serve_all(t, server.clone(), role, Some(feed.clone()), convert, router, compute_now, game, Some(observer.clone()), extra));
            }
            for (_, _, r, _) in &repairers {
                let first = r.clone();
                std::thread::spawn(move || first.bind());
            }
            // the fleet's public files as the release names them (public_fetch.rs):
            // one slow, paced thread, with disk 0's gate as this box's own area
            let local = disk_servers.first().and_then(|s| s.public_store());
            let repair = repairers.iter().find(|r| r.0 == 0).map(|r| r.2.clone());
            if let (Some(index), Some(local), Some(repair)) = (cfg.public_index.clone(), local, repair) {
                let (admins, every, rate) = (cfg.admin_keys.clone(), Duration::from_secs(cfg.public_every.max(600)), cfg.public_rate);
                let me = hex(&key.verifying_key().to_bytes());
                std::thread::spawn(move || loop {
                    // after the box has heard the fleet's other boxes
                    std::thread::sleep(Duration::from_secs(900));
                    let boxes = repair.public_boxes(local.clone());
                    for said in commonty_storage_net::public_fetch::round(&index, &admins, &me, &boxes, rate) {
                        eprintln!("public: {said}");
                    }
                    std::thread::sleep(every.saturating_sub(Duration::from_secs(900)));
                });
            }
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind(&cfg.listen).await?;
                eprintln!(
                    "serving {} disk(s) from {} as {}",
                    disk_servers.len(),
                    cfg.data.display(),
                    hex(&key.verifying_key().to_bytes())
                );
                if let Some(base) = cfg.relay.clone() {
                    tokio::spawn(relay(server.clone(), key.clone(), base));
                }
                let every = Duration::from_secs(cfg.repair_every.max(1));
                for (s, (d, dcfg, repairer, state)) in disk_servers.into_iter().zip(repairers) {
                    tokio::spawn(async move {
                        loop {
                            // longer while the fleet is quiet (relay_budget.rs)
                            let quiet = commonty_storage_net::relay_budget::quiet_now();
                            tokio::time::sleep(Duration::from_secs(commonty_storage_net::relay_budget::stretch(every.as_secs(), quiet))).await;
                            // a disk that failed is not touched at all: reads of a
                            // pool that lost its disk can spin in the kernel, past
                            // any kill, and hold up the box's shutdown
                            if !commonty_storage_net::disks::healthy(state.as_deref()) {
                                continue;
                            }
                            let Ok(round_permit) = commonty_storage_net::resource::repair_rounds().acquire_owned().await else { break; };
                            let (r, s) = (repairer.clone(), s.clone());
                            let done = tokio::task::spawn_blocking(move || {
                                let _round_permit = round_permit;
                                s.expire_staged();
                                let public = s.sweep_public_checked();
                                s.refresh_members();
                                let mut report = r.round();
                                if let Err(error) = public {
                                    eprintln!("public inventory pending: {error}");
                                    report.waiting += 1; report.scrub_pending = true;
                                }
                                report
                            })
                            .await;
                            if let Ok(report) = done {
                                eprintln!("repair (disk {d}): {}", describe(&report));
                                // the box's report is disk 0's
                                if d == 0 {
                                    let at = commonty_storage_net::wire::now();
                                    if let Err(e) = status::save_round(&dcfg, at, &report) {
                                        eprintln!("repair: status not written: {e}");
                                    }
                                }
                            }
                        }
                    });
                }
                commonty_storage_net::service::direct_observed(listener, server, key, observer, listed).await
            })?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    // ring, as everywhere here (rustls 0.23.48 marks it for lacking post-quantum key exchange)
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty-storage-box: {e}");
            ExitCode::FAILURE
        }
    }
}
