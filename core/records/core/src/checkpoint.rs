//! A checkpoint: the folded cells at a frontier, as a paged list whose root
//! stands in the manifest. Equal states give equal bytes, so any writer can
//! check one against its own batches, and a change to few cells changes few
//! pages.
use crate::batch::{Extra, Kind, OpRef};
use crate::codec::{Reader, Writer};
use crate::state::{Cells, Key, Value};
use crate::{hash, Hash, LogId, RecordId};
use commonty_storage::lists;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const MAGIC: &[u8; 4] = b"CRC2";
/// A cell is cut into items of at most this many bytes
const CHUNK: usize = 8 << 10;

/// Where a device keeps the pages of its lists, out of memory: by name, each
/// sealed. A page is put and synced before the journal names it.
pub trait PageStore: Send + Sync {
    fn get(&self, name: &Hash) -> io::Result<Option<Vec<u8>>>;
    /// Keeps `bytes`, again if what is held under `name` is not them
    fn put(&self, name: &Hash, bytes: &[u8]) -> io::Result<()>;
    fn sync(&self) -> io::Result<()>;
    /// How many bytes it takes
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Lets go of every page `keep` does not want; it may keep more
    fn retain(&self, keep: &dyn Fn(&Hash) -> bool) -> io::Result<()>;
}

/// Pages in memory, for a disk that is
#[derive(Default)]
pub struct MemPages(Mutex<BTreeMap<Hash, Vec<u8>>>);

impl MemPages {
    fn held(&self) -> std::sync::MutexGuard<'_, BTreeMap<Hash, Vec<u8>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl PageStore for MemPages {
    fn get(&self, name: &Hash) -> io::Result<Option<Vec<u8>>> {
        Ok(self.held().get(name).cloned())
    }
    fn put(&self, name: &Hash, bytes: &[u8]) -> io::Result<()> {
        self.held().insert(*name, bytes.to_vec());
        Ok(())
    }
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
    fn len(&self) -> u64 {
        self.held().values().map(|p| p.len() as u64).sum()
    }
    fn retain(&self, keep: &dyn Fn(&Hash) -> bool) -> io::Result<()> {
        self.held().retain(|name, _| keep(name));
        Ok(())
    }
}

/// How far a checkpoint, or a device, has applied a log
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub count: u64,
    pub last: Hash,
    pub num: u64,
}

pub type Frontier = BTreeMap<LogId, Head>;

pub fn count(f: &Frontier, log: &LogId) -> u64 {
    f.get(log).map_or(0, |h| h.count)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checkpoint {
    pub access: u64,
    /// the settled checkpoint this one was made over
    pub after: Option<Hash>,
    pub frontier: Frontier,
    /// what a batch must have seen: what was forgotten lies under it
    pub floor: BTreeMap<LogId, u64>,
    /// the root of the paged list of the cells (`commonty_storage::lists`)
    pub root: Vec<u8>,
}

/// Bytes that keep their order when more follows them
fn part(out: &mut Vec<u8>, bytes: &[u8]) {
    for &b in bytes {
        out.push(b);
        if b == 0 {
            out.push(0xff);
        }
    }
    out.extend([0, 0]);
}

fn take_part(key: &mut &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        match *key {
            [0, 0, rest @ ..] => {
                *key = rest;
                return Some(out);
            }
            [0, 0xff, rest @ ..] => {
                out.push(0);
                *key = rest;
            }
            [b, rest @ ..] if *b != 0 => {
                out.push(*b);
                *key = rest;
            }
            _ => return None,
        }
    }
}

/// A cell's key in the list, in the order of [`Key`]
fn list_key(k: &Key) -> Vec<u8> {
    let mut out = Vec::new();
    part(&mut out, k.table.as_bytes());
    out.extend(k.record);
    part(&mut out, k.field.as_bytes());
    part(&mut out, &k.member);
    out.push(k.kind as u8);
    out
}

