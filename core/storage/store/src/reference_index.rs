//! Reconstructible reverse references: which ledgers name a piece, and how
//! much of the index each owner accounts for. A cache: the authoritative pin
//! and commit files are the truth, and the index is rebuilt from them on a
//! disk's first open in each process (storage.md, "Authoritative state and
//! caches"). It is our own paged format, not SQLite.
//!
//! The index is a directory: a small `root` file names levels, newest first.
//! Each level holds two sorted page trees (`paged.rs`): (name, ledger) pairs
//! and one row per ledger (owner, weight, fingerprint, or a removal). A ledger's
//! newest row wins; a level's pairs count only for ledgers whose newest row is
//! in that level. A change is written as a new level, and levels merge when a
//! newer one grows to half the size of the one below it, so a lookup reads a
//! page per tree level of a logarithmic number of levels. Pages are flushed
//! before the root that names them is replaced; older levels go after it.
use crate::paged::{self, Cursor, PageDir, Sorter, Tree};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::{BTreeMap, BTreeSet}, fs, io, path::{Path, PathBuf}, time::UNIX_EPOCH};

fn bad(e: impl ToString) -> io::Error { io::Error::other(format!("reference index: {}", e.to_string())) }
/// Names a callback replays from the start on each call.
pub type ReplayNames<'a> = &'a mut dyn FnMut(&mut dyn FnMut(&str) -> io::Result<()>) -> io::Result<()>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row { owner: String, weight: u64, fingerprint: String }
type Pair = (String, String);
type RowItem = (String, Option<Row>);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Level { generation: String, refs: Tree<Pair>, rows: Tree<RowItem> }
impl Level { fn size(&self) -> u64 { self.refs.count + self.rows.count } }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Root { format: u8, epoch: Option<Vec<u8>>, levels: Vec<Level>, owners: BTreeMap<String, u64> }
const FORMAT: u8 = 1;
const ROOT: &str = "root";
const NEXT: &str = "next";
const ROOT_LIMIT: u64 = 16 << 20;
// items sorted in memory before a run spills to scratch pages
const RUN: usize = if cfg!(test) { 100 } else { 32 * 1024 };
// a newer level's ledgers held in memory to filter the older one by; larger
// merges sort instead
const FILTER: u64 = if cfg!(test) { 64 } else { 64 * 1024 };
const MAX_LEVELS: usize = 32;
/// The longest ledger id: they are hashes and short fixed paths.
pub const LEDGER_ID: usize = 256;

struct Pending { refs: Sorter<Pair>, rows: Sorter<RowItem>, seen: BTreeMap<String, Option<Row>>, rebuild: bool }

