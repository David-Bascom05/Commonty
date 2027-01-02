//! Erasing a closed account from a box that keeps what was deleted
//! (docs/design/storage.md, Closing an account). The caller decides that it is
//! due: the users log it checked holds the account's end, and signed time says
//! its 90 days are over (net's closed.rs). Here everything of that one owner
//! goes, what was kept and why it was kept too, and nothing of anybody else.
//!
//! It is found without the store's lock and taken away in short turns under
//! it. Cut short at any point, the next call finds what is left: a commit's
//! pins go before what they hold, and what says whose a record is goes last.
use crate::boxes::{atomic_write, belongs, DirStore};
use crate::retention::{self, checked};
use crate::retention_lifecycle::intent_key;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

const KEPT: &str = ".retained-v1";
// content whose names are going: written down before they do, as afterwards
// nothing would say that it was this owner's
const GOING: &str = ".retained-v1/closing";
// files taken away in one turn under the lock
const TURN: usize = 512;
// a store that is still written to for an account that ended is a fault
const PASSES: usize = 4;

#[derive(Default)]
struct Found {
    /// recovery commits with a pin ledger
    commits: Vec<String>,
    /// kept versions: the name's folder, the name, the digest
    versions: Vec<(String, String, String)>,
    /// records about them
    records: Vec<String>,
    /// what says whose a record is
    last: Vec<String>,
    live: Vec<String>,
    /// of its content, what another owner's name holds too
    shared: BTreeSet<String>,
}

impl Found {
    fn is_empty(&self) -> bool {
        self.commits.is_empty() && self.versions.is_empty() && self.records.is_empty() && self.last.is_empty() && self.live.is_empty()
    }
}

fn gone_is_none<T>(r: io::Result<T>) -> io::Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

// every file under `dir`, by its name from the root
fn files(root: &Path, dir: &str, each: &mut dyn FnMut(String, &std::fs::Metadata) -> io::Result<()>) -> io::Result<()> {
    let Some(entries) = gone_is_none(crate::nofollow::read_dir(checked(root, dir)?))? else { return Ok(()) };
    for entry in entries {
        let entry = entry?;
        let name = format!("{dir}/{}", entry.file_name().to_string_lossy());
        let Some(meta) = gone_is_none(entry.metadata())? else { continue };
        if meta.is_dir() { files(root, &name, each)? } else { each(name, &meta)? }
    }
    Ok(())
}

fn owner_of(path: &Path) -> io::Result<u32> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::symlink_metadata(path)?.uid())
}