/// A cell as the items that hold it
fn items(k: &Key, values: &[Value]) -> impl Iterator<Item = (Vec<u8>, lists::Value)> {
    let mut w = Writer::default();
    w.varint(values.len() as u64);
    for v in values {
        w.varint(v.num);
        w.raw(&v.at.log);
        w.varint(v.at.n);
        w.varint(u64::from(v.at.index));
        w.varint(v.time);
        w.bytes(&v.bytes);
        w.bytes(&v.extra.as_ref().map_or_else(Vec::new, |e| e.encode()));
    }
    let key = list_key(k);
    let chunks: Vec<Vec<u8>> = w.0.chunks(CHUNK).map(<[u8]>::to_vec).collect();
    chunks.into_iter().enumerate().map(move |(i, bytes)| ([key.as_slice(), &(i as u32).to_be_bytes()].concat(), lists::Value { kind: 0, bytes }))
}

/// The cell a key and its items' bytes make, taking its names through `name`
fn read_cell_with(key: &[u8], bytes: &[u8], name: &mut dyn FnMut(&str) -> Arc<str>) -> Option<(Key, Vec<Value>)> {
    let mut key = key;
    let table = String::from_utf8(take_part(&mut key)?).ok()?;
    let record = key.get(..16)?.try_into().ok()?;
    key = &key[16..];
    let field = String::from_utf8(take_part(&mut key)?).ok()?;
    let member = take_part(&mut key)?;
    let [kind] = key else { return None };
    let kind = Kind::from(*kind)?;
    let mut r = Reader(bytes);
    let n = r.count(22)?;
    let mut values = Vec::with_capacity(n);
    for _ in 0..n {
        let num = r.varint()?;
        let log = r.array()?;
        let n = r.varint()?;
        let index = u32::try_from(r.varint()?).ok()?;
        let time = r.varint()?;
        let bytes = r.bytes()?.to_vec();
        let extra = match r.bytes()? {
            [] => None,
            some => Some(Box::new(Extra::decode(some)?)),
        };
        values.push(Value { num, at: OpRef { log, n, index }, time, bytes, extra });
    }
    if values.is_empty() || !r.done() {
        return None;
    }
    Some((Key { table: name(&table), record, field: name(&field), member, kind }, values))
}

/// Whether a key and its items' bytes make a cell
pub fn read_cell(key: &[u8], bytes: &[u8]) -> bool {
    read_cell_with(key, bytes, &mut |n| n.into()).is_some()
}

/// Where a page not here yet comes from
type Fetch<'a> = &'a mut dyn FnMut(&Hash) -> Option<Vec<u8>>;

/// The list's pages in a store, asking `fetch` for one it lacks
struct Stored<'a> {
    store: &'a dyn PageStore,
    fetch: RefCell<Option<Fetch<'a>>>,
}

impl<'a> Stored<'a> {
    fn new(store: &'a dyn PageStore) -> Stored<'a> {
        Stored { store, fetch: RefCell::new(None) }
    }
}

/// A page as it was named, or none
fn whole(store: &dyn PageStore, name: &Hash) -> io::Result<Option<Vec<u8>>> {
    Ok(store.get(name)?.filter(|p| hash(p) == *name))
}

impl lists::Pages for Stored<'_> {
    fn get(&self, name: &Hash) -> io::Result<Option<Vec<u8>>> {
        if let Some(page) = whole(self.store, name)? {
            return Ok(Some(page));
        }
        let mut fetch = self.fetch.borrow_mut();
        let Some(page) = fetch.as_mut().and_then(|f| f(name)).filter(|p| hash(p) == *name) else { return Ok(None) };
        self.store.put(name, &page)?;
        Ok(Some(page))
    }
    fn put(&mut self, name: &Hash, bytes: &[u8]) -> io::Result<()> {
        self.store.put(name, bytes)
    }
}

/// The most opened pages a base keeps to hand
const KEPT: usize = 64;

