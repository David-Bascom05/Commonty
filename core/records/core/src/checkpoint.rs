//! A checkpoint: the folded cells at a frontier, as a paged list whose root
//! stands in the manifest. Equal states give equal bytes, so any writer can
//! check one against its own batches, and a change to few cells changes few
//! pages.
use crate::batch::{Kind, OpRef};
use crate::codec::{Reader, Writer};
use crate::state::{Cells, Key, Value};
use crate::{hash, Hash, LogId};
use commonty_storage::lists;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

const MAGIC: &[u8; 4] = b"CRC2";
/// A cell is cut into items of at most this many bytes
const CHUNK: usize = 8 << 10;

/// The pages of a checkpoint's list, by name
pub type Pages = BTreeMap<Hash, Vec<u8>>;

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
    pub pages: Pages,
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

/// Puts the cell a key and its items' bytes make into `cells`; false if they
/// make none
pub fn read_cell(key: &[u8], bytes: &[u8], cells: &mut Cells) -> bool {
    let mut read = || -> Option<()> {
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
        let table = cells.name(&table);
        let field = cells.name(&field);
        cells.map.insert(Key { table, record, field, member, kind }, values);
        Some(())
    };
    read().is_some()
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
            return Ok(Some(page.clone()));
        }
        let Some(page) = (self.fetch.borrow_mut())(name).filter(|p| hash(p) == *name) else { return Ok(None) };
        self.pages.borrow_mut().insert(*name, page.clone());
        Ok(Some(page))
    }
    fn put(&mut self, name: &Hash, bytes: &[u8]) -> io::Result<()> {
        self.pages.get_mut().insert(*name, bytes.to_vec());
        Ok(())
    }
}

/// The list of `cells`: its root and pages. The same cells give the same,
/// whoever builds it. None where one is past what a list takes
pub fn tree(cells: &Cells, keys: &lists::Keys) -> Option<(Vec<u8>, Pages)> {
    let mut none = |_: &Hash| None;
    let mut held = Held { pages: RefCell::default(), fetch: RefCell::new(&mut none) };
    let root = lists::Root::of(Some(keys), cells.map.iter().flat_map(|(k, v)| items(k, v)), &mut held).ok()?;
    Some((root.encode(), held.pages.into_inner()))
}

/// Reads the whole list under `root`, taking each page from `fetch`: the cells
/// and every page. None if any of it cannot be had or does not check out
pub fn gather(root: &[u8], keys: &lists::Keys, mut fetch: impl FnMut(&Hash) -> Option<Vec<u8>>) -> Option<(Cells, Pages)> {
    let root = lists::Root::decode(root).ok()?;
    let held = Held { pages: RefCell::default(), fetch: RefCell::new(&mut fetch) };
    let mut cells = Cells::default();
    let (mut key, mut bytes, mut next, mut good) = (Vec::new(), Vec::new(), 0u32, true);
    root.each(Some(keys), &held, &mut |item, value| {
        let Some(at) = item.len().checked_sub(4) else {
            good = false;
            return;
        };
        let (cell, chunk) = item.split_at(at);
        if cell != key.as_slice() {
            good &= key.is_empty() || read_cell(&key, &bytes, &mut cells);
            key = cell.to_vec();
            bytes.clear();
            next = 0;
        }
        good &= chunk == next.to_be_bytes();
        next = next.wrapping_add(1);
        bytes.extend_from_slice(&value.bytes);
    })
    .ok()?;
    good &= key.is_empty() || read_cell(&key, &bytes, &mut cells);
    good.then(|| (cells, held.pages.into_inner()))
}

/// The names of the pages under `root`, without reading the leaves
pub fn page_names(root: &[u8], keys: &lists::Keys, mut fetch: impl FnMut(&Hash) -> Option<Vec<u8>>) -> Option<BTreeSet<Hash>> {
    let root = lists::Root::decode(root).ok()?;
    let held = Held { pages: RefCell::default(), fetch: RefCell::new(&mut fetch) };
    root.pages(Some(keys), &held).ok()
}

/// One cell's values, a page a level: none if it has none
pub fn cell(root: &[u8], keys: &lists::Keys, pages: &Pages, key: &Key) -> Option<Vec<Value>> {
    let root = lists::Root::decode(root).ok()?;
    let mut fetch = |name: &Hash| pages.get(name).cloned();
    let held = Held { pages: RefCell::default(), fetch: RefCell::new(&mut fetch) };
    let at = list_key(key);
    let mut bytes = Vec::new();
    for chunk in 0u32.. {
        match root.get(Some(keys), &[at.as_slice(), &chunk.to_be_bytes()].concat(), &held).ok()? {
            Some(v) => bytes.extend(v.bytes),
            None => break,
        }
    }
    let mut cells = Cells::default();
    read_cell(&at, &bytes, &mut cells).then(|| cells.map.pop_first().map(|x| x.1))?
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
        for _ in 0..outer.count(1)? {
            let page = outer.bytes()?;
            checkpoint.pages.insert(hash(page), page.to_vec());
        }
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
        r.done().then_some(Checkpoint { access, after, frontier, floor, root, pages: Pages::new() })
    }

    /// The cells its pages hold; none if a page is lacking or wrong
    pub fn cells(&self, keys: &lists::Keys) -> Option<Cells> {
        if self.root.is_empty() {
            return Some(Cells::default());
        }
        gather(&self.root, keys, |name| self.pages.get(name).cloned()).map(|x| x.0)
    }
}