pub struct ReferenceIndex { dir: PathBuf, root_name: &'static str, write: bool, root: Root, pending: Option<Pending>, batch: bool }

impl ReferenceIndex {
    pub fn open(path: &Path, write: bool) -> io::Result<Self> { Self::open_as(path, write, ROOT) }
    /// The index under construction beside the live one, published by
    /// `publish_next` once complete.
    pub fn open_next(path: &Path) -> io::Result<Self> { Self::open_as(path, true, NEXT) }
    fn open_as(path: &Path, write: bool, root_name: &'static str) -> io::Result<Self> {
        if write {
            fs::create_dir_all(path)?;
            remove_legacy(path)?;
        }
        let root = match crate::boxes::read_blob(&path.join(root_name), ROOT_LIMIT) {
            Ok(bytes) => {
                let root: Root = serde_json::from_slice(&bytes).map_err(bad)?;
                if root.format != FORMAT { return Err(bad("unknown index format")); }
                root
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if !write { return Err(e); }
                Root { format: FORMAT, ..Root::default() }
            }
            Err(e) => return Err(e),
        };
        Ok(Self { dir: path.to_path_buf(), root_name, write, root, pending: None, batch: false })
    }
    pub fn current(&self, directory: &Path) -> io::Result<bool> { Ok(self.root.epoch.as_deref() == Some(stamp(directory)?.as_slice())) }
    pub fn matches_stamp(&self, expected: &[u8]) -> io::Result<bool> { Ok(self.root.epoch.as_deref() == Some(expected)) }
    /// Changes until `commit_batch` become one level.
    pub fn begin_batch(&mut self) -> io::Result<()> { self.writable()?; self.batch = true; Ok(()) }
    pub fn commit_batch(&mut self) -> io::Result<()> { self.batch = false; self.flush() }
    /// Everything from here to `finish_rebuild` replaces the index whole; a
    /// rebuild never finished leaves the previous index as it was.
    pub fn begin_rebuild(&mut self) -> io::Result<()> {
        self.writable()?;
        self.pending = Some(self.new_pending(true));
        self.root.owners.clear();
        self.batch = true;
        Ok(())
    }
    pub fn finish_rebuild(&mut self, directory: &Path) -> io::Result<()> {
        self.batch = false;
        self.root.epoch = Some(stamp(directory)?);
        self.flush()?;
        self.save()
    }
    pub fn mark_current(&mut self, directory: &Path) -> io::Result<()> {
        self.writable()?;
        self.flush()?;
        self.root.epoch = Some(stamp(directory)?);
        self.save()
    }
    pub fn reset(&mut self) -> io::Result<()> {
        self.writable()?;
        self.pending = None;
        self.root = Root { format: FORMAT, ..Root::default() };
        self.save()
    }
    pub fn replace(&mut self, ledger: &str, owner: &str, names: &[String]) -> io::Result<()> {
        self.replace_streamed(ledger, owner, &mut |f| { for name in names { f(name)?; } Ok(()) })
    }
    /// The same from names produced by `names`, which replays them from the
    /// start on each call (twice at most); repeats are stored once. Memory is
    /// a sort run, however many names there are.
    pub fn replace_streamed(&mut self, ledger: &str, owner: &str, names: ReplayNames<'_>) -> io::Result<()> {
        self.writable()?;
        if ledger.is_empty() || ledger.len() > LEDGER_ID { return Err(bad("malformed ledger id")); }
        let mut hash = blake3::Hasher::new();
        hash.update(owner.as_bytes());
        let mut weight = ledger.len() as u64 + owner.len() as u64 + 64;
        names(&mut |name| {
            hash.update(&(name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
            weight = weight.checked_add(name.len() as u64 + ledger.len() as u64 + 32).ok_or_else(|| bad("index weight overflow"))?;
            Ok(())
        })?;
        let fingerprint = hash.finalize().to_hex().to_string();
        let old = self.row(ledger)?;
        if old.as_ref().is_some_and(|row| row.fingerprint == fingerprint && row.owner == owner) { return Ok(()); }
        self.make_room(ledger)?;
        if let Some(old) = &old { self.release(old); }
        let pending = self.pending.as_mut().ok_or_else(|| bad("no pending level"))?;
        names(&mut |name| pending.refs.push((name.to_string(), ledger.to_string())))?;
        let row = Row { owner: owner.to_string(), weight, fingerprint };
        pending.rows.push((ledger.to_string(), Some(row.clone())))?;
        if !pending.rebuild { pending.seen.insert(ledger.to_string(), Some(row)); }
        let total = self.root.owners.entry(owner.to_string()).or_insert(0);
        *total = total.checked_add(weight).ok_or_else(|| bad("index weight overflow"))?;
        if !self.batch { self.flush()?; }
        Ok(())
    }
    pub fn remove(&mut self, ledger: &str) -> io::Result<()> {
        self.writable()?;
        let Some(old) = self.row(ledger)? else { return Ok(()) };
        self.make_room(ledger)?;
        self.release(&old);
        let pending = self.pending.as_mut().ok_or_else(|| bad("no pending level"))?;
        pending.rows.push((ledger.to_string(), None))?;
        pending.seen.insert(ledger.to_string(), None);
        if !self.batch { self.flush()?; }
        Ok(())
    }
    /// Every ledger naming `name`, one at a time to `visit`, which returns
    /// whether to go on. Memory is a page per tree level of each level,
    /// however many ledgers name it; a malformed ledger id is an error.
    pub fn each_reference(&self, name: &str, visit: &mut dyn FnMut(&str) -> io::Result<bool>) -> io::Result<()> {
        let row_pages: Vec<PageDir> = self.root.levels.iter().map(|l| self.pages(l)).collect();
        for (at, level) in self.root.levels.iter().enumerate() {
            let pages = self.pages(level);
            // the ledgers come in order, so the rows of this level and the
            // newer ones are walked beside them, each cursor only forward
            let mut rows: Vec<Option<std::iter::Peekable<Cursor<RowItem>>>> = (0..=at).map(|_| None).collect();
            for pair in Cursor::seek(&pages, &level.refs, &|p: &Pair| p.0.as_str().cmp(name))? {
                let (found, ledger) = pair?;
                if found != name { break; }
                if ledger.is_empty() || ledger.len() > LEDGER_ID { return Err(bad("malformed ledger id")); }
                // a ledger's live pairs are in one level only: its newest
                let mut newest = None;
                for (i, cursor) in rows.iter_mut().enumerate() {
                    if cursor.is_none() {
                        *cursor = Some(Cursor::seek(&row_pages[i], &self.root.levels[i].rows, &|r: &RowItem| r.0.as_str().cmp(&ledger))?.peekable());
                    }
                    let cursor = cursor.as_mut().ok_or_else(|| bad("row cursor"))?;
                    while matches!(cursor.peek(), Some(Ok((id, _))) if *id < ledger) { cursor.next(); }
                    if let Some(Err(_)) = cursor.peek() { return Err(cursor.next().and_then(|r| r.err()).unwrap_or_else(|| bad("rows"))); }
                    if let Some(Ok((id, row))) = cursor.peek() {
                        if *id == ledger { newest = Some((i, row.is_some())); break; }
                    }
                }
                if newest == Some((at, true)) && !visit(&ledger)? { return Ok(()); }
            }
        }
        Ok(())
    }
    /// Whether any ledger names `name`.
    pub fn referenced(&self, name: &str) -> io::Result<bool> {
        let mut any = false;
        self.each_reference(name, &mut |_| { any = true; Ok(false) })?;
        Ok(any)
    }
    #[cfg(test)]
    fn lookup(&self, name: &str) -> io::Result<Vec<String>> {
        let mut out = Vec::new();
        self.each_reference(name, &mut |l| { out.push(l.to_string()); Ok(true) })?;
        out.sort();
        Ok(out)
    }
    /// Reclaim only checkpoint acceleration rows for a destroyed immutable
    /// view: at most `limit` memo ledgers naming something under `prefix`.
    pub fn remove_memos(&mut self, prefix: &str, limit: usize) -> io::Result<usize> {
        if !prefix.ends_with('/') || limit == 0 || limit > 2048 { return Err(bad("invalid checkpoint cleanup budget")); }
        let mut found = BTreeSet::new();
        'levels: for (at, level) in self.root.levels.iter().enumerate() {
            let pages = self.pages(level);
            for pair in Cursor::seek(&pages, &level.refs, &|p: &Pair| p.0.as_str().cmp(prefix))? {
                let (name, ledger) = pair?;
                if !name.starts_with(prefix) { break; }
                if ledger.starts_with("memo/") && !found.contains(&ledger) && self.newest(&ledger, at)? {
                    found.insert(ledger);
                    if found.len() >= limit { break 'levels; }
                }
            }
        }
        if found.is_empty() { return Ok(0); }
        let batch = self.batch;
        self.batch = true;
        for ledger in &found { self.remove(ledger)?; }
        self.batch = batch;
        if !batch { self.flush()?; }
        Ok(found.len())
    }
    /// Maintenance: merge every level into one and drop what nothing names.
    pub fn compact(&mut self) -> io::Result<()> {
        self.writable()?;
        self.flush()?;
        while self.root.levels.len() > 1 { self.merge_top()?; }
        self.save()
    }
    pub fn ownership_share(&self, owner: &str) -> io::Result<(u64, u64, u64)> {
        let weight = self.root.owners.get(owner).copied().unwrap_or(0);
        let total = self.root.owners.values().try_fold(0u64, |n, w| n.checked_add(*w)).ok_or_else(|| bad("index weight overflow"))?;
        Ok((weight, total, self.root.owners.values().filter(|w| **w > 0).count() as u64))
    }
    pub fn ownership(&self) -> io::Result<BTreeMap<String, u64>> { Ok(self.root.owners.iter().filter(|(_, w)| **w > 0).map(|(k, v)| (k.clone(), *v)).collect()) }

    fn writable(&self) -> io::Result<()> { if self.write { Ok(()) } else { Err(bad("index opened read-only")) } }
    fn new_pending(&self, rebuild: bool) -> Pending {
        let id = hex::encode(crate::crypto::random_bytes::<16>().unwrap_or_default());
        let scratch = self.dir.join("scratch");
        Pending { refs: Sorter::new(&scratch.join(format!("{id}-refs")), RUN), rows: Sorter::new(&scratch.join(format!("{id}-rows")), RUN), seen: BTreeMap::new(), rebuild }
    }
    // a pending level holds each ledger once: a second change to one starts another
    fn make_room(&mut self, ledger: &str) -> io::Result<()> {
        if self.pending.as_ref().is_some_and(|p| p.seen.contains_key(ledger)) { self.flush()?; }
        if self.pending.is_none() { self.pending = Some(self.new_pending(false)); }
        Ok(())
    }
    fn release(&mut self, old: &Row) {
        if let Some(total) = self.root.owners.get_mut(&old.owner) {
            *total = total.saturating_sub(old.weight);
            if *total == 0 { self.root.owners.remove(&old.owner); }
        }
    }
    // the ledger's live row, pending changes first, then the newest level naming it
    fn row(&self, ledger: &str) -> io::Result<Option<Row>> {
        if let Some(pending) = &self.pending {
            if let Some(row) = pending.seen.get(ledger) { return Ok(row.clone()); }
            if pending.rebuild { return Ok(None); }
        }
        for level in &self.root.levels {
            if let Some((_, row)) = self.row_in(level, ledger)? { return Ok(row); }
        }
        Ok(None)
    }
    fn row_in(&self, level: &Level, ledger: &str) -> io::Result<Option<RowItem>> {
        Ok(paged::equal_range(&self.pages(level), &level.rows, &|r: &RowItem| r.0.as_str().cmp(ledger))?.into_iter().next())
    }
    // the ledger's newest row is in level `at`, and is live
    fn newest(&self, ledger: &str, at: usize) -> io::Result<bool> {
        for level in &self.root.levels[..at] {
            if self.row_in(level, ledger)?.is_some() { return Ok(false); }
        }
        Ok(self.row_in(&self.root.levels[at], ledger)?.is_some_and(|(_, row)| row.is_some()))
    }
    fn pages(&self, level: &Level) -> PageDir<'static> { PageDir::new(self.dir.join("levels").join(&level.generation), None) }
    fn new_generation() -> io::Result<String> { Ok(hex::encode(crate::crypto::random_bytes::<16>().map_err(|_| bad("no randomness"))?)) }

    // the pending changes become the newest level (the only one, for a
    // rebuild), levels merge, then the root is replaced
    fn flush(&mut self) -> io::Result<()> {
        let Some(pending) = self.pending.take() else { return Ok(()) };
        let generation = Self::new_generation()?;
        let mut pages = PageDir::new(self.dir.join("levels").join(&generation), None);
        let refs = pending.refs.finish(&mut pages)?;
        let rows = pending.rows.finish(&mut pages)?;
        pages.seal()?;
        let level = Level { generation, refs, rows };
        if pending.rebuild { self.root.levels = vec![level]; } else { self.root.levels.insert(0, level); }
        while self.root.levels.len() >= 2 && (self.root.levels[0].size() * 2 >= self.root.levels[1].size() || self.root.levels.len() > MAX_LEVELS) {
            self.merge_top()?;
        }
        self.save()
    }
    // levels 0 and 1 as one: the older one's pairs and rows the newer one
    // overrides are left out, and removals go once nothing older is left
    fn merge_top(&mut self) -> io::Result<()> {
        let (newer, older) = (self.root.levels[0].clone(), self.root.levels[1].clone());
        let last = self.root.levels.len() == 2;
        let (np, op) = (self.pages(&newer), self.pages(&older));
        let generation = Self::new_generation()?;
        let mut out = PageDir::new(self.dir.join("levels").join(&generation), None);
        let rows = {
            let mut builder = paged::Builder::new(&mut out);
            let mut a = Cursor::start(&np, &newer.rows)?.peekable();
            let mut b = Cursor::start(&op, &older.rows)?.peekable();
            loop {
                let take_a = match (a.peek(), b.peek()) {
                    (None, None) => break,
                    (Some(Err(_)), _) | (Some(_), None) => true,
                    (_, Some(Err(_))) | (None, Some(_)) => false,
                    (Some(Ok(x)), Some(Ok(y))) => match x.0.cmp(&y.0) { Ordering::Less => true, Ordering::Greater => false, Ordering::Equal => { b.next(); true } },
                };
                let item = if take_a { a.next() } else { b.next() }.ok_or_else(|| bad("merge"))??;
                if last && item.1.is_none() { continue; }
                builder.push(item)?;
            }
            builder.finish()?
        };
        // the older level's pairs, less those of ledgers the newer one changed
        if newer.rows.count <= FILTER {
            let mut changed = BTreeSet::new();
            for row in Cursor::start(&np, &newer.rows)? { changed.insert(row?.0); }
            let kept = Cursor::start(&op, &older.refs)?.filter(|p| p.as_ref().map_or(true, |(_, ledger)| !changed.contains(ledger)));
            return self.finish_merge(out, generation, rows, kept, &newer);
        }
        // too many to hold: sort the older pairs by ledger, walk them beside
        // the newer rows, and sort the survivors back by name
        let scratch = self.dir.join("scratch").join(format!("{generation}-join"));
        let mut by_ledger: Sorter<(String, String)> = Sorter::new(&scratch.join("a"), RUN);
        for pair in Cursor::start(&op, &older.refs)? { let (name, ledger) = pair?; by_ledger.push((ledger, name))?; }
        let joined = PageDir::new(scratch.join("b"), None);
        let by_ledger = by_ledger.finish(&mut PageDir::new(scratch.join("b"), None))?;
        let mut changed = Cursor::start(&np, &newer.rows)?.peekable();
        let mut back: Sorter<Pair> = Sorter::new(&scratch.join("c"), RUN);
        for item in Cursor::start(&joined, &by_ledger)? {
            let (ledger, name) = item?;
            while matches!(changed.peek(), Some(Ok((id, _))) if *id < ledger) { changed.next(); }
            if let Some(Err(_)) = changed.peek() { return Err(changed.next().and_then(|r| r.err()).unwrap_or_else(|| bad("merge"))); }
            if matches!(changed.peek(), Some(Ok((id, _))) if *id == ledger) { continue; }
            back.push((name, ledger))?;
        }
        let held = PageDir::new(scratch.join("d"), None);
        let tree = back.finish(&mut PageDir::new(scratch.join("d"), None))?;
        let result = self.finish_merge(out, generation, rows, Cursor::start(&held, &tree)?, &newer);
        paged::remove_other_generations(&scratch, None, usize::MAX)?;
        match crate::nofollow::remove_dir(&scratch) { Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e) }
        result
    }
    fn finish_merge(&mut self, mut out: PageDir<'static>, generation: String, rows: Tree<RowItem>, kept: impl Iterator<Item = io::Result<Pair>>, newer: &Level) -> io::Result<()> {
        let np = self.pages(newer);
        let refs = paged::build(&mut out, paged::merge(Cursor::start(&np, &newer.refs)?, kept))?;
        out.seal()?;
        self.root.levels.splice(0..2, [Level { generation, refs, rows }]);
        Ok(())
    }
    // the root is replaced whole; levels it no longer names, and scratch
    // left by an unfinished run, go after it
    fn save(&mut self) -> io::Result<()> {
        let bytes = serde_json::to_vec(&self.root).map_err(bad)?;
        crate::boxes::atomic_write(&self.dir, self.root_name, &bytes, None)?;
        self.collect()
    }
    fn collect(&self) -> io::Result<()> {
        let mut keep = BTreeSet::new();
        for name in [ROOT, NEXT] {
            let root = if name == self.root_name { Some(self.root.clone()) } else {
                match crate::boxes::read_blob(&self.dir.join(name), ROOT_LIMIT) {
                    Ok(bytes) => Some(serde_json::from_slice::<Root>(&bytes).map_err(bad)?),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                    Err(e) => return Err(e),
                }
            };
            keep.extend(root.into_iter().flat_map(|r| r.levels.into_iter().map(|l| l.generation)));
        }
        let levels = self.dir.join("levels");
        let entries = match crate::nofollow::read_dir(&levels) { Ok(v) => v, Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()), Err(e) => return Err(e) };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if keep.contains(&name) { continue; }
            paged::remove_other_generations(&entry.path(), None, usize::MAX)?;
            match crate::nofollow::remove_dir(entry.path()) { Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e) }
        }
        Ok(())
    }
}