/// A checkpoint's list, read a page at a time as cells are asked for. Every
/// cell of it was read once when it was taken. A page that fails to read
/// since is never taken for an empty one: `failed` says so, and whoever holds
/// it confirms nothing more.
pub(crate) struct Base {
    root: lists::Root,
    keys: lists::Keys,
    pages: Arc<dyn PageStore>,
    failed: Arc<AtomicBool>,
    opened: Mutex<BTreeMap<Hash, Arc<lists::Page>>>,
    names: Mutex<BTreeSet<Arc<str>>>,
}

impl lists::Pages for Base {
    fn get(&self, name: &Hash) -> io::Result<Option<Vec<u8>>> {
        let page = whole(&*self.pages, name);
        if !matches!(page, Ok(Some(_))) {
            self.failed.store(true, Ordering::Relaxed);
        }
        page
    }
    fn put(&mut self, _: &Hash, _: &[u8]) -> io::Result<()> {
        Err(io::Error::other("a base is only read"))
    }
    fn kept(&self, name: &Hash) -> Option<Arc<lists::Page>> {
        self.opened.lock().ok()?.get(name).cloned()
    }
    fn keep(&self, name: &Hash, page: Arc<lists::Page>) {
        if let Ok(mut opened) = self.opened.lock() {
            if opened.len() >= KEPT {
                opened.clear();
            }
            opened.insert(*name, page);
        }
    }
}

impl Base {
    pub(crate) fn root(&self) -> Vec<u8> {
        self.root.encode()
    }

    fn name(&self, name: &str) -> Arc<str> {
        let Ok(mut names) = self.names.lock() else { return name.into() };
        if let Some(n) = names.get(name) {
            return n.clone();
        }
        let n: Arc<str> = name.into();
        names.insert(n.clone());
        n
    }

    /// The cells from the first of `record` on, or all of them, until `f` says
    /// to stop
    pub(crate) fn scan(&self, record: Option<(&str, &RecordId)>, f: &mut dyn FnMut(Key, Vec<Value>) -> bool) {
        let from = record.map_or_else(Vec::new, |(table, record)| {
            let mut from = Vec::new();
            part(&mut from, table.as_bytes());
            from.extend(record);
            from
        });
        let (mut cell, mut bytes, mut stopped) = (Vec::new(), Vec::new(), false);
        let mut give = |cell: &[u8], bytes: &[u8]| read_cell_with(cell, bytes, &mut |n| self.name(n)).is_none_or(|(k, v)| f(k, v));
        let read = self.root.scan(Some(&self.keys), &from, self, &mut |item, value| {
            let Some((of, _)) = item.split_last_chunk::<4>() else { return true };
            if of != cell.as_slice() {
                stopped = !cell.is_empty() && !give(&cell, &bytes);
                cell = of.to_vec();
                bytes.clear();
            }
            bytes.extend_from_slice(&value.bytes);
            !stopped
        });
        if read.is_err() {
            self.failed.store(true, Ordering::Relaxed);
        }
        if !stopped && !cell.is_empty() {
            give(&cell, &bytes);
        }
    }

    /// The items of one cell, joined: none if it has none
    fn bytes(&self, at: &[u8]) -> Option<(Vec<u8>, u32)> {
        let mut bytes = Vec::new();
        let mut chunks = 0u32;
        loop {
            match self.root.get(Some(&self.keys), &[at, &chunks.to_be_bytes()].concat(), self) {
                Ok(Some(v)) => bytes.extend(v.bytes),
                Ok(None) => break,
                Err(_) => {
                    self.failed.store(true, Ordering::Relaxed);
                    return None;
                }
            }
            chunks += 1;
        }
        (chunks > 0).then_some((bytes, chunks))
    }

    pub(crate) fn get(&self, key: &Key) -> Option<Vec<Value>> {
        let at = list_key(key);
        let (bytes, _) = self.bytes(&at)?;
        read_cell_with(&at, &bytes, &mut |n| self.name(n)).map(|x| x.1)
    }
}

