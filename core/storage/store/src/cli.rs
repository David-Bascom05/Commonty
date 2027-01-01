use crate::boxes::{DirStore, PieceStore};
use crate::catalog::BoxRec;
use crate::client::{
    finish_join_with, parse_version, request_join, show_version, Access, Client, Ranker,
};
use crate::keys::Keys;
use crate::Error;
use commonty_storage_core::place::Spread;
use std::time::Duration;
use clap::{Parser, Subcommand};
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

// A box that is not a directory, named by text the caller understands (a box
// on the network, say): its place and a way to reach it, or None when the
// text is not one of its names. "<name>#disk=<n>" is the same box's disk n. `adding` is the device's directory when the
// owner names the box: then the caller checks it is the box it says it is,
// and may keep what it took there.
pub type Opener =
    dyn Fn(&str, Access, Option<&Path>) -> Option<Result<(u64, Arc<dyn PieceStore>), Error>>;

// Where the boxes are, asked of the storage Worker (the network layer can):
// its signed statements and the owner's names for homes, checked by
// Client::take_where, or None when it did not answer.
// the storage Worker's account copy, for a client opened by the command
pub type AccountHook = dyn Fn(&Client) -> Option<Arc<dyn crate::client::AccountService>>;

// The regions the Worker signed, the owners' names for homes and the homes
// the boxes worked out (homes.rs), as the network layer heard them
pub type Located = (Vec<crate::locate::Seen>, Vec<crate::locate::Named>, std::collections::BTreeMap<[u8; 32], String>);
pub type Locator = dyn Fn(&Client) -> Option<Located>;

#[derive(Parser)]
#[command(
    name = "commonty-storage",
    about = "Commonty storage, for trying it out"
)]
pub struct Cli {
    // where this device keeps its key, catalog and cache
    #[arg(long, env = "COMMONTY_STORAGE_DIR")]
    dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

// A recovery key given as "-" (a line of stdin) or "@<file>" (a file only
// its owner can read), never on the command line itself
fn secret(arg: &str) -> Result<String, Error> {
    if arg == "-" {
        let mut line = String::new();
        use std::io::{BufRead, Read};
        std::io::stdin().lock().take(4096).read_line(&mut line)?;
        return Ok(line);
    }
    if let Some(path) = arg.strip_prefix('@') {
        // opened once, and the open file checked: no swap between check and read
        use std::io::Read;
        // non-blocking, so a pipe named there does not hang the open
        #[cfg(target_os = "linux")]
        let f = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().read(true).custom_flags(0o4000).open(path)?
        };
        #[cfg(not(target_os = "linux"))]
        let f = std::fs::File::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let m = f.metadata()?;
            if !m.is_file() {
                return Err(Error::Refused(format!("{path} is not a file")));
            }
            if m.permissions().mode() & 0o077 != 0 {
                return Err(Error::Refused(format!("{path} can be read by others: chmod 600 it")));
            }
            let me = std::fs::metadata("/proc/self").map(|p| p.uid()).ok();
            if me.is_some_and(|u| u != m.uid()) {
                return Err(Error::Refused(format!("{path} is not yours")));
            }
        }
        let mut text = String::new();
        f.take(4096).read_to_string(&mut text)?;
        return Ok(text);
    }
    Err(Error::Refused(
        "give a recovery key as - (stdin) or @<file> (a private file), never on the command line".into(),
    ))
}

