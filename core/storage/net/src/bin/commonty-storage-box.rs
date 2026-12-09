use clap::{Parser, Subcommand};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::Error;
use commonty_storage_net::config::{load_or_make_key, BoxConfig};
use commonty_storage_net::disks::{DiskServers, Handle, Watched};
use commonty_storage_net::removed::Removed;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::{describe, direct, relay, Repairer};
use commonty_storage_net::status;
use commonty_storage_net::wire::{hex, unhex32};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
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
    /// when the Worker or its key is not known or its answer does not read
    Peers,
}

fn open(cfg: &BoxConfig) -> Result<(Arc<DirStore>, ed25519_dalek::SigningKey), Error> {
    let key = load_or_make_key(&cfg.key_file)?;
    Ok((Arc::new(DirStore::create(&cfg.data)?), key))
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
    let cfg = BoxConfig::load(&cli.config)?;
    match cli.command {
        Command::Key => {
            let key = load_or_make_key(&cfg.key_file)?;
            println!("{}", hex(&key.verifying_key().to_bytes()));
        }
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
            for b in commonty_storage_net::arbiter::fleet_boxes(base, &key).map_err(Error::Refused)? {
                println!("{}", b.name);
            }
        }
        Command::Repair => {
            let (store, key) = open(&cfg)?;
            let r = Repairer::new(&cfg, &key, store)?;
            let report = r.round();
            let _ = status::save_round(&cfg, commonty_storage_net::wire::now(), &report);
            println!("{}", describe(&report));
        }
        Command::Status { json } => {
            let store = Arc::new(DirStore::reading(&cfg.data)?) as Arc<dyn PieceStore>;
            // an owner an admin removed is no one's alert: its pieces wait to be erased
            let removed = Removed::load(&cfg.data, cfg.removed_grace)?;
            // with the users service, every member's space held here
            let mut all = cfg.owner_keys()?;
            if cfg.users.is_some() {
                all.extend(commonty_storage_net::service::spaces(&cfg.data));
            }
            all.sort();
            all.dedup();
            let owners: Vec<[u8; 32]> = all.into_iter().filter(|o| !removed.has(o)).collect();
            let s = status::now_status(&cfg, store, &owners);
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
                let s = if dir.is_dir() {
                    DirStore::create(dir).map_err(|e| eprintln!("disk {d} ({}): {e}", dir.display())).ok()
                } else {
                    eprintln!("disk {d} ({}) is not here", dir.display());
                    None
                };
                stores.push((d, s.map(Arc::new)));
            }
            // the transport (docs/design/transport.md): its runtime and link
            // first, so every disk's repair reaches the other boxes on it
            let rt = tokio::runtime::Runtime::new()?;
            let link = cfg.transport.then(|| commonty_storage_net::link::Link::new(rt.handle().clone()));
            let mut servers = Vec::new();
            let mut repairers = Vec::new();
            for (d, store) in stores {
                let Some(store) = store else {
                    servers.push((d, None));
                    continue;
                };
                let dcfg = cfg.on_disk(d);
                let moved = commonty_storage_net::server::move_to_owner_space(&dcfg.data, &owners)?;
                if moved > 0 {
                    eprintln!("disk {d}: moved {moved} directories into the owner's space");
                }
                // its repair reads its own store only while its disk is whole
                let state = (d > 0).then(|| cfg.disk_states.get(d as usize - 1).cloned()).flatten();
                let local: Arc<dyn PieceStore> = match &state {
                    Some(st) => Arc::new(Watched { inner: store.clone(), state: st.clone() }),
                    None => store.clone(),
                };
                let mut repairer = Repairer::linked(&dcfg, &key, local, link.clone())?.on_disk(d);
                repairer.binding = tpm_binding(&cfg);
                let s = PieceServer::new(store, key.clone(), &owners, &peers, &checkers, cfg.staged_limit)
                    .with_removed(repairer.removed.clone())
                    .on_disk(d);
                let s = match dcfg.shared_gate(key.verifying_key().to_bytes())? {
                    Some(gate) => s.with_shared(Arc::new(gate)),
                    None => s,
                };
                // chains only at the root the users log holds, when the box reads it
                // one users log for both: the removals and the roots
                let s = match &repairer.users {
                    Some(log) => s.with_roots(Arc::new(
                        commonty_storage_net::removed::RootGate::new(Box::new(log.clone()), 10)
                            .kept_in(dcfg.data.join("roots-gone")),
                    )),
                    None => s,
                };
                let s = match cfg.worker_key()? {
                    Some(k) => s.with_arbiter(k),
                    None => s,
                };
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
            let server: Arc<dyn Handle> = Arc::new(boxed);
            // the fleet's boxes, as the settings and the signed boxes list name
            // them: whom the transport and the relay take as boxes
            let named: Vec<(String, [u8; 32])> = cfg
                .peers
                .iter()
                .map(|p| p.key().map(|k| (p.name.clone(), k)))
                .collect::<Result<_, _>>()?;
            let boxes = commonty_transport::Roster::new();
            boxes.replace(commonty_storage_net::link::roster_of(&named));
            // the relay, when this box runs one: checked again on each refresh
            type GateCell = Arc<std::sync::OnceLock<Arc<commonty_storage_net::relay_gate::RelayGate>>>;
            let relay_gate: GateCell = Default::default();
            if let (Some(base), Some(wk)) = (cfg.worker.clone(), cfg.worker_key()?) {
                let (boxes, named, relay_gate) = (boxes.clone(), named.clone(), relay_gate.clone());
                // one Worker request an hour
                std::thread::spawn(move || loop {
                    match commonty_storage_net::arbiter::fleet_boxes(&base, &wk) {
                        Ok(list) => {
                            let mut all = named.clone();
                            all.extend(list.into_iter().map(|b| (b.name, b.key)));
                            boxes.replace(commonty_storage_net::link::roster_of(&all));
                            if let Some(g) = relay_gate.get() {
                                g.recheck();
                            }
                        }
                        Err(e) => eprintln!("transport: the fleet's boxes, not heard: {e}"),
                    }
                    std::thread::sleep(Duration::from_secs(3600));
                });
            }
            if let (Some(listen), Some(url)) = (&cfg.relay_listen, &cfg.relay_url) {
                let listen: std::net::SocketAddr = listen
                    .parse()
                    .map_err(|e| Error::Refused(format!("relay_listen {listen}: {e}")))?;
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
                let relay = rt
                    .block_on(commonty_transport::relay::Relay::spawn(listen, url, gate.clone(), cfg.relay_rate))
                    .map_err(|e| Error::Refused(format!("relay: {e}")))?;
                let _ = relay_gate.set(gate.clone());
                let relay = Arc::new(relay);
                let kicker = relay.clone();
                gate.on_kick(Arc::new(move |k| {
                    kicker.kick(k);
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
                // kept running by the gate's hold on it, for the life of the process
                eprintln!("relay on {listen} as {url}");
            }
            // the transport, before the binding names its addresses
            if let Some(link) = &link {
                let trust = Arc::new(commonty_storage_net::link::BoxTrust { boxes: boxes.clone(), servers: disk_servers.clone() });
                let mut c = commonty_transport::iroh::Config::new(key.to_bytes(), trust);
                c.alpns = vec![commonty_storage_net::link::ALPN.to_vec()];
                c.relays = cfg.via.clone();
                let port = commonty_storage_net::link::PORT;
                c.bind = vec![([0, 0, 0, 0], port).into(), (std::net::Ipv6Addr::UNSPECIFIED, port).into()];
                let t = rt
                    .block_on(commonty_transport::iroh::IrohTransport::bind(c))
                    .map_err(|e| Error::Refused(format!("transport: {e}")))?;
                eprintln!("transport on udp {port}");
                link.set(t.clone());
                rt.spawn(commonty_storage_net::link::serve(t, server.clone()));
            }
            for (_, _, r, _) in &repairers {
                let first = r.clone();
                std::thread::spawn(move || first.bind());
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
                            tokio::time::sleep(every).await;
                            // a disk that failed is not touched at all: reads of a
                            // pool that lost its disk can spin in the kernel, past
                            // any kill, and hold up the box's shutdown
                            if !commonty_storage_net::disks::healthy(state.as_deref()) {
                                continue;
                            }
                            let (r, s) = (repairer.clone(), s.clone());
                            let done = tokio::task::spawn_blocking(move || {
                                s.expire_staged();
                                s.refresh_members();
                                r.round()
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
                direct(listener, server, key).await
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