/// The list of `cells`: its root, its pages put into `store`. The same cells
/// give the same, whoever builds it and from whatever base. None where one is
/// past what a list takes or a page fails
pub fn tree(cells: &Cells, keys: &lists::Keys, store: &dyn PageStore) -> Option<Vec<u8>> {
    let mut held = Stored::new(store);
    let Some(base) = cells.base() else {
        let mut all = Vec::new();
        cells.each(|k, v| all.extend(items(k, v)));
        return Some(lists::Root::of(Some(keys), all, &mut held).ok()?.encode());
    };
    // the base's list, changed where the cells were; its pages brought over if
    // they are kept elsewhere
    let mut from = |name: &Hash| base.pages.get(name).ok().flatten();
    held.fetch = RefCell::new(Some(&mut from));
    let mut root = base.root.clone();
    let mut changes = lists::Changes::new();
    for (key, values) in cells.changed() {
        let at = list_key(key);
        let mut new = 0;
        if !values.is_empty() {
            for (item, value) in items(key, values) {
                changes.insert(item, Some(value));
                new += 1;
            }
        }
        for chunk in new..base.bytes(&at).map_or(0, |x| x.1) {
            changes.insert([at.as_slice(), &chunk.to_be_bytes()].concat(), None);
        }
    }
    if base.failed.load(Ordering::Relaxed) {
        return None;
    }
    root.change(Some(keys), changes, &mut held).ok()?;
    root.flush(Some(keys), &mut held).ok()?;
    Some(root.encode())
}

/// Reads the whole list under `root` into `store`, taking from `fetch` each
/// page it lacks. False if any of it cannot be had or does not check out
pub fn gather<'a>(root: &[u8], keys: &lists::Keys, store: &'a dyn PageStore, fetch: Option<Fetch<'a>>) -> bool {
    let Ok(root) = lists::Root::decode(root) else { return false };
    let held = Stored { store, fetch: RefCell::new(fetch) };
    let (mut cell, mut bytes, mut next, mut good) = (Vec::new(), Vec::new(), 0u32, true);
    let read = root.each(Some(keys), &held, &mut |item, value| {
        let Some((of, chunk)) = item.split_last_chunk::<4>() else {
            good = false;
            return;
        };
        if of != cell.as_slice() {
            good &= cell.is_empty() || read_cell(&cell, &bytes);
            cell = of.to_vec();
            bytes.clear();
            next = 0;
        }
        good &= *chunk == next.to_be_bytes();
        next = next.wrapping_add(1);
        bytes.extend_from_slice(&value.bytes);
    });
    read.is_ok() && good && (cell.is_empty() || read_cell(&cell, &bytes))
}

/// The names of the pages under `root`, without reading the leaves
pub fn page_names<'a>(root: &[u8], keys: &lists::Keys, store: &'a dyn PageStore, fetch: Option<Fetch<'a>>) -> Option<BTreeSet<Hash>> {
    if root.is_empty() {
        return Some(BTreeSet::new());
    }
    let root = lists::Root::decode(root).ok()?;
    let held = Stored { store, fetch: RefCell::new(fetch) };
    root.pages(Some(keys), &held).ok()
}

/// The cells of the list under `root`, read from `store` as they are asked
/// for. For a list [`gather`] has read, or [`tree`] made
pub(crate) fn cells_of(root: &[u8], keys: &lists::Keys, store: &Arc<dyn PageStore>, failed: &Arc<AtomicBool>) -> Cells {
    if root.is_empty() {
        return Cells::default();
    }
    match lists::Root::decode(root) {
        Ok(root) => Cells::of_base(Arc::new(Base { root, keys: keys.clone(), pages: store.clone(), failed: failed.clone(), opened: Mutex::default(), names: Mutex::default() })),
        Err(_) => {
            failed.store(true, Ordering::Relaxed);
            Cells::default()
        }
    }
}