#[derive(Subcommand)]
enum Command {
    /// Restore every retained plaintext version from surviving read-only disk copies
    EmergencyRecover {
        #[arg(long)]
        recovery: String,
        #[arg(long, required = true, num_args = 1..)]
        disks: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        /// Explicit locally trusted time policy; never read from a recovery disk
        #[arg(long)]
        time_policy: Option<PathBuf>,
    },
    /// Pin a box's actual physical home for protection (not a server location claim)
    ProtectHome { box_name: String, region: String, home: String },
    /// Verify and commit data, recovery metadata and keys under the home-loss policy
    Protect,
    /// Restore a rotating sample without writing plaintext to boxes or operators
    VerifyRecovery { #[arg(long, default_value_t = 16)] limit: usize },
    /// Inspect/export retained encrypted blobs on a local disk, without a device account
    Retained {
        box_dir: PathBuf,
        #[command(subcommand)]
        command: RetainedCommand,
    },
    /// Set up this device: a new owner key, or an existing one from its recovery key
    Init {
        #[arg(long, default_value = "this device")]
        name: String,
        /// the recovery key: "-" reads it from stdin, "@<file>" from a file
        /// only its owner can read; never the key itself (ps, /proc and
        /// shell history would show it)
        #[arg(long)]
        recover: Option<String>,
        /// the account's name (hex): needed with a recovery key that replaced
        /// an earlier one, which no longer names the account
        #[arg(long)]
        account: Option<String>,
    },
    /// Save a local file (or stdin with "-") under a path
    Put {
        file: PathBuf,
        path: Option<String>,
        /// keep it on this device only until the next sync or upload
        #[arg(long)]
        no_upload: bool,
    },
    /// Write a file's current version to a local file, or stdout
    Get {
        path: String,
        out: Option<PathBuf>,
        /// start this many bytes in
        #[arg(long, default_value_t = 0)]
        at: u64,
        /// at most this many bytes
        #[arg(long)]
        len: Option<u64>,
    },
    Ls,
    Rm {
        path: String,
    },
    History {
        path: String,
    },
    /// Make an old version current again (versions as `history` shows them)
    Restore {
        path: String,
        version: String,
    },
    /// Delete every version of a path for good; type the path twice
    Purge {
        path: String,
        confirm: String,
    },
    Boxes {
        #[command(subcommand)]
        command: Option<BoxCommand>,
    },
    /// The owner's devices: list, join a new one, approve it, retire or revoke one
    Devices {
        #[command(subcommand)]
        command: Option<DeviceCommand>,
    },
    /// The storage Worker's public key, hex (fleet.json's storageWorkerKey):
    /// only rebuilds it signed count as seen in this device's keep records
    Worker {
        key: String,
    },
    /// The owner's own home, named by one of its boxes: large files keep a
    /// data piece there when it has room (no box: forget it)
    OwnHome {
        #[arg(name = "box")]
        box_name: Option<String>,
    },
    /// Bytes per second repair may move (0: no limit)
    RepairRate {
        bytes_per_second: u64,
    },
    /// Set a folder's ratio: k data pieces and m spare pieces ("/" for everything)
    Ratio {
        folder: String,
        k: u64,
        m: u64,
    },
    /// Upload what is saved here and apply ratio changes
    Upload,
    /// Exchange catalogs with the owner's other devices, through the boxes
    Sync,
    /// Rebuild missing pieces; --assume-lost treats unreachable boxes as gone now
    Repair {
        #[arg(long)]
        assume_lost: bool,
    },
    /// Thin history by each folder's rules and clean up what nothing uses
    Clean,
    Status,
}

#[derive(Subcommand)]
enum DeviceCommand {
    /// On a new device: ask to join through one box; shows a code to approve
    Request {
        #[arg(long)]
        name: String,
        #[arg(long = "box")]
        box_dir: PathBuf,
        /// offline and tests only: with the Worker's key set, where the
        /// Worker sees the box counts, never this
        #[arg(long, default_value = crate::locate::UNKNOWN)]
        region: String,
        /// offline and tests only, as --region
        #[arg(long, default_value = crate::locate::UNKNOWN)]
        home: String,
    },
    /// On a device already set up: approve the code a new device shows
    Approve { code: String },
    /// On the new device, once approved: take the key and sync
    Finish,
    /// A device gone for good: cleanup stops waiting for it
    Retire { name: String },
    /// A lost or stolen device, cut off: boxes refuse it, and new writes use
    /// keys it never had; nothing stored is re-encrypted
    Revoke { name: String },
    /// After a revoked device got onto a box that missed the revoke: take the
    /// account back on every box with the recovery key
    RecoverAccount {
        /// "-" (the default) reads it from stdin, "@<file>" from a private file
        #[arg(long, default_value = "-")]
        recovery: String,
        /// do it: without this, only show which devices would stay
        #[arg(long)]
        yes: bool,
    },
    /// Replace the recovery key at the boxes only: the current one (or "-"
    /// to read it from stdin) signs a hand-over to a new one, printed once;
    /// from then on the old one opens nothing new there. A member of a fleet
    /// replaces it in the app, which tells the users service first
    ReplaceRecovery {
        /// "-" (the default) reads it from stdin, "@<file>" from a private file
        #[arg(long, default_value = "-")]
        recovery: String,
        /// leave re-sealing to the next sync
        #[arg(long)]
        later: bool,
        /// the boxes only, the users service left as it is: the app's Finish
        /// takes it there (both keys)
        #[arg(long)]
        boxes_only: bool,
        /// hand over to a recovery key made with `new-recovery` rather than a
        /// new one, so the users service can take it first: "-" reads it from
        /// stdin (the line after the current key's), "@<file>" from a
        /// private file
        #[arg(long)]
        to: Option<String>,
    },
    /// A new recovery key, printed, and nothing else done
    NewRecovery,
    /// The root seed of a recovery key ("-" reads it from stdin): a secret as
    /// the key itself, for test fleets that sign as the root elsewhere
    RootSeed {
        /// "-" (the default) reads it from stdin, "@<file>" from a private file
        #[arg(long, default_value = "-")]
        recovery: String,
    },
}

#[derive(Subcommand)]
enum RetainedCommand {
    /// List original storage names, content digests and sizes as JSON
    List,
    /// Export one raw blob to a new file outside the source (not a plaintext file restore)
    Export { name: String, digest: String, out: PathBuf },
}

#[derive(Subcommand)]
enum BoxCommand {
    Add {
        dir: PathBuf,
        /// offline and tests only: with the Worker's key set, where the
        /// Worker sees the box counts, never this
        #[arg(long, default_value = crate::locate::UNKNOWN)]
        region: String,
        /// offline and tests only, as --region
        #[arg(long, default_value = crate::locate::UNKNOWN)]
        home: String,
        /// disks of one box share a name; default: the directory
        #[arg(long)]
        name: Option<String>,
    },
}

pub fn default_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/commonty-storage")
}

