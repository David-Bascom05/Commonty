//! A checkpoint: the folded cells at a frontier, in pages. Equal states give
//! equal bytes, so any writer can check one against its own batches.
use crate::batch::{Kind, OpRef};
use crate::codec::{Reader, Writer};
use crate::state::{Cells, Key, Value};
use crate::{hash, Hash, LogId};
use std::collections::BTreeMap;

const MAGIC: &[u8; 4] = b"CRC1";
/// A page ends after a record whose id says so: about one record in this many
const PAGE_RECORDS: u16 = 4096;
/// and never holds more than this many cells, or grows past this many bytes by
/// more than one cell: each is an object on a box
const PAGE_MOST: usize = 16384;
const PAGE_BYTES: usize = 4 << 20;

/// How far a checkpoint, or a device, has applied a log
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub count: u64,
    pub last: Hash,
    pub num: u64,
    /// how much those batches took, in bytes
    pub bytes: u64,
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
    pub pages: Vec<Vec<u8>>,
}

fn ends_page(record: &[u8; 16]) -> bool {
    u16::from_le_bytes([record[0], record[1]]) % PAGE_RECORDS == 0
}

pub fn pages(cells: &Cells) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut w = Writer::default();
    let mut held = 0;
    let mut entries = cells.map.iter().peekable();
    while let Some((k, values)) = entries.next() {
        w.bytes(k.table.as_bytes());
        w.raw(&k.record);
        w.bytes(k.field.as_bytes());
        w.bytes(&k.member);
        w.u8(k.kind as u8);
        w.varint(values.len() as u64);
        for v in values {
            w.varint(v.num);
            w.raw(&v.at.log);
            w.varint(v.at.n);
            w.varint(u64::from(v.at.index));
            w.varint(v.time);
            w.bytes(&v.bytes);
        }
        held += 1;
        let last_of_record = entries.peek().is_none_or(|(n, _)| n.record != k.record || n.table != k.table);
        if entries.peek().is_none() || held >= PAGE_MOST || w.0.len() >= PAGE_BYTES || (last_of_record && ends_page(&k.record)) {
            out.push(std::mem::take(&mut w.0));
            held = 0;
        }
    }
    out
}

/// Reads one page into `cells`; false if it is not a page
pub fn read_page(page: &[u8], cells: &mut Cells) -> bool {
    let mut r = Reader(page);
    let mut read = || -> Option<()> {
        while !r.done() {
            let table = cells.name(r.str()?);
            let record = r.array()?;
            let field = cells.name(r.str()?);
            let member = r.bytes()?.to_vec();
            let kind = Kind::from(r.u8()?)?;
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
            if values.is_empty() {
                return None;
            }
            cells.map.insert(Key { table, record, field, member, kind }, values);
        }
        Some(())
    };
    read().is_some()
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
            w.varint(h.bytes);
        }
        w.varint(self.floor.len() as u64);
        for (log, n) in &self.floor {
            w.raw(log);
            w.varint(*n);
        }
        w.varint(self.pages.len() as u64);
        for p in &self.pages {
            w.raw(&hash(p));
        }
        w.0
    }

    pub fn id(&self) -> Hash {
        hash(&self.manifest())
    }

    /// The manifest and every page, as one string of bytes
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes(&self.manifest());
        for p in &self.pages {
            w.bytes(p);
        }
        w.0
    }

    pub fn decode(bytes: &[u8]) -> Option<Checkpoint> {
        let mut outer = Reader(bytes);
        let (mut checkpoint, want) = Checkpoint::decode_manifest(outer.bytes()?)?;
        for want in want {
            let page = outer.bytes()?;
            if hash(page) != want {
                return None;
            }
            checkpoint.pages.push(page.to_vec());
        }
        outer.done().then_some(checkpoint)
    }

    /// A manifest alone: the checkpoint without its pages, and their hashes
    pub fn decode_manifest(manifest: &[u8]) -> Option<(Checkpoint, Vec<Hash>)> {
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
        for _ in 0..r.count(51)? {
            let log = r.array()?;
            let head = Head { count: r.varint()?, last: r.array()?, num: r.varint()?, bytes: r.varint()? };
            frontier.insert(log, head);
        }
        let mut floor = BTreeMap::new();
        for _ in 0..r.count(17)? {
            let log = r.array()?;
            floor.insert(log, r.varint()?);
        }
        let n = r.count(32)?;
        let mut pages = Vec::with_capacity(n);
        for _ in 0..n {
            pages.push(r.array()?);
        }
        r.done().then(|| (Checkpoint { access, after, frontier, floor, pages: Vec::new() }, pages))
    }

    /// The cells its pages hold
    pub fn cells(&self) -> Option<Cells> {
        let mut cells = Cells::default();
        self.pages.iter().all(|p| read_page(p, &mut cells)).then_some(cells)
    }
}