/// The index under construction becomes the live one.
pub fn publish_next(path: &Path) -> io::Result<()> {
    let (next, root) = (path.join(NEXT), path.join(ROOT));
    fs::rename(&next, &root)?;
    crate::note_change(&next);
    crate::note_change(&root);
    fs::File::open(path)?.sync_all()?;
    ReferenceIndex::open(path, true)?.collect()
}
/// Drop an index under construction.
pub fn discard_next(path: &Path) -> io::Result<()> {
    match crate::nofollow::remove_file(path.join(NEXT)) { Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e) }
    if path.exists() { ReferenceIndex::open(path, true)?.collect()?; }
    Ok(())
}
/// Bytes the index takes on disk.
pub fn size(path: &Path) -> io::Result<u64> {
    fn walk(dir: &Path, total: &mut u64) -> io::Result<()> {
        let entries = match crate::nofollow::read_dir(dir) { Ok(v) => v, Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()), Err(e) => return Err(e) };
        for entry in entries {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() { walk(&entry.path(), total)?; } else if kind.is_file() { *total = total.checked_add(entry.metadata()?.len()).ok_or_else(|| bad("index size overflow"))?; }
        }
        Ok(())
    }
    let mut total = 0;
    walk(path, &mut total)?;
    Ok(total)
}
// the SQLite index this replaced, beside the directory: a cache, gone
fn remove_legacy(path: &Path) -> io::Result<()> {
    let Some(parent) = path.parent() else { return Ok(()) };
    let base = path.file_name().unwrap_or_default().to_string_lossy();
    for suffix in [".sqlite", ".sqlite-journal", ".next.sqlite", ".next.sqlite-journal"] {
        match crate::nofollow::remove_file(parent.join(format!("{base}{suffix}"))) { Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e) }
    }
    Ok(())
}
pub fn stamp(directory: &Path) -> io::Result<Vec<u8>> {
    let value = match std::fs::metadata(directory) { Ok(m) => Some(m.modified()?.duration_since(UNIX_EPOCH).map_err(bad)?.as_nanos()), Err(e) if e.kind() == io::ErrorKind::NotFound => None, Err(e) => return Err(e) };
    serde_json::to_vec(&value).map_err(bad)
}
pub fn path(root: &Path) -> PathBuf { root.join(".retained-v1/reference-index") }

