//! What finished jobs leave in the box's work folder (docs/design/ci.md,
//! What a finished job leaves): the sealed source and the sealed results.
//! They go once the results are whole in the owner's storage, where the
//! owner's device takes them, or after 14 days; and the oldest first past a
//! count and a size. Never while the agent still uses the attempt, or it
//! runs or is about to. What is to be cleared is read from the box's own
//! records, and nothing is written before it is gone, so a full disk is
//! cleared too. The small records that keep an attempt from running twice
//! (`desired`, the journal) stay.
use crate::{adapter::{self, Config}, transport, Journal, State};
use commonty_control_worker::protocol::reference;
use rustix::fs::{self as rfs, AtFlags, Mode, OFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    os::fd::{AsFd, OwnedFd},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// How long what nobody took stays
pub const KEPT_SECONDS: u64 = 14 * 86_400;

/// The most finished jobs keep together
pub struct Most {
    pub jobs: usize,
    pub bytes: u64,
}

impl Most {
    /// On this box: 50 GiB, and no more than a twentieth of its disk
    pub fn here(config: &Config) -> Result<Most, String> {
        let s = rustix::fs::statvfs(&config.spool).map_err(|e| io::Error::from(e).to_string())?;
        Ok(Most { jobs: 500, bytes: (50 << 30).min(s.f_blocks * s.f_frsize / 20) })
    }
}

/// By attempt, as the box's agent knows them
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// their results are in the owner's storage, or they have none
    pub taken: BTreeSet<String>,
    /// the agent still asks for these, whatever else is said of them
    pub using: BTreeSet<String>,
}

/// How many jobs' files went and why, and the bytes it freed
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cleared {
    pub taken: u64,
    pub old: u64,
    pub room: u64,
    pub bytes: u64,
}

struct Job {
    id: String,
    record: PathBuf,
    /// what its input is named by, when it is sealed
    source: Option<String>,
    /// its own files and folders
    own: Vec<Place>,
    bytes: u64,
    at: u64,
    using: bool,
}

/// The CI account owns these folders and this runs as root: each is opened
/// once, not through a link, and all inside is reached from there, so what
/// that account puts in their place leads nowhere else
struct Folders([Option<OwnedFd>; 4]);
const SPOOL: usize = 0;
const INPUTS: usize = 1;
const OUTPUTS: usize = 2;
const INBOX: usize = 3;
/// A file or folder in one of them
type Place = (usize, String);

fn opened(at: impl AsFd, name: impl rustix::path::Arg) -> io::Result<Option<OwnedFd>> {
    let how = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    found(rfs::openat(at, name, how, Mode::empty()))
}

fn found<T>(r: rustix::io::Result<T>) -> io::Result<Option<T>> {
    match r {
        Err(rustix::io::Errno::NOENT) => Ok(None),
        r => Ok(Some(r?)),
    }
}

fn inside(fd: &OwnedFd) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for e in rfs::Dir::read_from(fd)? {
        let name = e?.file_name().to_string_lossy().into_owned();
        if name != "." && name != ".." {
            names.push(name);
        }
    }
    Ok(names)
}

fn stat(at: &OwnedFd, name: &str) -> io::Result<Option<rfs::Stat>> {
    found(rfs::statat(at, name, AtFlags::SYMLINK_NOFOLLOW))
}

fn is_folder(s: &rfs::Stat) -> bool {
    rfs::FileType::from_raw_mode(s.st_mode) == rfs::FileType::Directory
}

fn remove(at: &OwnedFd, name: &str, deep: u8) -> io::Result<()> {
    let Some(s) = stat(at, name)? else { return Ok(()) };
    let mut how = AtFlags::empty();
    if is_folder(&s) {
        if deep == 0 {
            return Err(io::Error::other("folders too deep"));
        }
        if let Some(fd) = opened(at, name)? {
            for name in inside(&fd)? {
                remove(&fd, &name, deep - 1)?;
            }
        }
        how = AtFlags::REMOVEDIR;
    }
    found(rfs::unlinkat(at, name, how)).map(|_| ())
}

impl Folders {
    fn open(config: &Config) -> io::Result<Folders> {
        let spool = opened(rfs::CWD, &config.spool)?;
        let of = |name: &str| spool.as_ref().map_or(Ok(None), |s| opened(s, name));
        Ok(Folders([of(".")?, of("inputs")?, of("outputs")?, opened(rfs::CWD, config.runtime.join("inbox"))?]))
    }
    /// What it takes on the disk, with the files right in it
    fn size(&self, (folder, name): &Place) -> io::Result<u64> {
        let Some(at) = &self.0[*folder] else { return Ok(0) };
        let Some(s) = stat(at, name)? else { return Ok(0) };
        let mut blocks = s.st_blocks as u64;
        if is_folder(&s) {
            if let Some(fd) = opened(at, name.as_str())? {
                for name in inside(&fd)? {
                    blocks += stat(&fd, &name)?.map_or(0, |s| s.st_blocks as u64);
                }
            }
        }
        Ok(blocks * 512)
    }
    fn clear(&self, (folder, name): &Place) -> io::Result<()> {
        self.0[*folder].as_ref().map_or(Ok(()), |at| remove(at, name, 8))
    }
}

