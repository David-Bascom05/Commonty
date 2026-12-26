//! The files of a store's folder, and what one says of the others. A copy of
//! the folder can lack any of them: that is reported, never read as a store
//! with nothing in it.
//!
//! `log` names this device's log, `journal-<log>` holds its batches, `pages`
//! the pages of its lists, `state` everything else the device alone knows,
//! `access` who may write, `view` a copy that is made again, `lock` nothing,
//! `synced` that no sync to the disk has failed since all were last written.
use crate::seal::Keys;
use crate::store::{journal_path, Error};
use commonty_records::codec::{Reader, Writer};
use commonty_records::{LogId, Seal};
use commonty_storage::kept;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const STATE: &str = "state";
/// set once the access links have been written
pub(crate) const LINKED: &str = "linked";

/// there while every sync of this folder's files has been answered with done
const SYNCED: &str = "synced";

/// A sync failed, or a name may not have reached the disk: the system can go on
/// giving back from memory what the disk never got, and call the next sync
/// done. All is written anew when the store is next opened
pub(crate) fn doubt(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(SYNCED));
}

/// `done`, and the folder in doubt where it failed. Not for want of space
/// before a file took its place: then what was there is as it was
pub(crate) fn sure<T>(dir: &Path, done: std::io::Result<T>) -> std::io::Result<T> {
    if done.as_ref().is_err_and(|e| e.kind() != std::io::ErrorKind::StorageFull) {
        doubt(dir);
    }
    done
}

/// Writes every file of the store anew where a sync has failed, each whole
/// beside the old one before it takes its place
pub(crate) fn write_anew(dir: &Path) -> Result<(), Error> {
    if dir.join(SYNCED).try_exists()? {
        return Ok(());
    }
    for name in names(dir)? {
        if ["log", STATE, "access", "pages"].contains(&name.as_str()) || name.strip_prefix("journal-").is_some_and(|hex| log_named(hex).is_some()) {
            let next = dir.join(format!("{name}.anew"));
            let mut new = std::fs::File::create(&next)?;
            #[cfg(unix)]
            new.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
            // through this program: a copy the system makes itself can share the
            // very blocks that are in doubt
            let mut old = std::fs::File::open(dir.join(&name))?;
            std::io::copy(&mut old as &mut dyn std::io::Read, &mut new)?;
            new.sync_all()?;
            drop(new);
            std::fs::rename(&next, dir.join(&name))?;
        }
    }
    crate::journal::sync_names(dir)?;
    std::fs::File::create(dir.join(SYNCED))?;
    Ok(())
}

/// What the device alone knows, in one file written whole: none of it can be
/// lacking without all of it being so
pub(crate) struct State {
    path: PathBuf,
    keys: Keys,
    held: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl State {
    pub(crate) fn load(dir: &Path, keys: &Keys) -> Result<State, Error> {
        let path = dir.join(STATE);
        let mut held = BTreeMap::new();
        if let Some(sealed) = kept::read(&path)? {
            // sealed under a key not held, or damaged: never taken for empty
            let plain = keys.open_local(&sealed).ok_or(Error::Keys)?;
            let mut r = Reader(&plain);
            while !r.done() {
                let (Some(name), Some(value)) = (r.bytes(), r.bytes()) else { return Err(Error::Keys) };
                held.insert(String::from_utf8_lossy(name).into_owned(), value.to_vec());
            }
        }
        Ok(State { path, keys: keys.clone(), held: Mutex::new(held) })
    }

    pub(crate) fn get(&self, name: &str) -> Vec<u8> {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned().unwrap_or_default()
    }

    /// Keeps `value` under `name` (nothing: forgets it), on disk on return
    pub(crate) fn put(&self, name: &str, value: &[u8]) -> Result<(), Error> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        match value.is_empty() {
            true => held.remove(name),
            false => held.insert(name.to_string(), value.to_vec()),
        };
        self.write(&held)
    }

    pub(crate) fn save(&self) -> Result<(), Error> {
        self.write(&self.held.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn write(&self, held: &BTreeMap<String, Vec<u8>>) -> Result<(), Error> {
        let mut w = Writer::default();
        for (name, value) in held {
            w.bytes(name.as_bytes());
            w.bytes(value);
        }
        let done = kept::write(&self.path, &self.keys.seal_local(&w.0));
        sure(self.path.parent().unwrap_or(Path::new("")), done)?;
        Ok(())
    }
}

/// The journals in `dir`, the longest last
pub(crate) fn journals(dir: &Path) -> Result<Vec<(u64, LogId)>, Error> {
    let mut found = Vec::new();
    for name in names(dir)? {
        let Some(hex) = name.strip_prefix("journal-") else { continue };
        if let Some(log) = log_named(hex) {
            found.push((std::fs::metadata(dir.join(&name))?.len(), log));
        }
    }
    found.sort_unstable();
    Ok(found)
}

fn log_named(hex: &str) -> Option<LogId> {
    let mut log = LogId::default();
    (hex.len() == 2 * log.len()).then_some(())?;
    for (byte, pair) in log.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(log)
}

fn names(dir: &Path) -> Result<Vec<String>, Error> {
    let listed = match std::fs::read_dir(dir) {
        Ok(listed) => listed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    listed.map(|f| Ok(f?.file_name().to_string_lossy().into_owned())).collect()
}

/// This device's log as `dir` names it
pub(crate) fn log_of(dir: &Path) -> Result<Option<LogId>, Error> {
    match kept::read(&dir.join("log"))? {
        Some(held) => held.try_into().map(Some).map_err(|_| Error::Missing("log")),
        None => Ok(None),
    }
}

/// The log of the store in `dir`; none where no store has been begun. An error
/// where a file the others speak of is not there
pub(crate) fn check(dir: &Path, keys: &Keys) -> Result<Option<LogId>, Error> {
    let state = State::load(dir, keys)?;
    let Some(log) = log_of(dir)? else {
        let begun = names(dir)?.iter().any(|n| n == "access" || n == "view" || n.starts_with("damaged-"))
            || journals(dir)?.iter().any(|j| j.0 > 0)
            || !state.held.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        return match begun {
            true => Err(Error::Missing("log")),
            false => Ok(None),
        };
    };
    let names = names(dir)?;
    let has = |name: &str| names.iter().any(|n| n == name);
    if !has(STATE) {
        return Err(Error::Missing("state"));
    }
    if !journal_path(dir, &log).try_exists()? {
        return Err(Error::Missing("journal"));
    }
    if !state.get(LINKED).is_empty() && !has("access") {
        return Err(Error::Missing("access"));
    }
    Ok(Some(log))
}