impl Checkpoint {
    /// The bytes that name it: everything but the pages, which go by hash
    pub fn manifest(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.varint(self.access);
        match &self.after {
            Some(a) => {
                w.u8(1);
                w.raw(a);
            }
            None => w.u8(0),
        }
        w.varint(self.frontier.len() as u64);
        for (log, h) in &self.frontier {
            w.raw(log);
            w.varint(h.count);
            w.raw(&h.last);
            w.varint(h.num);
        }
        w.varint(self.floor.len() as u64);
        for (log, n) in &self.floor {
            w.raw(log);
            w.varint(*n);
        }
        w.bytes(&self.root);
        w.0
    }

    pub fn id(&self) -> Hash {
        hash(&self.manifest())
    }

    /// The checkpoint a manifest names
    pub fn decode_manifest(manifest: &[u8]) -> Option<Checkpoint> {
        let mut r = Reader(manifest);
        if r.raw(4)? != MAGIC {
            return None;
        }
        let access = r.varint()?;
        let after = match r.u8()? {
            0 => None,
            1 => Some(r.array()?),
            _ => return None,
        };
        let mut frontier = Frontier::new();
        for _ in 0..r.count(50)? {
            let log = r.array()?;
            let head = Head { count: r.varint()?, last: r.array()?, num: r.varint()? };
            frontier.insert(log, head);
        }
        let mut floor = BTreeMap::new();
        for _ in 0..r.count(17)? {
            let log = r.array()?;
            floor.insert(log, r.varint()?);
        }
        let root = r.bytes()?.to_vec();
        r.done().then_some(Checkpoint { access, after, frontier, floor, root })
    }

    /// The cells its pages in `store` hold, read as they are asked for; none
    /// if a page is lacking or wrong
    pub fn cells(&self, keys: &lists::Keys, store: &Arc<dyn PageStore>) -> Option<Cells> {
        if !self.root.is_empty() && !gather(&self.root, keys, &**store, None) {
            return None;
        }
        Some(cells_of(&self.root, keys, store, &Arc::default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch::Op;

    /// A checkpoint made from a base and its changes is the one made from all
    /// the cells: any device agrees with any other, whatever each holds
    #[test]
    fn a_base_changed_gives_the_same_list() {
        let keys = lists::Keys { seal: [3; 32], cut: [4; 32] };
        let mut seed = 0x9e37_79b9_u64;
        let mut next = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let store: Arc<dyn PageStore> = Arc::new(MemPages::default());
        for round in 0..20 {
            let (mut held, mut all) = (Cells::default(), Cells::default());
            let mut ats: BTreeMap<(u64, u64), OpRef> = BTreeMap::new();
            for step in 0..6 {
                for i in 0..next(400) {
                    let (record, field) = (next(150), next(3));
                    let at = OpRef { log: [1; 16], n: step, index: i as u32 };
                    let gone = next(5) == 0;
                    // some values are cut into pieces, and shrink again
                    let len = if next(40) == 0 { 30_000 } else { next(60) };
                    let replaces = ats.get(&(record, field)).copied().into_iter().collect();
                    let value = (!gone).then(|| vec![i as u8; len as usize]);
                    let op = Op { table: "t".into(), record: [record as u8; 16], field: field.to_string(), member: Vec::new(), kind: Kind::Both, time: i, creates: false, value, replaces, extra: None };
                    ats.insert((record, field), at);
                    held.apply(&op, step * 1000 + i, at);
                    all.apply(&op, step * 1000 + i, at);
                }
                assert!(held == all, "round {round} step {step}");
                let root = tree(&held, &keys, &*store).unwrap();
                assert_eq!(root, tree(&all, &keys, &*store).unwrap(), "round {round} step {step}");
                if next(3) != 0 {
                    let cp = Checkpoint { access: 0, after: None, frontier: Frontier::new(), floor: BTreeMap::new(), root };
                    held = cp.cells(&keys, &store).unwrap();
                }
            }
        }
    }
}
