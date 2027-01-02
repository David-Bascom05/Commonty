//! A batch: what one writer appends to its log in one step.
use crate::codec::{padded, Reader, Writer};
use crate::{Hash, LogId, RecordId};

const MAGIC: &[u8; 4] = b"CRB1";
/// The most a batch's plain bytes may be
pub const MOST_BATCH: usize = 4 << 20;
/// A table's or a field's name, and a set member: short, so that a cell's key
/// fits a page
pub const MOST_NAME: usize = 64;
pub const MOST_MEMBER: usize = 256;
pub use commonty_records_rules::MOST_STEP;

/// How a cell's writes merge (docs/design/records.md, Records and fields)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// the greatest stamp wins
    Latest = 0,
    /// every value no write has replaced
    Both = 1,
    /// as `Both`, shown by the writer's time
    Newest = 2,
    /// one member of a set, the member naming the cell
    Member = 3,
    /// one writer's running total, the member naming the writer
    Counter = 4,
}

impl Kind {
    pub fn from(b: u8) -> Option<Kind> {
        [Kind::Latest, Kind::Both, Kind::Newest, Kind::Member, Kind::Counter].get(usize::from(b)).copied()
    }
    /// Whether a write replaces the values its writer saw
    pub fn replaces(self) -> bool {
        matches!(self, Kind::Both | Kind::Newest | Kind::Member)
    }
}

/// One write of one batch
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OpRef {
    pub log: LogId,
    pub n: u64,
    pub index: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Op {
    pub table: String,
    pub record: RecordId,
    pub field: String,
    pub member: Vec<u8>,
    pub kind: Kind,
    /// the writer's clock, read only to order `Newest` values written apart
    pub time: u64,
    /// the record did not exist where this was written
    pub creates: bool,
    /// none: only removes what it replaces
    pub value: Option<Vec<u8>>,
    pub replaces: Vec<OpRef>,
    /// what only few changes carry
    pub extra: Option<Box<Extra>>,
}

/// The stamp of a write: its batch's number, and its place
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub num: u64,
    pub at: OpRef,
}

/// What a change may carry besides: items of a tag and bytes, in the order of
/// their tags (docs/design/records.md, What a change may carry besides)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extra {
    /// the write this repeats, as a deleted record is brought back: it counts by
    /// that one's order, so what a person wrote after that one stands
    pub first: Option<Stamp>,
    /// items this version does not know, kept as they came
    pub unknown: Vec<(u64, Vec<u8>)>,
}

const FIRST: u64 = 1;

impl Extra {
    pub fn encode(&self) -> Vec<u8> {
        let mut items: Vec<(u64, Vec<u8>)> = self.unknown.clone();
        if let Some(f) = &self.first {
            let mut w = Writer::default();
            w.varint(f.num);
            w.raw(&f.at.log);
            w.varint(f.at.n);
            w.varint(u64::from(f.at.index));
            items.push((FIRST, w.0));
        }
        items.sort_by_key(|i| i.0);
        let mut w = Writer::default();
        for (tag, bytes) in &items {
            w.varint(*tag);
            w.bytes(bytes);
        }
        w.0
    }

    /// None if these are not items in the order of their tags, each once
    pub fn decode(bytes: &[u8]) -> Option<Extra> {
        let mut r = Reader(bytes);
        let mut out = Extra::default();
        let mut last = None;
        while !r.done() {
            let tag = r.varint()?;
            if last.is_some_and(|l| l >= tag) {
                return None;
            }
            last = Some(tag);
            let item = r.bytes()?;
            if tag != FIRST {
                out.unknown.push((tag, item.to_vec()));
                continue;
            }
            let mut r = Reader(item);
            let num = r.varint()?;
            let at = OpRef { log: r.array()?, n: r.varint()?, index: u32::try_from(r.varint()?).ok()? };
            if !r.done() {
                return None;
            }
            out.first = Some(Stamp { num, at });
        }
        last.map(|_| out)
    }
}

impl Op {
    /// The write this one repeats
    pub fn first(&self) -> Option<Stamp> {
        self.extra.as_ref()?.first
    }

    /// Whether this is a count that is not `log`'s to write: a log counts only
    /// under names that begin with its own, so nobody writes over another's
    pub fn anothers_count(&self, log: &LogId) -> bool {
        self.kind == Kind::Counter && !self.member.starts_with(log)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    pub log: LogId,
    pub n: u64,
    /// one past the greatest its writer saw: the order of its writes
    pub num: u64,
    /// the hash of batch `n - 1`; zero for the first
    pub prev: Hash,
    /// how many batches of each other log its writer had applied, by log
    pub seen: Vec<(LogId, u64)>,
    /// agreement to a checkpoint
    pub ack: Option<Hash>,
    pub ops: Vec<Op>,
}

impl Batch {
    /// How many batches of `log` the writer had applied when writing this one
    pub fn saw(&self, log: &LogId) -> u64 {
        if *log == self.log {
            return self.n;
        }
        self.seen.binary_search_by_key(log, |s| s.0).map_or(0, |i| self.seen[i].1)
    }