fn changed(path: &Path) -> io::Result<u64> {
    let at = fs::symlink_metadata(path)?.modified()?;
    Ok(at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

fn job(config: &Config, folders: &Folders, id: &str, record: PathBuf, ask: &Ask, now: u64) -> Result<Job, String> {
    let r: transport::Record = adapter::read_json(&record)?;
    let said = |e: io::Error| e.to_string();
    let mut at = changed(&record).map_err(said)?;
    let journal = adapter::journal_path(config, &r.assignment);
    let state = match changed(&journal) {
        Ok(then) => {
            at = at.max(then);
            Some(adapter::read_json::<Journal>(&journal)?.state)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let cancelled = config.spool.join("desired").join(format!("{id}.cancelled")).exists();
    // its material may still come, or its unit start
    let begins = matches!(state, None | Some(State::Prepared)) && !cancelled && r.upload_until > now;
    let own = vec![
        (OUTPUTS, id.to_string()),
        (INPUTS, format!("{id}.bundle")),
        (INPUTS, format!("{id}.bundle.partial")),
        (INPUTS, format!("{id}.partial")),
        (SPOOL, format!("{id}.failing")),
        (INBOX, format!("{id}.json")),
    ];
    let source = Some(r.source).filter(|s| reference(s));
    let mut bytes = 0;
    for place in own.iter().cloned().chain(source.iter().map(|s| (INPUTS, s.clone()))) {
        bytes += folders.size(&place).map_err(said)?;
    }
    Ok(Job { id: id.into(), record, source, own, bytes, at, using: begins || ask.using.contains(id) })
}

/// Files of no attempt the box has a record of: one cut off while it was
/// made, or its record long gone
fn strays(folders: &Folders, known: &BTreeSet<String>, now: u64) -> io::Result<Vec<Place>> {
    let mut out = Vec::new();
    for folder in [INPUTS, OUTPUTS] {
        let Some(at) = &folders.0[folder] else { continue };
        for name in inside(at)? {
            // a date ahead of now keeps it
            let old = stat(at, &name)?.and_then(|s| u64::try_from(s.st_mtime).ok()).is_some_and(|at| at <= now && now - at >= KEPT_SECONDS);
            if old && !known.contains(name.split('.').next().unwrap_or_default()) {
                out.push((folder, name));
            }
        }
    }
    Ok(out)
}

/// Clears what may go now. One that cannot be read or removed stays, and the
/// others go
pub fn clear(config: &Config, ask: &Ask, most: &Most, now: u64) -> Result<Cleared, String> {
    let _activation = adapter::activation_lock(config)?;
    let mut done = Cleared::default();
    let records = match fs::read_dir(config.private_dir.join("transfers")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(done),
        records => records.map_err(|e| e.to_string())?,
    };
    let folders = Folders::open(config).map_err(|e| e.to_string())?;
    let (mut jobs, mut whole) = (Vec::new(), true);
    for e in records {
        let path = e.map_err(|e| e.to_string())?.path();
        let Some(id) = path.file_name().and_then(|n| n.to_str()?.strip_suffix(".json")).filter(|id| reference(id)).map(str::to_string) else { continue };
        match job(config, &folders, &id, path, ask, now) {
            Ok(j) => jobs.push(j),
            Err(e) => {
                whole = false;
                eprintln!("commonty-ci: a finished job's files stay: {e}");
            }
        }
    }
    jobs.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    // two attempts of one job have the same source
    let mut sources: BTreeMap<String, usize> = BTreeMap::new();
    for s in jobs.iter().filter_map(|j| j.source.clone()) {
        *sources.entry(s).or_default() += 1;
    }
    let mut known: BTreeSet<String> = jobs.iter().map(|j| j.id.clone()).chain(sources.keys().cloned()).collect();
    let (mut left, mut bytes) = (jobs.len(), jobs.iter().map(|j| j.bytes).sum::<u64>());
    for taken in [true, false] {
        for j in std::mem::take(&mut jobs) {
            let count = if taken {
                ask.taken.contains(&j.id).then_some(&mut done.taken)
            } else if j.at <= now && now - j.at >= KEPT_SECONDS {
                Some(&mut done.old)
            } else {
                (left > most.jobs || bytes > most.bytes).then_some(&mut done.room)
            };
            let Some(count) = count.filter(|_| !j.using) else {
                jobs.push(j);
                continue;
            };
            let removed = || -> Result<u64, String> {
                if !adapter::unit_inactive(config, &format!("commonty-ci-{}.service", j.id))? {
                    return Err("its unit still runs".into());
                }
                let mut freed = j.bytes;
                let mut places = j.own.clone();
                if let Some(s) = &j.source {
                    let file = (INPUTS, s.clone());
                    match sources.get(s) {
                        // a record that was not read may name it too: then it
                        // stays, and goes as a stray once all can be read
                        Some(1) if whole => places.push(file),
                        _ => freed = freed.saturating_sub(folders.size(&file).map_err(|e| e.to_string())?),
                    }
                }
                // its record last: until then it is looked at again
                places.iter().try_for_each(|p| folders.clear(p)).and_then(|()| fs::remove_file(&j.record)).map_err(|e| e.to_string())?;
                Ok(freed)
            }();
            match removed {
                Ok(freed) => {
                    *count += 1;
                    done.bytes += freed;
                    left -= 1;
                    bytes = bytes.saturating_sub(j.bytes);
                    if let Some(n) = j.source.as_ref().and_then(|s| sources.get_mut(s)) {
                        *n -= 1;
                    }
                }
                Err(e) => {
                    eprintln!("commonty-ci: a finished job's files stay: {e}");
                    jobs.push(j);
                }
            }
        }
    }
    // only while every record was read: one that was not may name them
    if whole {
        known.extend(ask.using.iter().cloned());
        for place in strays(&folders, &known, now).map_err(|e| e.to_string())? {
            let freed = folders.size(&place).unwrap_or(0);
            match folders.clear(&place) {
                Ok(()) => done.bytes += freed,
                Err(e) => eprintln!("commonty-ci: {}: {e}", place.1),
            }
        }
    }
    Ok(done)
}