#[cfg(test)]
mod tests {
    use super::*;
    fn names(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }
    fn levels(dir: &Path) -> usize { fs::read_dir(dir.join("levels")).map_or(0, |d| d.count()) }

    #[test]
    fn replaced_and_removed_ledgers_update_lookups_and_owner_weights() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index");
        let mut index = ReferenceIndex::open(&path, true).unwrap();
        index.replace("ledger", "o/old", &names(&["piece", "other", "piece"])).unwrap();
        assert_eq!(index.lookup("piece").unwrap(), vec!["ledger"]);
        index.replace("ledger", "o/new", &names(&["piece"])).unwrap();
        assert!(index.lookup("other").unwrap().is_empty());
        assert!(!index.ownership().unwrap().contains_key("o/old"));
        let (weight, total, owners) = index.ownership_share("o/new").unwrap();
        assert_eq!((weight, total, owners), (weight, weight, 1));
        assert!(weight > 0);
        // the same names again change nothing
        let before = fs::read(path.join("root")).unwrap();
        index.replace("ledger", "o/new", &names(&["piece"])).unwrap();
        assert_eq!(fs::read(path.join("root")).unwrap(), before);
        index.remove("ledger").unwrap();
        assert!(index.lookup("piece").unwrap().is_empty());
        assert!(index.ownership().unwrap().is_empty());
        // read back by another handle
        index.replace("a", "o/x", &names(&["n1", "n2"])).unwrap();
        index.replace("b", "o/y", &names(&["n2"])).unwrap();
        let reader = ReferenceIndex::open(&path, false).unwrap();
        assert_eq!(reader.lookup("n2").unwrap(), vec!["a", "b"]);
        assert!(ReferenceIndex::open(&dir.path().join("absent"), false).is_err());
    }

    // many small changes, checked against a plain map, through every merge
    // path: the newer level's ledgers held in memory, and sorted when there
    // are more than that
    #[test]
    fn levels_merge_and_agree_with_a_model() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index");
        let mut index = ReferenceIndex::open(&path, true).unwrap();
        let mut model: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut rng = 7u64;
        let mut next = || { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; rng };
        for round in 0..30 {
            index.begin_batch().unwrap();
            for _ in 0..(1 + round * 7 % 40) {
                let ledger = format!("l{:03}", next() % 300);
                if next() % 5 == 0 {
                    index.remove(&ledger).unwrap();
                    model.remove(&ledger);
                } else {
                    let set: BTreeSet<String> = (0..next() % 12).map(|_| format!("n{:03}", next() % 200)).collect();
                    index.replace(&ledger, &format!("o/{}", next() % 3), &set.iter().cloned().collect::<Vec<_>>()).unwrap();
                    model.insert(ledger, set);
                }
            }
            index.commit_batch().unwrap();
            assert!(index.root.levels.len() <= 12, "{} levels", index.root.levels.len());
            for n in 0..200 {
                let name = format!("n{n:03}");
                let want: Vec<String> = model.iter().filter(|(_, s)| s.contains(&name)).map(|(l, _)| l.clone()).collect();
                assert_eq!(index.lookup(&name).unwrap(), want, "round {round}, {name}");
            }
        }
        assert_eq!(levels(&path), index.root.levels.len(), "older levels are removed");
        index.compact().unwrap();
        assert_eq!(index.root.levels.len(), 1);
        assert_eq!(levels(&path), 1);
        assert_eq!(index.root.levels[0].rows.count as usize, model.len(), "removals are dropped at the bottom level");
        assert!(!path.join("scratch").exists() || fs::read_dir(path.join("scratch")).unwrap().next().is_none());
    }

    #[test]
    fn a_ledger_of_many_names_is_sorted_in_bounded_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index");
        let mut index = ReferenceIndex::open(&path, true).unwrap();
        index.replace_streamed("big", "o/a", &mut |f| { for i in (0..5000u32).rev() { f(&format!("n{:05}", i % 4000))?; } Ok(()) }).unwrap();
        assert_eq!(index.root.levels[0].refs.count, 4000);
        assert_eq!(index.lookup("n03999").unwrap(), vec!["big"]);
        assert!(index.lookup("n04000").unwrap().is_empty());
    }

    #[test]
    fn interrupted_rebuild_keeps_previous_committed_index() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("index");
        let ledgers = dir.path().join("ledgers");
        fs::create_dir(&ledgers).unwrap();
        {let mut index = ReferenceIndex::open(&file, true).unwrap(); index.replace("one", "o/a", &names(&["piece"])).unwrap(); index.mark_current(&ledgers).unwrap();}
        {let mut index = ReferenceIndex::open(&file, true).unwrap(); index.begin_rebuild().unwrap(); for i in 0..500 { index.replace(&format!("two{i}"), "o/b", &names(&["other"])).unwrap(); }}
        let index = ReferenceIndex::open(&file, false).unwrap();
        assert!(index.current(&ledgers).unwrap());
        assert_eq!(index.lookup("piece").unwrap(), vec!["one"]);
        assert!(index.lookup("other").unwrap().is_empty());
        assert_eq!(index.ownership().unwrap().keys().collect::<Vec<_>>(), vec!["o/a"]);
        assert!(!file.join("scratch").exists() || fs::read_dir(file.join("scratch")).unwrap().next().is_none(), "an unfinished rebuild leaves no scratch");
        let mut index = ReferenceIndex::open(&file, true).unwrap();
        index.begin_rebuild().unwrap();
        index.replace("two", "o/b", &names(&["other"])).unwrap();
        index.finish_rebuild(&ledgers).unwrap();
        assert!(index.lookup("piece").unwrap().is_empty());
        assert_eq!(index.lookup("other").unwrap(), vec!["two"]);
        assert_eq!(index.ownership().unwrap().keys().collect::<Vec<_>>(), vec!["o/b"]);
        assert_eq!(levels(&file), 1);
    }

    #[test]
    fn directory_epoch_does_not_accept_unindexed_publication() {
        let dir = tempfile::tempdir().unwrap();
        let ledgers = dir.path().join("ledgers");
        fs::create_dir(&ledgers).unwrap();
        let mut index = ReferenceIndex::open(&dir.path().join("index"), true).unwrap();
        index.replace("one", "o/a", &names(&["piece"])).unwrap();
        index.mark_current(&ledgers).unwrap();
        assert!(index.current(&ledgers).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(10));
        fs::write(ledgers.join("unindexed"), b"new record").unwrap();
        assert!(!index.current(&ledgers).unwrap());
    }

    #[test]
    fn memo_cleanup_is_bounded_to_its_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = ReferenceIndex::open(&dir.path().join("index"), true).unwrap();
        for i in 0..10 { index.replace(&format!("memo/{i}"), "o/a", &names(&[&format!("/view/a/{i}")])).unwrap(); }
        index.replace("memo/other", "o/a", &names(&["/view/b/1"])).unwrap();
        index.replace("checkpoint/x", "", &names(&["/view/a/1"])).unwrap();
        assert!(index.remove_memos("/view/a", 4).is_err());
        assert!(index.remove_memos("/view/a/", 0).is_err());
        assert_eq!(index.remove_memos("/view/a/", 4).unwrap(), 4);
        assert_eq!(index.remove_memos("/view/a/", 100).unwrap(), 6);
        assert_eq!(index.remove_memos("/view/a/", 100).unwrap(), 0);
        assert_eq!(index.lookup("/view/b/1").unwrap(), vec!["memo/other"]);
        assert_eq!(index.lookup("/view/a/1").unwrap(), vec!["checkpoint/x"]);
    }

    #[test]
    fn an_index_built_beside_the_live_one_replaces_it_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index");
        ReferenceIndex::open(&path, true).unwrap().replace("old", "o/a", &names(&["x"])).unwrap();
        let mut next = ReferenceIndex::open_next(&path).unwrap();
        next.replace("new", "o/a", &names(&["x"])).unwrap();
        assert_eq!(ReferenceIndex::open(&path, false).unwrap().lookup("x").unwrap(), vec!["old"], "the live index is untouched until published");
        drop(next);
        publish_next(&path).unwrap();
        assert_eq!(ReferenceIndex::open(&path, false).unwrap().lookup("x").unwrap(), vec!["new"]);
        assert_eq!(levels(&path), 1, "the old index's levels are gone");
        assert!(size(&path).unwrap() > 0);
        let mut next = ReferenceIndex::open_next(&path).unwrap();
        next.replace("abandoned", "o/a", &names(&["y"])).unwrap();
        drop(next);
        discard_next(&path).unwrap();
        assert_eq!(levels(&path), 1);
        assert!(ReferenceIndex::open(&path, false).unwrap().lookup("y").unwrap().is_empty());
    }

    #[test]
    fn the_sqlite_index_it_replaces_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["index.sqlite", "index.sqlite-journal"] { fs::write(dir.path().join(f), b"old").unwrap(); }
        ReferenceIndex::open(&dir.path().join("index"), true).unwrap();
        assert!(!dir.path().join("index.sqlite").exists() && !dir.path().join("index.sqlite-journal").exists());
    }
}
