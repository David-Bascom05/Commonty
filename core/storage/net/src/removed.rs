//! Members an admin removed (docs/design/storage.md, Removing a member). A
//! box reads the users Worker's whole log and checks it as every client does
//! (commonty-accounts-worker's `check_log`: the chain, every signature, every
//! rule), and takes as removed the storage owner key (root) of each account
//! the log says an admin removed, never the Worker's word. From then on it
//! serves that owner nothing; after the grace period, counted on its own
//! clock from when it first saw the removal, it erases the owner's space.
//! What it has seen is kept on disk and only grows: the log never takes a
//! removal back, and a log that drops one fails its check.
use crate::wire::{hex, unhex32, Key};
use commonty_accounts_worker::removed::removed_roots;
use commonty_accounts_worker::service::{check_log, PAGE};
use commonty_accounts_worker::wire::Record;
use commonty_storage::boxes::owner_prefix;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

// a removed member's pieces stay this long before they go: as long as a
// closed account's (docs/design/accounts.md, Closing an account)
pub const GRACE: u64 = 30 * 24 * 60 * 60;
pub const FILE: &str = "removed.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    // when this box first saw the removal, on its own clock
    pub at: u64,
    // its space here is gone
    #[serde(default)]
    pub erased: bool,
}

// The owners this box has seen removed, kept in the piece store's root
// (never served: no request reaches outside an owner's space but joins).
pub struct Removed {
    path: Option<PathBuf>,
    pub grace: u64,
    seen: RwLock<BTreeMap<Key, Seen>>,
}

impl Removed {
    // nobody removed, kept nowhere: a box with no users service
    pub fn none() -> Removed {
        Removed {
            path: None,
            grace: GRACE,
            seen: RwLock::new(BTreeMap::new()),
        }
    }

    pub fn load(data: &Path, grace: u64) -> io::Result<Removed> {
        let path = data.join(FILE);
        let seen = match fs::read(&path) {
            Ok(b) => {
                let m: BTreeMap<String, Seen> = serde_json::from_slice(&b)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?;
                m.into_iter()
                    .map(|(k, v)| {
                        unhex32(&k)
                            .map(|k| (k, v))
                            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not an owner key"))
                    })
                    .collect::<io::Result<_>>()?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        Ok(Removed {
            path: Some(path),
            grace,
            seen: RwLock::new(seen),
        })
    }

    pub fn has(&self, owner: &Key) -> bool {
        self.seen.read().unwrap_or_else(|e| e.into_inner()).contains_key(owner)
    }

    pub fn all(&self) -> BTreeMap<Key, Seen> {
        self.seen.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn save(&self, seen: &BTreeMap<Key, Seen>) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let m: BTreeMap<String, Seen> = seen.iter().map(|(k, v)| (hex(k), *v)).collect();
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec(&m).map_err(io::Error::other)?)?;
        fs::File::open(&tmp)?.sync_all()?;
        fs::rename(&tmp, path)
    }

    // the roots the checked log names, those this box serves: the new ones
    // are noted at `now`, never forgotten
    pub fn note(&self, roots: &[Key], served: &[Key], now: u64) -> io::Result<Vec<Key>> {
        let mut seen = self.seen.write().unwrap_or_else(|e| e.into_inner());
        let new: Vec<Key> = roots
            .iter()
            .filter(|r| served.contains(r) && !seen.contains_key(*r))
            .copied()
            .collect();
        if new.is_empty() {
            return Ok(new);
        }
        let mut next = seen.clone();
        for r in &new {
            next.insert(*r, Seen { at: now, erased: false });
        }
        self.save(&next)?;
        *seen = next;
        Ok(new)
    }

    // the removed owners whose grace has passed and whose space is still here
    pub fn due(&self, now: u64) -> Vec<Key> {
        self.seen
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, s)| !s.erased && now >= s.at.saturating_add(self.grace))
            .map(|(k, _)| *k)
            .collect()
    }

    // Erases a removed owner's space in the store at `data`, once its grace
    // has passed: every piece, record and account of that owner, and what
    // other boxes sent for it that waits for a record. Nothing of another
    // owner is touched. Returns the bytes freed.
    pub fn erase(&self, data: &Path, owner: &Key, now: u64) -> io::Result<u64> {
        let s = self.seen.read().unwrap_or_else(|e| e.into_inner()).get(owner).copied();
        match s {
            Some(s) if !s.erased && now >= s.at.saturating_add(self.grace) => {}
            _ => return Ok(0),
        }
        let space = data.join(owner_prefix(owner));
        let mut freed = size_of(&space);
        match fs::remove_dir_all(&space) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        // pieces sent ahead of their record, filed as incoming/o_<owner>_...
        let staged = owner_prefix(owner).replace('/', "_");
        for e in fs::read_dir(data.join("incoming")).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(&staged) {
                freed += e.metadata().map(|m| m.len()).unwrap_or(0);
                let _ = fs::remove_file(e.path());
            }
        }
        let mut seen = self.seen.write().unwrap_or_else(|e| e.into_inner());
        let mut next = seen.clone();
        if let Some(s) = next.get_mut(owner) {
            s.erased = true;
        }
        self.save(&next)?;
        *seen = next;
        Ok(freed)
    }
}

