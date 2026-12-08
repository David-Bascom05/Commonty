use clap::{Parser, Subcommand};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::Error;
use commonty_storage_net::config::{load_or_make_key, BoxConfig};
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
            let moved = commonty_storage_net::server::move_to_owner_space(&cfg.data, &owners)?;
            if moved > 0 {
                eprintln!("moved {moved} directories into the owner's space");
            }
            let peers: Vec<[u8; 32]> = cfg
                .peers
                .iter()
                .map(|p| p.key())
                .collect::<Result<_, _>>()?;
            let mut repairer = Repairer::new(&cfg, &key, store.clone() as Arc<dyn PieceStore>)?;
            repairer.binding = tpm_binding(&cfg);
            let server = {
                let s = PieceServer::new(
                    store.clone(),
                    key.clone(),
                    &owners,
                    &peers,
                    &keys(&cfg.checkers)?,
                    cfg.staged_limit,
                )
                .with_removed(repairer.removed.clone());
                let s = match cfg.shared_gate(key.verifying_key().to_bytes())? {
                    Some(gate) => s.with_shared(Arc::new(gate)),
                    None => s,
                };
                // chains only at the root the users log holds, when the box reads it
                // one users log for both: the removals and the roots
                let s = match &repairer.users {
                    Some(log) => s.with_roots(Arc::new(
                        commonty_storage_net::removed::RootGate::new(Box::new(log.clone()), 10).kept_in(cfg.data.join("roots-gone")),
                    )),
                    None => s,
                };
                let s = match cfg.worker_key()? {
                    Some(k) => s.with_arbiter(k),
                    None => s,
                };
                Arc::new(match tpm_binding(&cfg) {
                    Some((at, sig)) => s.with_binding(&cfg.name, at, &sig),
                    None => s,
                })
            };
            let repairer = Arc::new(repairer);
            let first = repairer.clone();
            std::thread::spawn(move || first.bind());
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind(&cfg.listen).await?;
                eprintln!("serving {} as {}", cfg.data.display(), hex(&server.key()));
                if let Some(base) = cfg.relay.clone() {
                    tokio::spawn(relay(server.clone(), key.clone(), base));
                }
                let every = Duration::from_secs(cfg.repair_every.max(1));
                let round_cfg = cfg.clone();
                let s = server.clone();
                tokio::spawn(async move {
                    loop {
                        tokio::time::sleep(every).await;
                        let (r, s) = (repairer.clone(), s.clone());
                        let done = tokio::task::spawn_blocking(move || {
                            s.expire_staged();
                            s.refresh_members();
                            r.round()
                        })
                        .await;
                        if let Ok(report) = done {
                            eprintln!("repair: {}", describe(&report));
                            let at = commonty_storage_net::wire::now();
                            if let Err(e) = status::save_round(&round_cfg, at, &report) {
                                eprintln!("repair: status not written: {e}");
                            }
                        }
                    }
                });
                direct(listener, server, key).await
            })?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let _ = rustls::crypto::ring::default_provider().install_default();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty-storage-box: {e}");
            ExitCode::FAILURE
        }
    }
}