fn size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n;
    let mut u = 0;
    while v >= 10_000 && u < UNITS.len() - 1 {
        v /= 1000;
        u += 1;
    }
    format!("{v} {}", UNITS[u])
}

// The box a joining device asks through, before it has the owner's key: one
// the opener knows (reached with a key of the device's own, kept until it
// has joined), or a directory.
fn join_box(
    dir: &Path,
    spec: &str,
    open: &Opener,
) -> Result<(u64, Arc<dyn PieceStore>, String), Error> {
    let seed: [u8; 32] = match std::fs::read(dir.join("join-key")) {
        Ok(b) => b.try_into().map_err(|_| Error::Corrupt("join key"))?,
        Err(_) => {
            let seed = crate::crypto::random_bytes::<32>()?;
            std::fs::create_dir_all(dir)?;
            crate::boxes::atomic_write(dir, "join-key", &seed, None)?;
            seed
        }
    };
    let access = Access {
        signer: Arc::new(ed25519_dalek::SigningKey::from_bytes(&seed)),
        owner: None,
        account: None,
    };
    if let Some(found) = open(spec, access, Some(dir)) {
        let (place, store) = found?;
        return Ok((place, store, spec.to_string()));
    }
    let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(Path::new(spec))?);
    let path = std::fs::canonicalize(spec)?.to_string_lossy().into_owned();
    let place = u64::from_le_bytes(
        blake3::hash(path.as_bytes()).as_bytes()[..8]
            .try_into()
            .unwrap_or_default(),
    );
    Ok((place, store, path))
}

// what may be lost is said only when every box told all it holds. `silent`,
// `unfinished`: the names of those that did not
fn spread_line(sp: &Spread, silent: &[String], unfinished: &[String]) -> String {
    let at = format!("{} region(s), {} home(s), {} box(es), {} disk(s)", sp.regions, sp.homes, sp.boxes, sp.disks);
    if !silent.is_empty() {
        return format!("spread (weakest file), by this device's own list: {at}; NOT CONFIRMED: {} does not answer", silent.join(", "));
    }
    if !unfinished.is_empty() {
        return format!("spread (weakest file), by this device's own list: {at}; not confirmed (too much to ask in 10 seconds)");
    }
    format!(
        "spread (weakest file): {at}; survives losing {} region(s), {} home(s), {} box(es), {} disk(s)",
        sp.region_failures, sp.home_failures, sp.box_failures, sp.disk_failures
    )
}

