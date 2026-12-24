//! A checkpoint: the folded cells at a frontier, as a paged list whose root
//! stands in the manifest. Equal states give equal bytes, so any writer can
//! check one against its own batches, and a change to few cells changes few
//! pages.
use crate::batch::{Kind, OpRef};
use crate::codec::{Reader, Writer};
use crate::state::{Cells, Key, Value};
use crate::{hash, Hash, LogId, RecordId};
use commonty_storage::lists;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};

const MAGIC: &[u8; 4] = b"CRC2";
/// A cell is cut into items of at most this many bytes
const CHUNK: usize = 8 << 10;

/// The pages of a checkpoint's list, by name
pub type Pages = BTreeMap<Hash, Arc<[u8]>>;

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
    pub pages: Arc<Pages>,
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
    let n = r.count(21)?;
    let mut values = Vec::with_capacity(n);
    for _ in 0..n {
        let num = r.varint()?;
        let log = r.array()?;
        let n = r.varint()?;
        let index = u32::try_from(r.varint()?).ok()?;
        let time = r.varint()?;
        let bytes = r.bytes()?.to_vec();
        values.push(Value { num, at: OpRef { log, n, index }, time, bytes });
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

/// The list's pages in memory, asking for one not yet here
struct Held<'a> {
    pages: RefCell<Pages>,
    fetch: RefCell<Fetch<'a>>,
}

impl lists::Pages for Held<'_> {
    fn get(&self, name: &Hash) -> io::Result<Option<Vec<u8>>> {
        if let Some(page) = self.pages.borrow().get(name) {
            return Ok(Some(page.to_vec()));
        }
        let Some(page) = (self.fetch.borrow_mut())(name).filter(|p| hash(p) == *name) else { return Ok(None) };
        self.pages.borrow_mut().insert(*name, page.as_slice().into());
        Ok(Some(page))
    }
    fn put(&mut self, name: &Hash, bytes: &[u8]) -> io::Result<()> {
        self.pages.get_mut().insert(*name, bytes.into());
        Ok(())
    }
}

/// The most opened pages a base keeps to hand
const KEPT: usize = 64;

/// A checkpoint's list, read a page at a time as cells are asked for. Every
/// cell of it was read once when it was taken, so none can fail to read now.
pub(crate) struct Base {
    root: lists::Root,
    keys: lists::Keys,
    pages: Arc<Pages>,
    opened: Mutex<BTreeMap<Hash, Arc<lists::Page>>>,
    names: Mutex<BTreeSet<Arc<str>>>,
}

impl lists::Pages for Base {
    fn get(&self, name: &Hash) -> io::Result<Option<Vec<u8>>> {
        Ok(self.pages.get(name).map(|p| p.to_vec()))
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
        debug_assert!(read.is_ok(), "a page read before does not read");
        if !stopped && !cell.is_empty() {
            give(&cell, &bytes);
        }
    }