fn find(store: &DirStore, owner: &[u8; 32]) -> io::Result<Found> {
    let root = store.root();
    let space = format!("o/{}", hex::encode(owner));
    let mut found = Found::default();
    store.visit_live_names(&mut |name| {
        if belongs(&name, owner) { found.live.push(name); }
        Ok(())
    })?;
    // the kept versions, by the name each folder says
    let mut named = BTreeSet::new();
    let mut others = Vec::new();
    for entry in gone_is_none(crate::nofollow::read_dir(checked(root, &format!("{KEPT}/names"))?))?.into_iter().flatten() {
        let entry = entry?;
        let folder = entry.file_name().to_string_lossy().into_owned();
        let Some(name) = gone_is_none(crate::boxes::read_blob(&entry.path().join("name"), 4096))? else { continue };
        if !belongs(&String::from_utf8_lossy(&name), owner) { others.push(entry.path()); continue; }
        let name = String::from_utf8(name).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        for version in crate::nofollow::read_dir(entry.path())? {
            let digest = version?.file_name().to_string_lossy().into_owned();
            if digest != "name" {
                named.insert(digest.clone());
                found.versions.push((folder.clone(), name.clone(), digest));
            }
        }
        found.records.push(intent_key(&name));
        found.last.push(format!("{KEPT}/names/{folder}/name"));
    }
    for dir in others {
        for version in gone_is_none(crate::nofollow::read_dir(dir))?.into_iter().flatten() {
            let digest = version?.file_name().to_string_lossy().into_owned();
            if named.contains(&digest) { found.shared.insert(digest); }
        }
    }
    // what the root custodian signed is its own to take away
    let mine = owner_of(root)?;
    let intents: BTreeSet<String> = std::mem::take(&mut found.records).into_iter().collect();
    files(root, KEPT, &mut |name, meta| {
        let rest = &name[KEPT.len() + 1..];
        let kind = rest.split('/').next().unwrap_or_default();
        match kind {
            "names" | "objects" | "closing" => return Ok(()),
            "expiry-proofs" | "protection-proofs" if owner_of(root.join(&name).parent().unwrap())? != mine => return Ok(()),
            "delete-intents" => {
                if rest.split('/').nth(1).is_some_and(|k| intents.contains(k)) { found.records.push(name); }
                return Ok(());
            },
            _ => {},
        }
        let whose = match crate::usage_index::metadata_owner(root, &root.join(&name), meta, false) {
            Ok((whose, ..)) => Some(whose),
            // not readable as anybody's: left as it is
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidData) => None,
            Err(e) => return Err(e),
        };
        if whose.as_deref() != Some(space.as_str()) { return Ok(()); }
        if kind == "pins" {
            if let Some(commit) = crate::pin_ledger::commitment_of(root, &name)? { found.commits.push(commit); }
        } else if kind == "pin-pages" {
            // they go with their ledger
        } else if kind == "retirements" && name.ends_with("/record") {
            found.last.push(name);
        } else {
            found.records.push(name);
        }
        Ok(())
    })?;
    Ok(found)
}

// one turn's files, and their folders once
fn take(root: &Path, names: &[String]) -> io::Result<usize> {
    let mut folders = BTreeSet::new();
    let mut gone = 0;
    for name in names {
        #[cfg(test)]
        tests::step()?;
        let path = checked(root, name)?;
        if gone_is_none(crate::nofollow::remove_file(&path))?.is_some() { gone += 1; }
        folders.insert(path.parent().unwrap().to_path_buf());
    }
    settle(root, folders)?;
    Ok(gone)
}

