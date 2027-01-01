//! The narrowly privileged owner of committed storage. It accepts logical
//! blob operations over a local socket; ordinary services own no data files.
#[cfg(unix)]
#[path = "retention/snapshots.rs"]
mod retention_snapshots;
#[cfg(unix)]
#[path = "retention/rootfs.rs"]
mod retention_rootfs;
#[cfg(unix)]
#[path = "retention/custodian.rs"]
mod retention_custodian;
use clap::{Parser, Subcommand};
use commonty_storage::{boxes::{DirStore,PieceStore}, retention_rpc::{self, Disk}};
use commonty_storage_net::config::BoxConfig;
use std::{path::PathBuf, sync::Arc};

#[derive(Parser)]
struct Cli {
    #[arg(long, env = "COMMONTY_STORAGE_BOX_CONFIG", default_value = "/etc/commonty-storage/box.json")]
    config: PathBuf,
    #[command(subcommand)] command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Migrate legacy state before the ordinary services lose filesystem access.
    Prepare,
    /// Own committed storage and serve the bounded local protocol.
    Serve,
    /// Show authoritative namespace usage, including retained/deleted data.
    Usage,
    /// Root-only held ZFS snapshots; release only proven content coverage.
    Snapshots,
    /// Root-only snapshot coverage and durable receipt signing.
    Custodian,
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = BoxConfig::load(&cli.config)?;
    let paths: Vec<_> = std::iter::once(cfg.data.clone()).chain(cfg.disks.iter().cloned()).collect();
    match cli.command {
        Command::Prepare => {
            let owners = cfg.owner_keys()?;
            for (disk, path) in paths.iter().enumerate() {
                if disk > 0 && !path.is_dir() { continue; }
                let settings = cfg.on_disk(disk as u64);
                std::fs::create_dir_all(path)?;
                std::fs::create_dir_all(settings.state())?;
                // Keep policy/cache state available to the ordinary server.
                // Existing protected payloads remain in their original place.
                if settings.state() != path {
                    for name in ["removed.json", "roots-gone"] {
                        let source = path.join(name);
                        let target = settings.state().join(name);
                        if source.is_file() && !target.exists() {
                            commonty_storage::boxes::atomic_write(settings.state(), name, &std::fs::read(&source)?, None)?;
                        }
                    }
                }
                commonty_storage_net::server::move_to_owner_space(path, &owners)?;
                // Capture legacy values while all old writers are stopped.
                DirStore::create_local(path)?;
            }
            #[cfg(unix)]
            if commonty_storage::protection::ON && cfg.retention_custodian_socket.is_some() {commonty_storage::nofollow::require();retention_custodian::prepare(&cfg)?;}
        },
        // the unit stays, so turning protection on changes no unit: nothing to
        // sign and no snapshot to hold until then
        Command::Custodian if !commonty_storage::protection::ON => loop {
            std::thread::park();
        },
        Command::Snapshots if !commonty_storage::protection::ON => {},
        Command::Custodian => {
            #[cfg(unix)] {commonty_storage::nofollow::require();retention_custodian::serve(&cfg)?;}
            #[cfg(not(unix))] return Err("receipt custodian requires Unix".into());
        },
        Command::Serve => {
            let socket = cfg.retention_socket.as_ref().ok_or("retention_socket is required")?;
            let mut disks = Vec::new();
            for (disk, path) in paths.iter().enumerate() {
                let store = if disk == 0 || path.is_dir() {
                    let store = DirStore::create_local(path)?.with_retention_policy(cfg.retention_time_policy.clone().unwrap_or_else(commonty_storage::time_evidence::Policy::public_default))?;
                    let store=match &cfg.retention_custodian_socket {Some(socket) if commonty_storage::protection::ON=>store.with_receipt_custodian(socket.clone()),_=>store};
                    let store=match (&cfg.users_owner,&cfg.users_names_key) {
                        _ if !commonty_storage::protection::ON=>store,
                        (Some(owner),Some(names_key))=>{
                            let decode=|v:&str|->Result<[u8;32],Box<dyn std::error::Error>>{Ok(hex::decode(v)?.try_into().map_err(|_|"invalid shared trust key")?)};
                            let trust=commonty_storage::shared_recovery::SharedTrust{owner:decode(owner)?,names_key:decode(names_key)?,box_key:store.authority_key()?};
                            store.with_shared_trust(trust)
                        },
                        (_,None)=>store,
                        _=>return Err("shared retention requires users_owner and users_names_key".into()),
                    };
                    Some(Arc::new(store))
                } else { None };
                let disk = store.map(|store| Arc::new(Disk::new(store, cfg.retention_reserve_bytes)));
                if let Some(disk) = &disk {
                    let disk = disk.clone();
                    let every = std::time::Duration::from_secs(cfg.retention_poll_every.max(1));
                    std::thread::spawn(move || cleanup(&disk, every));
                }
                disks.push(disk);
            }
            #[cfg(target_os = "linux")]
            if let (true, Some(log)) = (commonty_storage::protection::ON, cfg.users_log_in(&cfg.data.join(".retained-v1"))?) {
                let (disks, policy) = (disks.clone(), cfg.time_policy());
                commonty_storage_net::closed::watch(log, move |ended| {
                    for disk in disks.iter().flatten() {
                        if let Err(e) = commonty_storage_net::closed::erase_ended(&disk.store, ended, policy.clone(), Box::new(commonty_storage_net::closed::Roughtime)) { eprintln!("closed: {e}"); }
                    }
                });
            }
            #[cfg(unix)] retention_rpc::serve(socket, disks)?;
            #[cfg(not(unix))] { let _ = (socket, disks); return Err("retention daemon requires Unix".into()); }
        },
        Command::Snapshots => {
            #[cfg(unix)] {commonty_storage::nofollow::require();retention_snapshots::run(&cfg)?;}
            #[cfg(not(unix))] return Err("ZFS snapshots require Unix".into());
        },
        Command::Usage => {
            let mut usage = std::collections::BTreeMap::new();
            for disk in 0..paths.len() {
                usage.insert(disk, cfg.on_disk(disk as u64).store(true)?.retained_usage()?);
            }
            println!("{}", serde_json::to_string(&usage)?);
        },
    }
    Ok(())
}