    /// The plain bytes, padded to their Padmé length
    pub fn encode(&self) -> Vec<u8> {
        let mut names: Vec<&str> = self.ops.iter().flat_map(|o| [o.table.as_str(), o.field.as_str()]).collect();
        names.sort_unstable();
        names.dedup();
        let index = |name: &str| names.binary_search(&name).unwrap_or(0) as u64;
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.raw(&self.log);
        w.varint(self.n);
        w.varint(self.num);
        w.raw(&self.prev);
        w.varint(self.seen.len() as u64);
        for (log, count) in &self.seen {
            w.raw(log);
            w.varint(*count);
        }
        match &self.ack {
            Some(a) => {
                w.u8(1);
                w.raw(a);
            }
            None => w.u8(0),
        }
        w.varint(names.len() as u64);
        for n in &names {
            w.bytes(n.as_bytes());
        }
        w.varint(self.ops.len() as u64);
        for o in &self.ops {
            w.varint(index(&o.table));
            w.raw(&o.record);
            w.varint(index(&o.field));
            w.u8(o.kind as u8);
            w.bytes(&o.member);
            w.varint(o.time);
            w.u8(u8::from(o.value.is_some()) | u8::from(o.creates) << 1 | u8::from(o.extra.is_some()) << 2);
            if let Some(v) = &o.value {
                w.bytes(v);
            }
            w.varint(o.replaces.len() as u64);
            for r in &o.replaces {
                w.raw(&r.log);
                w.varint(r.n);
                w.varint(u64::from(r.index));
            }
            if let Some(e) = &o.extra {
                w.bytes(&e.encode());
            }
        }
        let len = padded(w.0.len());
        w.0.resize(len, 0);
        w.0
    }

    pub fn decode(bytes: &[u8]) -> Option<Batch> {
        if bytes.len() > MOST_BATCH {
            return None;
        }
        let mut r = Reader(bytes);
        if r.raw(4)? != MAGIC {
            return None;
        }
        let log = r.array()?;
        let n = r.varint()?;
        let num = r.varint()?;
        let prev = r.array()?;
        let count = r.count(17)?;
        let mut seen: Vec<(LogId, u64)> = Vec::with_capacity(count);
        for _ in 0..count {
            let other: LogId = r.array()?;
            if other == log || seen.last().is_some_and(|s| s.0 >= other) {
                return None;
            }
            seen.push((other, r.varint()?));
        }
        let ack = match r.u8()? {
            0 => None,
            1 => Some(r.array()?),
            _ => return None,
        };
        let count = r.count(1)?;
        let mut names = Vec::with_capacity(count);
        for _ in 0..count {
            let name = r.str()?;
            if name.len() > MOST_NAME {
                return None;
            }
            names.push(name);
        }
        // an op is at least 23 bytes
        let count = r.count(23)?;
        let mut ops = Vec::with_capacity(count);
        for _ in 0..count {
            let table = (*names.get(usize::try_from(r.varint()?).ok()?)?).to_string();
            let record = r.array()?;
            let field = (*names.get(usize::try_from(r.varint()?).ok()?)?).to_string();
            let kind = Kind::from(r.u8()?)?;
            let member = r.bytes()?.to_vec();
            if member.len() > MOST_MEMBER {
                return None;
            }
            let time = r.varint()?;
            let flags = r.u8()?;
            if flags > 7 {
                return None;
            }
            let value = if flags & 1 != 0 { Some(r.bytes()?.to_vec()) } else { None };
            let creates = flags & 2 != 0;
            let replaced = r.count(18)?;
            let mut replaces = Vec::with_capacity(replaced);
            for _ in 0..replaced {
                let log = r.array()?;
                let n = r.varint()?;
                let index = u32::try_from(r.varint()?).ok()?;
                replaces.push(OpRef { log, n, index });
            }
            let extra = if flags & 4 != 0 { Some(Box::new(Extra::decode(r.bytes()?)?)) } else { None };
            ops.push(Op { table, record, field, member, kind, time, creates, value, replaces, extra });
        }
        // only padding may follow
        r.0.iter().all(|b| *b == 0).then_some(Batch { log, n, num, prev, seen, ack, ops })
    }
}
