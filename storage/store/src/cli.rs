use crate::boxes::PieceStore;
use crate::client::{parse_version, show_version, Client};
use crate::keys::Keys;
use crate::Error;
use clap::{Parser, Subcommand};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

// A box that is not a directory, named by text the caller understands (a box
// on the network, say): its place and a way to reach it, or None when the
// text is not one of its names.
pub type Opener = dyn Fn(&str, &Keys) -> Option<Result<(u64, Arc<dyn PieceStore>), Error>>;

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

#[derive(Subcommand)]
enum Command {
    /// Set up this device: a new owner key, or an existing one from its recovery key
    Init {
        #[arg(long, default_value = "this device")]
        name: String,
        #[arg(long)]
        recover: Option<String>,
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
enum BoxCommand {
    Add {
        dir: PathBuf,
        #[arg(long)]
        region: String,
        #[arg(long)]
        home: String,
        /// disks of one box share a name; default: the directory
        #[arg(long)]
        name: Option<String>,
    },
}

fn default_dir() -> PathBuf {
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

pub fn run(cli: Cli, open: &Opener) -> Result<(), Error> {
    let dir = cli.dir.unwrap_or_else(default_dir);
    let out = io::stdout();
    let mut out = out.lock();
    let w = |o: &mut io::StdoutLock, s: String| -> Result<(), Error> {
        writeln!(o, "{s}")?;
        Ok(())
    };
    if let Command::Init { name, recover } = &cli.command {
        match recover {
            Some(key) => {
                Client::recover(&dir, name, key)?;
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
    let mut c = Client::open(&dir).map_err(|e| match e {
        Error::Io(ref io) if io.kind() == io::ErrorKind::NotFound => Error::Refused(format!(
            "{} is not set up: run `commonty-storage init` first",
            dir.display()
        )),
        e => e,
    })?;
    for b in c.cat.boxes.clone() {
        if let Some(Ok((place, store))) = open(&b.path, c.keys()) {
            if place == b.place {
                c.attach(place, &b.region, &b.home, &b.name, store);
            }
        }
    }
    match cli.command {
        Command::Init { .. } => {}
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
        Command::Get { path, out: file } => {
            let mut reader = c.reader(&path)?;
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
                match open(&spec, c.keys()) {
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
            let thinned = c.thin_history()?;
            let g = c.gc()?;
            w(
                &mut out,
                format!(
                    "thinned {thinned} version(s); {} bundle(s) newly unused, {} deleted, {} waiting for other devices to sync",
                    g.condemned, g.deleted, g.waiting_for_devices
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
            if let Some(sp) = s.worst {
                w(
                    &mut out,
                    format!(
                        "spread (weakest file): {} region(s), {} home(s), {} box(es), {} disk(s); survives losing {} region(s), {} home(s), {} box(es), {} disk(s)",
                        sp.regions, sp.homes, sp.boxes, sp.disks, sp.region_failures, sp.home_failures, sp.box_failures, sp.disk_failures
                    ),
                )?;
            }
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
pub fn main_with(open: &Opener) -> ExitCode {
    match run(Cli::parse(), open) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty-storage: {e}");
            ExitCode::FAILURE
        }
    }
}