/// One disk's cleanup, for as long as the daemon runs.
fn cleanup(disk: &Disk, every: std::time::Duration) {
    use commonty_storage::retention_queue::{Round, ROUND};
    let store = &disk.store;
    let shortly = std::time::Duration::from_millis(25);
    let mut cleaner = commonty_storage::retention_lifecycle::Cleaner::default();
    let mut served = disk.requests();
    loop {
        // Warm/reconcile accounting in bounded background slices;
        // a cold large disk must not monopolize an RPC worker.
        match store.retained_usage() {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => { std::thread::sleep(shortly); continue; }
            Err(error) => eprintln!("retention accounting unavailable: {error}"),
            Ok(_) => (),
        }
        // off: no pins to index and no task to come due, but a public copy's
        // purge a crash left is still finished
        if !commonty_storage::protection::ON {
            if let Err(error) = store.finish_purges() { eprintln!("a public copy's purge did not finish: {error}"); }
            std::thread::sleep(every);
            continue;
        }
        match store.reconcile_reference_index() {
            Ok(false) => { std::thread::sleep(shortly); continue; }
            Err(error) => eprintln!("reference index reconciliation held: {error}"),
            Ok(true) => (),
        }
        let started = std::time::Instant::now();
        // someone was served since the last item: let them go first
        let mut give_way = || {
            let now = disk.requests();
            if now != served { served = now; std::thread::sleep(shortly); }
        };
        let rest = match cleaner.round_now(store, &mut give_way) {
            // as long resting as working while more is due
            Ok(Round::More) => started.elapsed().min(ROUND.time),
            Ok(Round::Waiting) => shortly,
            Ok(Round::Idle) => {
                if let Err(error) = store.compact_reference_index() { eprintln!("reference index compaction held: {error}"); }
                every
            }
            Err(error) => {
                eprintln!("retention cleanup blocked: {error}");
                if error.kind() == std::io::ErrorKind::WouldBlock { shortly } else { every }
            }
        };
        std::thread::sleep(rest);
    }
}

fn main() -> std::process::ExitCode {
    match run(Cli::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => { eprintln!("commonty-retention: {e}"); std::process::ExitCode::FAILURE },
    }
}