    /// The items of one cell, joined: none if it has none
    fn bytes(&self, at: &[u8]) -> Option<(Vec<u8>, u32)> {
        let mut bytes = Vec::new();
        let mut chunks = 0u32;
        while let Ok(Some(v)) = self.root.get(Some(&self.keys), &[at, &chunks.to_be_bytes()].concat(), self) {
            bytes.extend(v.bytes);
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

/// The list of `cells`: its root and pages. The same cells give the same,
/// whoever builds it and from whatever base. None where one is past what a
/// list takes
pub fn tree(cells: &Cells, keys: &lists::Keys) -> Option<(Vec<u8>, Arc<Pages>)> {
    let mut none = |_: &Hash| None;
    let Some(base) = cells.base() else {
        let mut held = Held { pages: RefCell::default(), fetch: RefCell::new(&mut none) };
        let mut all = Vec::new();
        cells.each(|k, v| all.extend(items(k, v)));
        let root = lists::Root::of(Some(keys), all, &mut held).ok()?;
        return Some((root.encode(), Arc::new(held.pages.into_inner())));
    };
    // the base's list, changed where the cells were
    let mut held = Held { pages: RefCell::new((*base.pages).clone()), fetch: RefCell::new(&mut none) };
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
    root.change(Some(keys), changes, &mut held).ok()?;
    root.flush(Some(keys), &mut held).ok()?;
    let used = root.pages(Some(keys), &held).ok()?;
    let mut pages = held.pages.into_inner();
    pages.retain(|name, _| used.contains(name));
    Some((root.encode(), Arc::new(pages)))
}

/// Reads the whole list under `root`, taking each page from `fetch`: every
/// page. None if any of it cannot be had or does not check out
pub fn gather(root: &[u8], keys: &lists::Keys, mut fetch: impl FnMut(&Hash) -> Option<Vec<u8>>) -> Option<Pages> {
    let root = lists::Root::decode(root).ok()?;
    let held = Held { pages: RefCell::default(), fetch: RefCell::new(&mut fetch) };
    let (mut cell, mut bytes, mut next, mut good) = (Vec::new(), Vec::new(), 0u32, true);
    root.each(Some(keys), &held, &mut |item, value| {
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
    })
    .ok()?;
    good &= cell.is_empty() || read_cell(&cell, &bytes);
    good.then(|| held.pages.into_inner())
}

/// The names of the pages under `root`, without reading the leaves
pub fn page_names(root: &[u8], keys: &lists::Keys, mut fetch: impl FnMut(&Hash) -> Option<Vec<u8>>) -> Option<BTreeSet<Hash>> {
    let root = lists::Root::decode(root).ok()?;
    let held = Held { pages: RefCell::default(), fetch: RefCell::new(&mut fetch) };
    root.pages(Some(keys), &held).ok()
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

    /// The manifest and every page, as one string of bytes
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes(&self.manifest());
        w.varint(self.pages.len() as u64);
        for p in self.pages.values() {
            w.bytes(p);
        }
        w.0
    }

    pub fn decode(bytes: &[u8]) -> Option<Checkpoint> {
        let mut outer = Reader(bytes);
        let mut checkpoint = Checkpoint::decode_manifest(outer.bytes()?)?;
        let mut pages = Pages::new();
        for _ in 0..outer.count(1)? {
            let page = outer.bytes()?;
            pages.insert(hash(page), page.into());
        }
        checkpoint.pages = Arc::new(pages);
        outer.done().then_some(checkpoint)
    }

    /// A manifest alone: the checkpoint without its pages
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
        r.done().then_some(Checkpoint { access, after, frontier, floor, root, pages: Arc::default() })
    }

    /// The cells its pages hold, read as they are asked for; none if a page is
    /// lacking or wrong
    pub fn cells(&self, keys: &lists::Keys) -> Option<Cells> {
        if self.root.is_empty() {
            return Some(Cells::default());
        }
        gather(&self.root, keys, |name| self.pages.get(name).map(|p| p.to_vec()))?;
        Some(self.cells_checked(keys))
    }

    /// The same for a checkpoint whose cells were all read when it was taken
    pub(crate) fn cells_checked(&self, keys: &lists::Keys) -> Cells {
        match lists::Root::decode(&self.root) {
            Ok(root) => Cells::of_base(Arc::new(Base { root, keys: keys.clone(), pages: self.pages.clone(), opened: Mutex::default(), names: Mutex::default() })),
            Err(_) => Cells::default(),
        }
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
                    let op = Op { table: "t".into(), record: [record as u8; 16], field: field.to_string(), member: Vec::new(), kind: Kind::Both, time: i, creates: false, value, replaces };
                    ats.insert((record, field), at);
                    held.apply(&op, step * 1000 + i, at);
                    all.apply(&op, step * 1000 + i, at);
                }
                assert!(held == all, "round {round} step {step}");
                let (root, pages) = tree(&held, &keys).unwrap();
                assert_eq!((&root, &pages), (&tree(&all, &keys).unwrap().0, &tree(&all, &keys).unwrap().1), "round {round} step {step}");
                if next(3) != 0 {
                    let cp = Checkpoint { access: 0, after: None, frontier: Frontier::new(), floor: BTreeMap::new(), root, pages };
                    held = cp.cells(&keys).unwrap();
                }
            }
        }
    }
}