// folders left empty go; the others are made durable
fn settle(root: &Path, folders: BTreeSet<PathBuf>) -> io::Result<()> {
    let mut folders: Vec<PathBuf> = folders.into_iter().collect();
    while let Some(dir) = folders.pop() {
        // never the folders every owner's files share
        let deep = dir.strip_prefix(root).is_ok_and(|d| d.components().count() > if d.starts_with("o") { 1 } else { 2 });
        match if deep { crate::nofollow::remove_dir(&dir) } else { Err(io::ErrorKind::DirectoryNotEmpty.into()) } {
            Ok(()) => folders.push(dir.parent().unwrap().to_path_buf()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => folders.push(dir.parent().unwrap().to_path_buf()),
            Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => crate::boxes::sync_dir(&dir)?,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn pins(root: &Path, commit: &str) -> io::Result<()> {
    #[cfg(test)]
    tests::step()?;
    let ledger = format!("{KEPT}/pins/{}", blake3::hash(commit.as_bytes()).to_hex());
    let stamp = crate::reference_index::stamp(&root.join(KEPT).join("pins"))?;
    retention::pin_generation(root, false)?;
    gone_is_none(crate::nofollow::remove_file(checked(root, &ledger)?))?;
    retention::sync_parents(root, &root.join(KEPT).join("pins"))?;
    retention::remove_pin_index(root, &ledger, &stamp)?;
    retention::pin_generation(root, true)?;
    crate::pin_ledger::collect(root, commit, None, usize::MAX)?;
    Ok(())
}

// content no name holds any more, here or at another owner's
fn content(root: &Path, digests: &BTreeSet<String>, shared: &BTreeSet<String>) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let mut free = Vec::new();
    for digest in digests.iter().filter(|d| !shared.contains(*d) && d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())) {
        let name = format!("{KEPT}/objects/{digest}");
        let links = gone_is_none(std::fs::symlink_metadata(checked(root, &name)?))?.map(|m| m.nlink());
        if links == Some(1) { free.push(name); }
    }
    take(root, &free).map(|_| ())
}

/// Everything `owner` has in `store`, kept versions and the records about them
/// included, and how many files that was. `pause` is called between turns,
/// without the lock. Called again until nothing is left, a fault apart.
pub fn erase(store: &DirStore, owner: &[u8; 32], pause: &mut dyn FnMut()) -> io::Result<usize> {
    let going = format!("{GOING}/{}", hex::encode(owner));
    let mut gone = 0;
    for _ in 0..PASSES {
        let found = find(store, owner)?;
        let left = gone_is_none(crate::boxes::read_blob(&checked(store.root(), &going)?, 1 << 20))?;
        if let Some(left) = &left {
            let digests = serde_json::from_slice(left).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            // another owner's name of it, looked for again: `find` did only for what is still named
            let shared = named_elsewhere(store.root(), &digests)?;
            store.with_authority_lock(|s| {
                content(s.root(), &digests, &shared)?;
                take(s.root(), std::slice::from_ref(&going)).map(|_| ())
            })?;
        }
        if found.is_empty() { return Ok(gone); }
        for commit in &found.commits {
            store.with_authority_lock(|s| pins(s.root(), commit))?;
            pause();
        }
        let certificates = format!("{KEPT}/certificates/");
        for turn in found.records.chunks(TURN) {
            gone += store.with_authority_lock(|s| {
                let named: Vec<String> = turn.iter().filter_map(|n| n.strip_prefix(&certificates)).map(str::to_string).collect();
                crate::retention_lifecycle::uncite(s.root(), &named)?;
                take(s.root(), turn)
            })?;
            pause();
        }
        let mut live: BTreeMap<&str, ()> = found.live.iter().map(|n| (n.as_str(), ())).collect();
        for turn in found.versions.chunks(TURN) {
            let digests: BTreeSet<String> = turn.iter().map(|(_, _, d)| d.clone()).collect();
            let names: Vec<String> = turn.iter().filter_map(|(_, name, _)| live.remove(name.as_str()).map(|()| name.clone()))
                .chain(turn.iter().map(|(folder, _, digest)| format!("{KEPT}/names/{folder}/{digest}"))).collect();
            gone += store.with_authority_lock(|s| {
                let root = s.root();
                atomic_write(root, &going, &serde_json::to_vec(&digests)?, None)?;
                retention::sync_parents(root, &root.join(GOING))?;
                let n = take(root, &names)?;
                content(root, &digests, &found.shared)?;
                take(root, std::slice::from_ref(&going))?;
                Ok(n)
            })?;
            pause();
        }
        let rest: Vec<String> = live.into_keys().map(str::to_string).chain(found.last).collect();
        for turn in rest.chunks(TURN) {
            gone += store.with_authority_lock(|s| take(s.root(), turn))?;
            pause();
        }
    }
    Err(io::Error::other("something is stored there again and again"))
}

fn named_elsewhere(root: &Path, digests: &BTreeSet<String>) -> io::Result<BTreeSet<String>> {
    let mut named = BTreeSet::new();
    files(root, &format!("{KEPT}/names"), &mut |name, _| {
        let digest = name.rsplit('/').next().unwrap_or_default();
        if digests.contains(digest) { named.insert(digest.to_string()); }
        Ok(())
    })?;
    Ok(named)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::{owner_prefix, PieceStore};
    use std::cell::Cell;
    thread_local! { static LEFT: Cell<Option<usize>> = const { Cell::new(None) }; }

    pub(super) fn step() -> io::Result<()> {
        LEFT.with(|l| match l.get() {
            Some(0) => Err(io::Error::other("the power went")),
            Some(n) => { l.set(Some(n - 1)); Ok(()) },
            None => Ok(()),
        })
    }

    const GONE: [u8; 32] = [7; 32];
    const STAYS: [u8; 32] = [8; 32];

    fn world(root: &Path) -> DirStore {
        let s = DirStore::create_local(root).unwrap().with_retention_policy(crate::time_evidence::fake::policy(3)).unwrap();
        for owner in [&GONE, &STAYS] {
            let space = owner_prefix(owner);
            for i in 0..6u8 { s.put(&format!("{space}pieces/ab/{i}"), &[i, owner[0]]).unwrap(); }
            s.put(&format!("{space}pieces/ab/0"), b"replaced").unwrap();
            s.delete(&format!("{space}pieces/ab/1")).unwrap();
            s.put(&format!("incoming/{}x", space.replace('/', "_")), &[9, owner[0]]).unwrap();
            // one content under both owners' names
            s.put(&format!("{space}pieces/ab/same"), b"the same in both").unwrap();
        }
        s
    }

    // every file under the root that names, holds or is about GONE
    fn traces(s: &DirStore) -> Vec<String> {
        let mut out = Vec::new();
        let id = hex::encode(GONE);
        for top in [".retained-v1", "o", "incoming"] {
            files(s.root(), top, &mut |name, _| {
                let bytes = std::fs::read(s.root().join(&name)).unwrap();
                let says = |b: &[u8]| bytes.windows(b.len()).any(|w| w == b);
                let index = name.contains("reference-index");
                if !index && (name.contains(&id) || says(id.as_bytes())) || (0..6u8).any(|i| bytes == [i, 7]) || bytes == [9, 7] { out.push(name); }
                Ok(())
            }).unwrap();
        }
        out
    }

    fn others(s: &DirStore) -> (Vec<String>, Vec<(String, String)>) {
        let mut versions: Vec<_> = s.retained_versions().unwrap().into_iter().filter(|v| belongs(&v.name, &STAYS)).map(|v| (v.name, v.digest)).collect();
        versions.sort();
        (s.list(&owner_prefix(&STAYS)).unwrap(), versions)
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn a_closed_accounts_space_goes_with_all_that_was_kept_of_it_and_nobody_elses() {
        let dir = tempfile::tempdir().unwrap();
        let s = world(dir.path());
        assert!(traces(&s).len() > 12, "the test sees what is there");
        let before = others(&s);
        assert!(erase(&s, &GONE, &mut || ()).unwrap() > 12);
        assert_eq!(traces(&s), Vec::<String>::new());
        assert!(!dir.path().join(owner_prefix(&GONE)).exists());
        assert_eq!(others(&s), before);
        assert_eq!(s.get(&format!("{}pieces/ab/same", owner_prefix(&STAYS))).unwrap(), b"the same in both");
        for (name, digest) in before.1 { s.read_retained(&name, &digest).unwrap(); }
        assert_eq!(erase(&s, &GONE, &mut || ()).unwrap(), 0, "once");
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn cut_short_at_any_step_the_next_call_finishes_it() {
        let mut at = 0;
        loop {
            let dir = tempfile::tempdir().unwrap();
            let s = world(dir.path());
            let before = others(&s);
            LEFT.with(|l| l.set(Some(at)));
            let cut = erase(&s, &GONE, &mut || ());
            LEFT.with(|l| l.set(None));
            if cut.is_ok() { break; }
            drop(s);
            let s = DirStore::open(dir.path()).unwrap();
            erase(&s, &GONE, &mut || ()).unwrap();
            assert_eq!(traces(&s), Vec::<String>::new(), "cut at step {at}");
            assert_eq!(others(&s), before, "cut at step {at}");
            at += 1;
        }
        assert!(at > 20, "{at} steps only");
    }
}