// The device's client, with every box in its catalog the opener reaches
pub fn open_connected(dir: &Path, open: &Opener) -> Result<Client, Error> {
    let mut c = Client::open(dir).map_err(|e| match e {
        Error::Io(ref io) if io.kind() == io::ErrorKind::NotFound => Error::Refused(format!(
            "{} is not set up: run `commonty-storage init` first",
            dir.display()
        )),
        e => e,
    })?;
    for b in c.cat.boxes.clone() {
        if let Some(Ok((place, store))) = open(&b.path, c.access(), None) {
            if place == b.place {
                // its other disks, each a place, asked the same way
                let disks = store.disks().unwrap_or_default();
                c.attach(place, &b.region, &b.home, &b.name, store);
                for (d, ..) in disks {
                    if let Some(Ok((_, s))) = open(&format!("{}#disk={d}", b.path), c.access(), None) {
                        c.attach_disk(place, d, s);
                    }
                }
            }
        }
    }
    Ok(c)
}

pub fn run(
    cli: Cli,
    open: &Opener,
    ranker: Option<Arc<dyn Ranker>>,
    locator: Option<&Locator>,
    account: Option<&AccountHook>,
) -> Result<(), Error> {
    let dir = cli.dir.unwrap_or_else(default_dir);
    let out = io::stdout();
    let mut out = out.lock();
    let w = |o: &mut io::StdoutLock, s: String| -> Result<(), Error> {
        writeln!(o, "{s}")?;
        Ok(())
    };
    if let Command::Retained { box_dir, command } = &cli.command {
        let store = DirStore::reading(box_dir)?;
        match command {
            RetainedCommand::List => {
                let records = store.retained_versions()?;
                w(&mut out, serde_json::to_string(&records).map_err(|e| Error::Refused(e.to_string()))?)?;
            }
            RetainedCommand::Export { name, digest, out } => store.export_retained(name, digest, out)?,
        }
        return Ok(());
    }
    if let Command::EmergencyRecover { recovery, disks, out: destination, time_policy } = &cli.command {
        let keys=Keys::from_recovery(&secret(recovery)?)?;
        let policy=match time_policy {
            Some(path)=>serde_json::from_slice::<crate::time_evidence::Policy>(&std::fs::read(path)?).map_err(|_|Error::Corrupt("trusted recovery time policy"))?,
            None=>crate::time_evidence::Policy::public_default(),
        };
        let n=crate::recovery::export_with_policy(disks,&keys,destination,&policy)?;
        w(&mut out,format!("restored {n} retained versions"))?;
        return Ok(());
    }
    if let Command::Devices {
        command:
            Some(DeviceCommand::Request {
                name,
                box_dir,
                region,
                home,
            }),
    } = &cli.command
    {
        let (place, store, path) = join_box(&dir, &box_dir.to_string_lossy(), open)?;
        let rec = BoxRec {
            place,
            path: path.clone(),
            region: region.clone(),
            home: home.clone(),
            name: path,
        };
        let code = request_join(&dir, name, store, &rec)?;
        w(&mut out, format!("Asked to join. On a device already set up, run:\n  commonty-storage devices approve {code}"))?;
        w(
            &mut out,
            "then here: commonty-storage devices finish".into(),
        )?;
        return Ok(());
    }
    if let Command::Devices {
        command: Some(DeviceCommand::Finish),
    } = &cli.command
    {
        let state = std::fs::read(dir.join("joining")).map_err(|_| {
            Error::Refused("no join request here: run `devices request` first".into())
        })?;
        let mut r = crate::codec::Reader::new(&state);
        r.u64()?;
        r.string()?;
        r.u64()?;
        let box_dir = r.string()?;
        let (_, store, _) = join_box(&dir, &box_dir, open)?;
        let reopen = |access: Access| {
            open(&box_dir, access, None)
                .and_then(Result::ok)
                .map(|(_, s)| s)
        };
        let (_, fingerprint) = finish_join_with(&dir, store, &reopen)?;
        let _ = std::fs::remove_file(dir.join("join-key"));
        w(&mut out, format!("Joined. Owner fingerprint {fingerprint}: it must match the one the approving device showed."))?;
        return Ok(());
    }
    if let Command::Init {
        name,
        recover,
        account,
    } = &cli.command
    {
        match recover {
            Some(arg) => {
                let key = &secret(arg)?;
                match account {
                    Some(a) => {
                        let owner = crate::stripe::unhex(a.trim())
                            .ok_or(Error::Refused("--account takes 64 hex digits".into()))?;
                        Client::recover_account(&dir, name, key, owner)?;
                    }
                    None => {
                        Client::recover(&dir, name, key)?;
                    }
                }
                w(
                    &mut out,
                    format!(
                        "Set up {} from the recovery key. Add the boxes, then sync.",
                        dir.display()
                    ),
                )?;
            }
            None => {
                let (_, key) = Client::init(&dir, name)?;
                w(&mut out, format!("Set up {}.", dir.display()))?;
                w(&mut out, "Recovery key (keep it somewhere safe; without it and this device the files are gone):".into())?;
                w(&mut out, format!("  {key}"))?;
            }
        }
        return Ok(());
    }
    let mut c = open_connected(&dir, open)?;
    if let Some(r) = ranker {
        c.ranker = r;
    }
    if let Some(hook) = account {
        c.account_service = hook(&c);
    }
    // where the boxes are, as the Worker last signed it: kept when it does not answer
    if let Some(locate) = locator.filter(|_| c.worker_key.is_some()) {
        if let Some((seen, named, homes)) = locate(&c) {
            c.take_where(seen, named)?;
            if !homes.is_empty() {
                c.set_observed_homes(homes)?;
            }
        }
    }
    match cli.command {
        Command::Init { .. } | Command::Retained { .. } | Command::EmergencyRecover { .. } => {}
        Command::ProtectHome { box_name, region, home } => c.pin_recovery_home(&box_name,&region,&home)?,
        Command::Protect => {
            let status=c.commit_recovery()?;
            w(&mut out,serde_json::to_string(&status).map_err(|_|Error::Corrupt("protection status"))?)?;
        },
        Command::VerifyRecovery { limit } => {
            let status=c.verify_recovery_sample(limit)?;
            w(&mut out,serde_json::to_string(&status).map_err(|_|Error::Corrupt("verification status"))?)?;
        },
        Command::Put {
            file,
            path,
            no_upload,
        } => {
            let path = match path {
                Some(p) => p,
                None => file
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .ok_or_else(|| Error::Refused("give a path to save under".into()))?,
            };
            let v = if file == Path::new("-") {
                c.put_reader(&path, io::stdin().lock())?
            } else {
                c.put_reader(&path, File::open(&file)?)?
            };
            w(
                &mut out,
                format!("saved {path} as version {}", show_version(&v)),
            )?;
            if !no_upload {
                let r = c.flush()?;
                for warning in r.warnings.iter().collect::<std::collections::BTreeSet<_>>() {
                    w(&mut out, format!("warning: {warning}"))?;
                }
            }
        }
        Command::Get {
            path,
            out: file,
            at,
            len,
        } => {
            let mut reader = c.reader(&path)?;
            if at > 0 {
                reader.seek(SeekFrom::Start(at))?;
            }
            let mut reader = reader.take(len.unwrap_or(u64::MAX));
            match file {
                Some(f) if f != Path::new("-") => {
                    io::copy(&mut reader, &mut BufWriter::new(File::create(f)?))?;
                }
                _ => {
                    io::copy(&mut reader, &mut out)?;
                }
            }
        }
        Command::Ls => {
            for l in c.list() {
                w(&mut out, format!("{:>10}  {}", size(l.size), l.name))?;
            }
        }
        Command::Rm { path } => c.delete(&path)?,
        Command::History { path } => {
            for h in c.history(&path)? {
                w(
                    &mut out,
                    format!(
                        "{:<20} {:>12} {:>10}  {}{}",
                        show_version(&h.version),
                        h.time,
                        size(h.size),
                        h.device,
                        if h.deleted { "  (deleted)" } else { "" }
                    ),
                )?;
            }
        }
        Command::Restore { path, version } => {
            let v = parse_version(&version)
                .ok_or_else(|| Error::Refused(format!("not a version: {version}")))?;
            let new = c.restore(&path, v)?;
            w(
                &mut out,
                format!("restored {path} as version {}", show_version(&new)),
            )?;
        }
        Command::Purge { path, confirm } => {
            let n = c.purge(&path, &confirm)?;
            w(
                &mut out,
                format!("forgot {n} version(s) of {path}; `clean` frees the space"),
            )?;
        }
        Command::Boxes { command } => match command {
            Some(BoxCommand::Add {
                dir: bdir,
                region,
                home,
                name,
            }) => {
                let name = name.unwrap_or_else(|| bdir.to_string_lossy().into_owned());
                let spec = bdir.to_string_lossy().into_owned();
                match open(&spec, c.access(), Some(&dir)) {
                    Some(found) => {
                        let (place, store) = found?;
                        c.attach(place, &region, &home, &name, store);
                        if let Some(rec) = c.cat.boxes.iter_mut().find(|b| b.place == place) {
                            rec.path = spec;
                        }
                        c.save()?;
                    }
                    None => {
                        c.add_box(&bdir, &region, &home, &name)?;
                    }
                }
                w(
                    &mut out,
                    format!("added {} ({region} / {home} / {name})", bdir.display()),
                )?;
            }
            None => {
                for b in c.status().boxes {
                    w(
                        &mut out,
                        format!(
                            "{}  {} / {} / {}  {}",
                            b.rec.path,
                            b.rec.region,
                            b.rec.home,
                            b.rec.name,
                            if b.up {
                                format!("{} free", size(b.free))
                            } else {
                                "UNREACHABLE".into()
                            }
                        ),
                    )?;
                }
            }
        },
        Command::Devices { command } => match command {
            Some(DeviceCommand::Approve { code }) => {
                let (name, fingerprint) = c.approve(&code)?;
                w(&mut out, format!("Approved {name}. Owner fingerprint {fingerprint}: check the new device shows the same."))?;
            }
            Some(DeviceCommand::Retire { name }) => {
                let d = c.retire(&name)?;
                w(&mut out, format!("Retired {name} ({d:x}): cleanup no longer waits for it; anything it never synced is lost."))?;
            }
            Some(DeviceCommand::Revoke { name }) => {
                let r = c.revoke(&name)?;
                w(&mut out, format!("Revoked {name} ({:x}): boxes refuse it; new writes use key generation {}; {} record(s) signed again; nothing re-encrypted.", r.device, r.gen, r.resigned))?;
                if !r.pending.is_empty() {
                    w(&mut out, format!("warning: {} box(es) have not taken the revoke yet and still take {name}; every sync tries again (see status)", r.pending.len()))?;
                }
            }
            Some(DeviceCommand::RecoverAccount { recovery, yes }) => {
                let keys = Keys::from_recovery(&secret(&recovery)?)?;
                let plan = c.plan_take_back()?;
                let names = |ms: &[crate::account::Member]| {
                    ms.iter()
                        .map(|m| format!("{} ({:x})", m.name, m.id))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                w(
                    &mut out,
                    format!("{} box(es) hold a branch of their own.", plan.forks),
                )?;
                if plan.forks > 0 {
                    w(&mut out, format!("Devices kept: {}", names(&plan.keep)))?;
                    w(
                        &mut out,
                        format!("Devices removed: {}", names(&plan.removed)),
                    )?;
                }
                if plan.forks > 0 && !yes {
                    w(
                        &mut out,
                        "Nothing done: check the devices above, then run again with --yes.".into(),
                    )?;
                    return Ok(());
                }
                let t = c.take_back(&keys, &plan)?;
                if t.forks == 0 {
                    w(
                        &mut out,
                        "No box holds a branch of its own: nothing to take back.".into(),
                    )?;
                } else {
                    w(&mut out, format!("Took the account back from {} box(es) holding a branch; revoked {} device(s) that signed one.", t.forks, t.removed.len()))?;
                }
                if !t.pending.is_empty() {
                    w(&mut out, format!("warning: {} box(es) have not taken it yet; every sync tries again (see status)", t.pending.len()))?;
                }
            }
            Some(DeviceCommand::NewRecovery) => {
                w(&mut out, Keys::generate()?.recovery_key())?;
            }
            Some(DeviceCommand::RootSeed { recovery }) => {
                let text = secret(&recovery)?;
                let keys = Keys::from_recovery(&text)?;
                w(&mut out, crate::stripe::hex(&keys.signer().to_bytes()))?;
            }
            Some(DeviceCommand::ReplaceRecovery { recovery, later, boxes_only, to }) => {
                if !boxes_only {
                    return Err(Error::Refused(
                        "this replaces the key at the boxes only; replace it in the app (Settings, Recovery key), which tells the users service first, or pass --boxes-only".into(),
                    ));
                }
                let text = secret(&recovery)?;
                let old = Keys::from_recovery(&text)?;
                let new = match &to {
                    Some(t) => Keys::from_recovery(&secret(t)?)?,
                    None => Keys::generate()?,
                };
                // shown before anything changes: whatever stops the hand-over
                // half way, the key the boxes may hold is on screen
                w(
                    &mut out,
                    "New recovery key (keep it somewhere safe; once the boxes take it the old one stops working):"
                        .into(),
                )?;
                w(&mut out, format!("  {}", new.recovery_key()))?;
                w(
                    &mut out,
                    format!(
                        "Account {} (give it with --account when setting up from this key).",
                        crate::stripe::hex(&c.owner())
                    ),
                )?;
                out.flush()?;
                let r = match c.hand_over(&old, &new, later) {
                    Ok(r) => r,
                    Err(e) if c.account().root() == new.owner() => {
                        w(&mut out, format!("The boxes hold the new key; finishing failed ({e}): the next sync finishes it."))?;
                        return Ok(());
                    }
                    Err(e) => {
                        w(&mut out, "Nothing changed: discard the key above; the old one still works.".into())?;
                        return Err(e);
                    }
                };
                if !r.dropped.is_empty() {
                    w(&mut out, format!("Left out of the new key: {} (listed by a recovery key alone); approve them again from this device.", r.dropped.join(", ")))?;
                }
                if r.later {
                    w(
                        &mut out,
                        format!(
                            "Key generation {}; re-sealing runs at the next sync.",
                            r.gen
                        ),
                    )?;
                } else {
                    w(&mut out, format!("Key generation {}; {} record(s) signed again; nothing re-encrypted.", r.gen, r.resigned))?;
                }
                if !r.pending.is_empty() {
                    w(&mut out, format!("warning: {} box(es) have not taken the new key yet and still take the old one; every sync tries again (see status)", r.pending.len()))?;
                }
            }
            Some(DeviceCommand::Request { .. }) | Some(DeviceCommand::Finish) => {}
            None => {
                for (d, name, retired, me) in c.devices() {
                    let tag = if me {
                        "  (this device)"
                    } else if retired {
                        "  (retired)"
                    } else {
                        ""
                    };
                    w(&mut out, format!("{d:016x}  {name}{tag}"))?;
                }
            }
        },
        Command::Worker { key } => {
            let k = crate::stripe::unhex(&key.to_ascii_lowercase())
                .ok_or_else(|| Error::Refused("the Worker's key is 64 hex digits".into()))?;
            c.set_worker_key(k)?;
            w(
                &mut out,
                "rebuilds count when the Worker signed them".to_string(),
            )?;
        }
        Command::OwnHome { box_name } => {
            c.set_own_home(box_name.as_deref())?;
            w(
                &mut out,
                match &box_name {
                    Some(b) => {
                        format!("large files keep a data piece in {b}'s home when it has room")
                    }
                    None => "no home of the owner's: pieces go by spread alone".to_string(),
                },
            )?;
        }
        Command::RepairRate { bytes_per_second } => {
            c.set_repair_rate(bytes_per_second)?;
            w(
                &mut out,
                format!("repair may move {bytes_per_second} bytes a second (0: no limit)"),
            )?;
        }
        Command::Ratio { folder, k, m } => {
            c.set_ratio(&folder, k, m)?;
            let r = c.flush()?;
            w(
                &mut out,
                format!(
                    "{folder} is now {k}+{m}; {} bundle(s) re-encoded",
                    r.migrated
                ),
            )?;
            let wait = c.old_pieces_wait_for();
            if !wait.is_empty() {
                w(&mut out, format!(
                    "The old pieces stay on the boxes until each of these devices has synced, or is retired: {}",
                    wait.join(", ")
                ))?;
            }
        }
        Command::Upload => {
            let r = c.flush()?;
            w(
                &mut out,
                format!(
                    "uploaded {} bundle(s), re-encoded {}",
                    r.uploaded, r.migrated
                ),
            )?;
            for warning in r.warnings.iter().collect::<std::collections::BTreeSet<_>>() {
                w(&mut out, format!("warning: {warning}"))?;
            }
        }
        Command::Sync => {
            let r = c.sync()?;
            w(
                &mut out,
                format!(
                    "merged {} other device(s); published to {} box(es)",
                    r.devices, r.published
                ),
            )?;
            if let Some(e) = r.flush {
                w(&mut out, format!("warning: upload failed: {e}"))?;
            }
        }
        Command::Repair { assume_lost } => {
            let r = c.repair(assume_lost)?;
            w(
                &mut out,
                format!(
                    "checked {} stripe record(s): rebuilt {}, removed {} duplicate(s), {} bad piece(s); {} waiting, {} stuck, {} without room",
                    r.stripes, r.rebuilt, r.removed, r.bad_pieces, r.waiting, r.stuck, r.no_room
                ),
            )?;
        }
        Command::Clean => {
            let heard = c.sync()?.whole;
            let thinned = c.thin_history(heard)?;
            let g = c.gc()?;
            w(
                &mut out,
                format!(
                    "thinned {thinned} version(s); repacked {} bundle(s); {} bundle(s) newly unused, {} deleted, {} waiting for other devices to sync; {} stray piece(s) removed",
                    g.repacked, g.condemned, g.deleted, g.waiting_for_devices, g.strays
                ),
            )?;
        }
        Command::Status => {
            let s = c.status();
            w(
                &mut out,
                format!(
                    "{} file(s), {} bundle(s) stored, {} waiting to upload",
                    s.files, s.stored_bundles, s.pending_bundles
                ),
            )?;
            for b in &s.boxes {
                w(
                    &mut out,
                    format!(
                        "  box {} ({} / {}): {}",
                        b.rec.name,
                        b.rec.region,
                        b.rec.home,
                        if b.up {
                            format!("up, {} free", size(b.free))
                        } else {
                            "UNREACHABLE".into()
                        }
                    ),
                )?;
            }
            // where the boxes hold the pieces now, and never better than what
            // is known of the boxes' homes
            let held = c.spread_held(Duration::from_secs(10));
            if let Some((sp, untold)) = held.map(|(h, untold)| (s.worst.map_or(h, |w| Spread { home_failures: h.home_failures.min(w.home_failures), ..h }), untold)) {
                w(&mut out, spread_line(&sp, &c.boxes_of(&untold.silent), &c.boxes_of(&untold.unfinished)))?;
            }
            w(
                &mut out,
                format!(
                    "history: {} old version(s) use {} beyond the {} the current files use",
                    s.history.old_versions,
                    size(s.history.history_bytes),
                    size(s.history.current_bytes)
                ),
            )?;
            for r in &s.ratios {
                let eff: Vec<String> = r
                    .effective
                    .iter()
                    .map(|((k, m), n)| format!("{k}+{m} ({n} bundle(s))"))
                    .collect();
                w(
                    &mut out,
                    format!(
                        "ratio {}: target {}+{}, stored at {}",
                        r.folders.join(", "),
                        r.target.0,
                        r.target.1,
                        eff.join(", ")
                    ),
                )?;
            }
            for warning in &s.warnings {
                w(&mut out, format!("WARNING: {warning}"))?;
            }
        }
    }
    out.flush()?;
    Ok(())
}

// the whole program, for a binary that knows which other boxes there are
pub fn main_with(
    open: &Opener,
    ranker: Option<Arc<dyn Ranker>>,
    locator: Option<&Locator>,
    account: Option<&AccountHook>,
) -> ExitCode {
    match run(Cli::parse(), open, ranker, locator, account) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty-storage: {e}");
            ExitCode::FAILURE
        }
    }
}