fn size_of(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| size_of(&e.path()))
        .sum()
}

// The users Worker's log, as a box reads it: fetched from where the last
// fetch ended, checked whole against the fleet's key and admin keys
// (fleet.json's usersOwner and adminKeys), never taken on the Worker's word.
pub struct UsersLog {
    base: String,
    owner: Key,
    admins: Vec<String>,
    known: Mutex<Vec<Record>>,
    agent: ureq::Agent,
}

impl UsersLog {
    pub fn new(base: &str, owner: Key, admins: Vec<String>) -> UsersLog {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        UsersLog {
            base: base.trim_end_matches('/').to_string(),
            owner,
            admins,
            known: Mutex::new(Vec::new()),
            agent,
        }
    }

    fn page(&self, from: usize) -> Result<(Vec<Record>, u64), String> {
        let url = format!("{}/v1/log?from={from}&limit={PAGE}", self.base);
        let mut r = self.agent.get(&url).call().map_err(|e| format!("the users service: {e}"))?;
        let status = r.status().as_u16();
        let body = r
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_vec()
            .map_err(|e| format!("the users service's log: {e}"))?;
        if status != 200 {
            return Err(format!("the users service answered {status}"));
        }
        let v: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| "the users service's log is not JSON")?;
        let page: Vec<Record> =
            serde_json::from_value(v["entries"].clone()).map_err(|_| "the users service's log is not a log")?;
        Ok((page, v["count"].as_u64().unwrap_or(0)))
    }

    // the roots of every removed account, from the whole log checked
    pub fn removed(&self) -> Result<Vec<Key>, String> {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = known.clone();
        loop {
            let (page, count) = self.page(all.len())?;
            if count < all.len() as u64 {
                return Err("the users service's log got shorter: it is not to be trusted".into());
            }
            let got = page.len();
            all.extend(page);
            if got == 0 || all.len() as u64 >= count {
                break;
            }
        }
        let st = check_log(self.owner, &self.admins, &all)
            .map_err(|f| format!("the users service's log does not check out: {}", f.message()))?;
        *known = all;
        Ok(removed_roots(&st))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removals_only_grow_survive_a_restart_and_wait_out_the_grace() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        let r = Removed::load(dir.path(), 100).unwrap();
        // only owners this box serves are noted
        assert_eq!(r.note(&[a, c], &[a, b], 1000).unwrap(), vec![a]);
        assert!(r.has(&a) && !r.has(&b) && !r.has(&c));
        // seen again later: the first sight stands
        assert!(r.note(&[a], &[a, b], 5000).unwrap().is_empty());
        let again = Removed::load(dir.path(), 100).unwrap();
        assert_eq!(again.all()[&a], Seen { at: 1000, erased: false });
        // a log without it later takes nothing back
        assert!(again.note(&[], &[a, b], 2000).unwrap().is_empty());
        assert!(again.has(&a));
        assert!(again.due(1099).is_empty());
        assert_eq!(again.due(1100), vec![a]);
    }

    #[test]
    fn erasing_takes_the_removed_owners_space_only_and_only_after_the_grace() {
        let dir = tempfile::tempdir().unwrap();
        let (gone, kept) = ([7u8; 32], [8u8; 32]);
        for o in [gone, kept] {
            let p = dir.path().join(owner_prefix(&o)).join("pieces/ab");
            fs::create_dir_all(&p).unwrap();
            fs::write(p.join("x.2-1.0"), vec![1u8; 1000]).unwrap();
        }
        fs::create_dir_all(dir.path().join("incoming")).unwrap();
        let staged = |o: &Key| dir.path().join("incoming").join(format!("{}pieces_ab_y.2-1.1", owner_prefix(o).replace('/', "_")));
        fs::write(staged(&gone), vec![2u8; 10]).unwrap();
        fs::write(staged(&kept), vec![2u8; 10]).unwrap();
        let r = Removed::load(dir.path(), 100).unwrap();
        // not removed, or not yet past the grace: nothing goes
        assert_eq!(r.erase(dir.path(), &gone, 5000).unwrap(), 0);
        r.note(&[gone], &[gone, kept], 1000).unwrap();
        assert_eq!(r.erase(dir.path(), &gone, 1050).unwrap(), 0);
        assert!(dir.path().join(owner_prefix(&gone)).exists());
        assert_eq!(r.erase(dir.path(), &gone, 1100).unwrap(), 1010);
        assert!(!dir.path().join(owner_prefix(&gone)).exists());
        assert!(!staged(&gone).exists());
        // the other owner's space and waiting pieces are as they were
        assert!(dir.path().join(owner_prefix(&kept)).join("pieces/ab/x.2-1.0").exists());
        assert!(staged(&kept).exists());
        // done once, and remembered
        assert!(r.due(5000).is_empty());
        assert_eq!(r.erase(dir.path(), &gone, 5000).unwrap(), 0);
        assert!(Removed::load(dir.path(), 100).unwrap().all()[&gone].erased);
    }
}
