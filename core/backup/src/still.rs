//! A still point of a computer that goes on running (docs/design/device-backups.md,
//! Taking an image, Linux): its disks as they were at one moment, for
//! `computer::save`, without a snapshot, which Linux has for few disks.
//!
//! As a running virtual machine is moved: everything in use is copied while the
//! system writes on, then what was written meanwhile, again and again, until
//! little is left. For that little the filesystems are frozen, at most
//! `FREEZE_LIMIT`, and it is read into memory. That moment is what is saved.
//!
//! What was written is the kernel's word (`Machine::written`), of every write to
//! the disk and so for every filesystem, and not a guess from files' times. That
//! nothing was written while the rest was read is its word too: so what cannot
//! be frozen (FAT, or a disk array's member) is still as well, or that moment
//! does not count. If any of its word was lost, or the system writes faster than
//! it is copied, there is no still point and no backup, and the caller is told.
//!
//! Afterwards the disk is read once more (`Still`): a block not written since is
//! on it still; one that was comes from memory or from the copy made before. The
//! chunks are the same, so they are not sent a second time.
use crate::bytes::{RangeSet, ReadAt, Slice};
use crate::computer::{map_region, regions, save, table_of, Computer, SourceDisk};
use crate::image::write_streams;
use crate::parttable::TableKind;
use crate::snapshot::{CheckRecord, Snapshot, Source};
use crate::store::{get_verified, BackupStore, ChunkCheck, ChunkId, ChunkRef};
use crate::usedmap::{detect, luks, map_volume, FsKind, NoOpener, Opener, Place, UsedMap};
use crate::{Error, Result};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// How long the filesystems may be frozen, in seconds
pub const FREEZE_LIMIT: f64 = 10.0;
const PIECE: u64 = 1 << 20;
const BLOCK: u64 = 4096;

/// A disk of a running computer. Read from the disk itself, past the system's
/// memory of it: a filesystem writes its files' blocks without telling that memory
pub struct Disk {
    pub serial: String,
    pub model: String,
    pub sector: u32,
    pub dev: Rc<dyn ReadAt>,
}

/// The computer whose disks are saved while it runs
pub trait Machine {
    /// The disks to save. The same ones each time
    fn disks(&self) -> &[Disk];
    /// The content of an encrypted partition the system has open, read as the
    /// disks are; None if it is not open
    fn content(&mut self, at: &Place) -> Result<Option<Rc<dyn ReadAt>>>;
    /// Of each disk, all that was written, or discarded, since this was asked
    /// last, up to now, and all whose writing has begun and is not over: its
    /// bytes may be on the disk already or not. An error if any of it was lost
    fn written(&mut self) -> Result<Vec<RangeSet>>;
    /// Every filesystem on the disks written out, and stopped if it can be. An
    /// error, and none stopped, if that fails
    fn freeze(&mut self) -> Result<()>;
    /// They go on. Whether they were stopped until now
    fn thaw(&mut self) -> Result<bool>;
    /// A clock in seconds that is never set
    fn now(&self) -> f64;
}

/// How much is done at what point
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// read of one partition to learn what is in use, while frozen. One that
    /// takes more is copied whole
    pub map: u64,
    /// as little left as this is read frozen
    pub little: u64,
    /// the most that is kept in memory
    pub memory: u64,
    pub rounds: u32,
}

impl Limits {
    /// For a computer with so much memory free: a quarter of it, at most 512 MiB
    pub fn fitting(free: u64) -> Self {
        let memory = (free / 4).min(512 << 20);
        Limits { map: 256 << 20, little: (memory / 2).min(64 << 20), memory, rounds: 12 }
    }
}

// Reads no more than so much
struct Sparing<'a> {
    dev: &'a dyn ReadAt,
    left: RefCell<u64>,
}

#[derive(Debug)]
struct Spent;
impl std::fmt::Display for Spent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "too much to read while frozen")
    }
}
impl std::error::Error for Spent {}

impl ReadAt for Sparing<'_> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let mut left = self.left.borrow_mut();
        *left = left.checked_sub(buf.len() as u64).ok_or_else(|| std::io::Error::other(Spent))?;
        self.dev.read_at(off, buf)
    }
    fn size(&self) -> u64 {
        self.dev.size()
    }
}

// what of a volume is in use, or all of it if that takes too long to learn
fn used_of(dev: &dyn ReadAt, map: impl FnOnce(&dyn ReadAt) -> Result<RangeSet>, limits: &Limits) -> Result<RangeSet> {
    match map(&Sparing { dev, left: RefCell::new(limits.map) }) {
        Err(Error::Io(e)) if e.get_ref().is_some_and(|e| e.is::<Spent>()) => Ok(RangeSet::from_ranges([(0, dev.size())])),
        other => other,
    }
}

// Something with blocks of its own: a disk, or what an encrypted partition of
// one holds
struct Part {
    // which disk, and where on it the first byte lies
    disk: usize,
    base: u64,
    // of a container
    place: Option<Place>,
    dev: Rc<dyn ReadAt>,
    used: RangeSet,
}

fn moved(r: &RangeSet, a: u64, b: u64) -> RangeSet {
    RangeSet::from_ranges(r.intersect(a, b).iter().map(|(x, y)| (x - a, y - a)))
}

fn raised(r: &RangeSet, by: u64) -> RangeSet {
    RangeSet::from_ranges(r.iter().map(|(a, b)| (a + by, b + by)))
}

// What is in use now, asked while frozen
fn look(machine: &mut dyn Machine, limits: &Limits) -> Result<Vec<Part>> {
    let mut out = Vec::new();
    for at in 0..machine.disks().len() {
        let d = &machine.disks()[at];
        let (name, sector, dev) = ((d.serial.clone(), d.model.clone()), d.sector, d.dev.clone());
        let name = (name.0.as_str(), name.1.as_str());
        let (table, why) = table_of(&*dev, sector)?;
        let mut used = RangeSet::from_ranges(table.raw.iter().map(|(o, b)| (*o, o + b.len() as u64)));
        let mut inside = Vec::new();
        for r in regions(&table, dev.size()) {
            let part = Slice { dev: &*dev, start: r.start, len: r.len };
            let whole = r.partition.is_some() || table.kind == TableKind::None;
            if !why.is_empty() {
                used.insert(r.start, r.start + r.len);
                continue;
            }
            if whole && matches!(detect(&part)?, FsKind::Luks(_)) {
                if let Ok(h) = luks::header(&part) {
                    let place = crate::computer::place(name, &r, h.data_offset, h.uuid.as_bytes());
                    if let Some(content) = machine.content(&place)? {
                        let start = h.data_offset.min(r.len);
                        let end = start.checked_add(content.size()).filter(|e| *e <= r.len).ok_or_else(|| Error::Refused(format!("what is open for the encrypted partition {} is longer than it", h.uuid)))?;
                        used.insert(r.start, r.start + start);
                        used.insert(r.start + end, r.start + r.len);
                        let inner = used_of(&*content, |d| Ok(map_volume(d, &mut NoOpener)?.map.used), limits)?;
                        inside.push(Part { disk: at, base: r.start + start, place: Some(place), dev: content, used: inner });
                        continue;
                    }
                }
            }
            used.union(&raised(&used_of(&part, |d| Ok(map_region(name, &r, &table, d, &mut NoOpener)?.map.used), limits)?, r.start));
        }
        // whole blocks, as a disk is written
        let used = used.aligned(BLOCK).intersect(0, dev.size());
        out.push(Part { disk: at, base: 0, place: None, dev, used });
        for mut p in inside {
            p.used = p.used.aligned(BLOCK).intersect(0, p.dev.size());
            out.push(p);
        }
    }
    // a container's own blocks are its part's alone
    let inside: Vec<(usize, u64, u64)> = out.iter().filter(|p| p.place.is_some()).map(|p| (p.disk, p.base, p.base + p.dev.size())).collect();
    for (disk, a, b) in inside {
        out.iter_mut().filter(|p| p.disk == disk && p.place.is_none()).for_each(|p| p.used.remove(a, b));
    }
    Ok(out)
}

// A copy in the store, by where it was
struct Copy {
    cover: RangeSet,
    // start, length, stream, and where in it
    extents: Vec<(u64, u64, u32, u64)>,
    streams: Vec<Vec<(u64, ChunkRef)>>,
}

impl Copy {
    fn make(store: &mut dyn BackupStore, session: &str, dev: &dyn ReadAt, what: &RangeSet) -> Result<Self> {
        let s = write_streams(store, session, dev, &UsedMap::plain(FsKind::Unknown, dev.size(), what.clone()), &[], &[])?;
        let mut extents: Vec<_> = s.extents.iter().map(|e| (e.vol_off, e.len, e.stream, e.stream_off)).collect();
        extents.sort_unstable();
        let streams = s.streams.iter().map(|s| {
            let mut at = 0;
            s.chunks.iter().map(|c| {
                at += c.len as u64;
                (at - c.len as u64, *c)
            }).collect()
        }).collect();
        Ok(Copy { cover: what.clone(), extents, streams })
    }

    fn read(&self, store: &dyn BackupStore, off: u64, buf: &mut [u8]) -> Result<()> {
        let end = off + buf.len() as u64;
        let first = self.extents.partition_point(|e| e.0 + e.1 <= off);
        for &(at, len, stream, in_stream) in self.extents[first..].iter().take_while(|e| e.0 < end) {
            let (a, b) = (at.max(off), (at + len).min(end));
            let (from, to) = (in_stream + a - at, in_stream + b - at);
            let chunks = &self.streams[stream as usize];
            let first = chunks.partition_point(|(o, c)| o + c.len as u64 <= from);
            for (o, c) in chunks[first..].iter().take_while(|(o, _)| *o < to) {
                let data = get_verified(store, c)?;
                let (x, y) = (from.max(*o), to.min(o + c.len as u64));
                let into = (a + (x - from) - off) as usize;
                buf[into..into + (y - x) as usize].copy_from_slice(&data[(x - o) as usize..(y - o) as usize]);
            }
        }
        Ok(())
    }
}

struct Held {
    part: Part,
    // the last one made is asked first
    copies: Vec<Copy>,
    // read while frozen
    memory: BTreeMap<u64, Vec<u8>>,
    kept: RangeSet,
}

/// The disks as they were at the still point
struct Still<'a, 'b> {
    parts: Vec<Held>,
    machine: RefCell<&'a mut dyn Machine>,
    store: &'a Shared<'b>,
    // of each disk, what was written since
    since: RefCell<Vec<RangeSet>>,
}

impl Still<'_, '_> {
    // what was in no use reads as zeros, whatever is there
    fn read(&self, at: usize, off: u64, buf: &mut [u8]) -> Result<()> {
        let h = &self.parts[at];
        let end = off.checked_add(buf.len() as u64).filter(|e| *e <= h.part.dev.size()).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::UnexpectedEof))?;
        buf.fill(0);
        let mut there = h.part.used.intersect(off, end);
        for (&a, piece) in h.memory.range(off.saturating_sub(PIECE)..end) {
            let (x, y) = (a.max(off), (a + piece.len() as u64).min(end));
            if x < y {
                buf[(x - off) as usize..(y - off) as usize].copy_from_slice(&piece[(x - a) as usize..(y - a) as usize]);
            }
        }
        there.subtract(&h.kept);
        for (a, b) in there.iter() {
            h.part.dev.read_at(a, &mut buf[(a - off) as usize..(b - off) as usize])?;
        }
        // asked after the read: a write that this saw, or did not see, is named,
        // also one that is not over yet
        let mut since = self.since.borrow_mut();
        for (all, new) in since.iter_mut().zip(self.machine.borrow_mut().written()?) {
            all.union(&new);
        }
        let mut gone = there.intersection(&moved(&since[h.part.disk], h.part.base, h.part.base + h.part.dev.size()));
        for c in h.copies.iter().rev() {
            for (a, b) in gone.intersection(&c.cover).iter() {
                c.read(&self.store, a, &mut buf[(a - off) as usize..(b - off) as usize])?;
            }
            gone.subtract(&c.cover);
        }
        if !gone.is_empty() {
            return Err(Error::Corrupt("a block in use was never copied".into()));
        }
        Ok(())
    }
}

// one part of it
struct Seen<'s, 'a, 'b> {
    still: &'s Still<'a, 'b>,
    at: usize,
    // the last stretch read, as what reads it asks for little at a time
    last: RefCell<(u64, Vec<u8>)>,
}

impl ReadAt for Seen<'_, '_, '_> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        const AHEAD: u64 = 4 << 20;
        let end = off.checked_add(buf.len() as u64).filter(|e| *e <= self.size()).ok_or(std::io::ErrorKind::UnexpectedEof)?;
        let mut last = self.last.borrow_mut();
        let mut at = off;
        while at < end {
            let start = at / AHEAD * AHEAD;
            if last.0 != start || last.1.is_empty() {
                let mut data = vec![0; AHEAD.min(self.size() - start) as usize];
                self.still.read(self.at, start, &mut data).map_err(|e| match e {
                    Error::Io(e) => e,
                    other => std::io::Error::other(other.to_string()),
                })?;
                *last = (start, data);
            }
            let stop = (start + last.1.len() as u64).min(end);
            buf[(at - off) as usize..(stop - off) as usize].copy_from_slice(&last.1[(at - start) as usize..(stop - start) as usize]);
            at = stop;
        }
        Ok(())
    }
    fn size(&self) -> u64 {
        self.still.parts[self.at].part.dev.size()
    }
}

impl Opener for &Still<'_, '_> {
    fn open_luks<'x>(&'x mut self, at: &Place) -> Option<Box<dyn ReadAt + 'x>> {
        let i = self.parts.iter().position(|h| h.part.place.as_ref() == Some(at))?;
        Some(Box::new(Seen { still: self, at: i, last: RefCell::default() }))
    }
}

// The store for what is saved, and for what is read meanwhile
struct Shared<'a>(RefCell<&'a mut dyn BackupStore>);

#[rustfmt::skip]
impl BackupStore for &Shared<'_> {
    fn name(&self, d: &[u8]) -> ChunkId { self.0.borrow().name(d) }
    fn has(&self, id: &ChunkId) -> bool { self.0.borrow().has(id) }
    fn put_chunk(&mut self, s: &str, d: &[u8]) -> Result<ChunkRef> { self.0.borrow_mut().put_chunk(s, d) }
    fn fetch(&self, id: &ChunkId, s: usize) -> Result<Option<Vec<u8>>> { self.0.borrow().fetch(id, s) }
    fn put_record(&mut self, d: &str, t: &str, b: &[u8]) -> Result<()> { self.0.borrow_mut().put_record(d, t, b) }
    fn get_record(&self, d: &str, t: &str) -> Result<Vec<u8>> { self.0.borrow().get_record(d, t) }
    fn list_records(&self, d: &str) -> Result<Vec<String>> { self.0.borrow().list_records(d) }
    fn delete_record(&mut self, d: &str, t: &str) -> Result<()> { self.0.borrow_mut().delete_record(d, t) }
    fn put_check(&mut self, d: &str, t: &str, c: &CheckRecord) -> Result<()> { self.0.borrow_mut().put_check(d, t, c) }
    fn checks(&self, d: &str, t: &str) -> Result<Vec<CheckRecord>> { self.0.borrow().checks(d, t) }
    fn unpin(&mut self, s: &str) -> Result<()> { self.0.borrow_mut().unpin(s) }
    fn verify_from_boxes(&self, ids: &[ChunkId]) -> Result<Vec<ChunkCheck>> { self.0.borrow().verify_from_boxes(ids) }
    fn forget(&mut self, id: &ChunkId) -> Result<()> { self.0.borrow_mut().forget(id) }
}

// Frozen for as long as `what` takes, and thawed whatever comes of it. None if
// something went on before the end: then what was learnt does not count
fn frozen<T>(machine: &mut dyn Machine, what: impl FnOnce(&mut dyn Machine) -> Result<T>) -> Result<Option<T>> {
    machine.freeze()?;
    let got = what(machine);
    let lasted = machine.thaw()?;
    if lasted { got.map(Some) } else { Ok(None) }
}

// what is still to be copied of each part
fn todo(parts: &[Held], pending: &[RangeSet]) -> Vec<RangeSet> {
    parts.iter().map(|h| {
        let mut out = h.part.used.clone();
        h.copies.iter().for_each(|c| out.subtract(&c.cover));
        let size = h.part.dev.size();
        // a block is copied whole, however little of it was written
        out.union(&moved(&pending[h.part.disk], h.part.base, h.part.base + size).aligned(BLOCK).intersect(0, size).intersection(&h.part.used));
        out
    }).collect()
}

fn add(pending: &mut [RangeSet], machine: &mut dyn Machine) -> Result<()> {
    let new = machine.written()?;
    pending.iter_mut().zip(&new).for_each(|(p, n)| p.union(n));
    Ok(())
}

fn update(parts: &mut [Held], now: Vec<Part>) -> Result<()> {
    if parts.len() != now.len() || parts.iter().zip(&now).any(|(h, n)| (h.part.disk, h.part.base, &h.part.place) != (n.disk, n.base, &n.place)) {
        return Err(Error::Refused("the disk was divided anew, or an encrypted partition opened or closed, while it was read. Nothing was saved".into()));
    }
    parts.iter_mut().zip(now).for_each(|(h, n)| h.part = n);
    Ok(())
}

// reads this into memory, or says no when the time is up
fn take(parts: &mut [Held], what: &[RangeSet], machine: &dyn Machine, until: f64) -> Result<bool> {
    for (h, what) in parts.iter_mut().zip(what) {
        for (a, b) in what.iter() {
            let mut at = a;
            while at < b {
                if machine.now() >= until {
                    return Ok(false);
                }
                let n = (b - at).min(PIECE);
                h.memory.insert(at, h.part.dev.read_vec(at, n as usize)?);
                at += n;
            }
        }
        h.kept = what.clone();
    }
    Ok(true)
}

fn total(what: &[RangeSet]) -> u64 {
    what.iter().map(|r| r.total()).sum()
}

fn settle<'a, 'b>(store: &'a Shared<'b>, session: &str, machine: &'a mut dyn Machine, limits: &Limits) -> Result<Still<'a, 'b>> {
    machine.written()?;
    let mut pending = vec![RangeSet::new(); machine.disks().len()];
    let first = frozen(machine, |m| look(m, limits))?.ok_or_else(never)?;
    let mut parts: Vec<Held> = first.into_iter().map(|part| Held { part, copies: vec![], memory: BTreeMap::new(), kept: RangeSet::new() }).collect();
    let mut before = u64::MAX;
    for _ in 0..limits.rounds {
        let what = todo(&parts, &pending);
        let left = total(&what);
        // while each round leaves less, the system runs on
        if left > limits.little && left / 4 < before / 5 {
            before = left;
            // only what is copied now is done with. The rest may be in use without
            // its being known yet: the last look may not have counted, and a
            // filesystem that is not frozen writes a file before its own records
            for (h, what) in parts.iter().zip(&what) {
                pending[h.part.disk].subtract(&raised(what, h.part.base));
            }
            for (h, what) in parts.iter_mut().zip(&what) {
                if !what.is_empty() {
                    let mut to = store;
                    h.copies.push(Copy::make(&mut to, session, &*h.part.dev, what)?);
                }
            }
            add(&mut pending, machine)?;
            // one that did not last leaves more for the next round, and no harm
            if let Some(now) = frozen(machine, |m| look(m, limits))? {
                update(&mut parts, now)?;
            }
            continue;
        }
        let until = machine.now() + FREEZE_LIMIT;
        let done = frozen(machine, |m| {
            add(&mut pending, m)?;
            let now = look(m, limits)?;
            update(&mut parts, now)?;
            let what = todo(&parts, &pending);
            if total(&what) > limits.memory || !take(&mut parts, &what, m, until)? {
                return Ok(false);
            }
            // nothing in use was written since it was looked at
            let after = m.written()?;
            pending.iter_mut().zip(&after).for_each(|(p, n)| p.union(n));
            Ok(parts.iter().all(|h| moved(&after[h.part.disk], h.part.base, h.part.base + h.part.dev.size()).intersection(&h.part.used).is_empty()))
        })?;
        if done == Some(true) {
            let since = RefCell::new(vec![RangeSet::new(); pending.len()]);
            return Ok(Still { parts, machine: RefCell::new(machine), store, since });
        }
        parts.iter_mut().for_each(|h| (h.memory, h.kept) = (BTreeMap::new(), RangeSet::new()));
        before = u64::MAX;
    }
    Err(never())
}

fn never() -> Error {
    Error::Refused("this computer writes to its disks faster than they can be copied. Nothing was saved, and the backups before are as they were. It helps to pause or close what writes so much; it is tried again at the next time".into())
}

/// A running computer, as `computer::Computer` is one that stands still
pub struct Running<'a> {
    pub device: String,
    pub time: u64,
    pub about: Source,
    pub not_saved: Vec<(String, String)>,
    pub machine: &'a mut dyn Machine,
}

/// Saves the disks of a running computer as they were at one moment
pub fn save_running(store: &mut dyn BackupStore, session: &str, what: Running, limits: &Limits, now: &dyn Fn() -> u64) -> Result<Snapshot> {
    let Running { device, time, about, not_saved, machine } = what;
    let names: Vec<_> = machine.disks().iter().map(|d| (d.serial.clone(), d.model.clone(), d.sector)).collect();
    let shared = Shared(RefCell::new(store));
    let still = settle(&shared, session, machine, limits)?;
    let whole: Vec<Seen> = still.parts.iter().enumerate().filter(|(_, h)| h.part.place.is_none()).map(|(at, _)| Seen { still: &still, at, last: RefCell::default() }).collect();
    let disks = names.into_iter().zip(&whole).map(|((serial, model, sector), dev)| SourceDisk { serial, model, sector, dev }).collect();
    let mut to = &shared;
    save(&mut to, session, Computer { device, time, about, disks, not_saved }, &mut &still, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::WriteAt;
    use crate::computer::put_back;
    use crate::parttable::{tests::make_gpt, MSR_TYPE};
    use crate::permit::{confirm_skip, shown_size, BootSession, Held as HeldDisk, Target};
    use crate::snapshot::load;
    use crate::store::MemStore;

    const MIB: usize = 1 << 20;
    const SIZE: usize = 48 * MIB;
    // two partitions; the second is encrypted, with a cipher that turns bits over
    const OUTER: (usize, usize) = (MIB, 17 * MIB);
    const LUKS: (usize, usize) = (20 * MIB, 36 * MIB);
    const DATA: usize = 2 * MIB;

    type Writes = Box<dyn FnMut(&World, u64) -> Vec<(usize, Vec<u8>)>>;

    struct World {
        bytes: Vec<u8>,
        log: RangeSet,
        frozen: bool,
        // the disk when it was frozen last
        moment: Vec<u8>,
        freezes: u32,
        clock: f64,
        // what else is written with every so many bytes read, the last of them at
        // a place of the disk
        writes: Option<Writes>,
        // cannot be frozen at all
        goes_on: bool,
        read: usize,
    }

    impl World {
        fn write(&mut self, at: usize, what: &[u8]) {
            self.bytes[at..at + what.len()].copy_from_slice(what);
            self.log.insert(at as u64 / 512 * 512, (at + what.len()).div_ceil(512) as u64 * 512);
        }
    }

    // a disk, or what the encrypted partition holds
    struct Dev(Rc<RefCell<World>>, bool);
    impl ReadAt for Dev {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            let mut w = self.0.borrow_mut();
            let base = if self.1 { (LUKS.0 + DATA) as u64 } else { 0 };
            w.bytes.read_at(base + off, buf)?;
            if self.1 {
                buf.iter_mut().for_each(|b| *b = !*b);
            }
            w.clock += buf.len() as f64 / 1e9;
            w.read += buf.len();
            while w.read >= 128 << 10 {
                w.read -= 128 << 10;
                if w.frozen && !w.goes_on {
                    continue;
                }
                if let Some(mut f) = w.writes.take() {
                    for (at, what) in f(&w, base + off + buf.len() as u64) {
                        w.write(at, &what);
                    }
                    w.writes = Some(f);
                }
            }
            Ok(())
        }
        fn size(&self) -> u64 {
            if self.1 { (LUKS.1 - LUKS.0 - DATA) as u64 } else { SIZE as u64 }
        }
    }

    struct Pc {
        world: Rc<RefCell<World>>,
        disks: Vec<Disk>,
        open: bool,
        // how often a freeze does not last, and after how many questions the
        // kernel's word is lost
        short: u32,
        // the one freeze that does not last, by its number
        broken: Option<u32>,
        lost: Option<u32>,
    }

    impl Machine for Pc {
        fn disks(&self) -> &[Disk] {
            &self.disks
        }
        fn content(&mut self, at: &Place) -> Result<Option<Rc<dyn ReadAt>>> {
            assert_eq!((at.start as usize, at.data_offset as usize), (LUKS.0, DATA));
            Ok(self.open.then(|| Rc::new(Dev(self.world.clone(), true)) as Rc<dyn ReadAt>))
        }
        fn written(&mut self) -> Result<Vec<RangeSet>> {
            if let Some(n) = &mut self.lost {
                *n = n.checked_sub(1).ok_or_else(|| Error::Refused("some of it was lost".into()))?;
            }
            Ok(vec![std::mem::take(&mut self.world.borrow_mut().log)])
        }
        fn freeze(&mut self) -> Result<()> {
            let mut w = self.world.borrow_mut();
            assert!(!w.frozen);
            (w.frozen, w.moment) = (true, w.bytes.clone());
            w.freezes += 1;
            Ok(())
        }
        fn thaw(&mut self) -> Result<bool> {
            assert!(std::mem::take(&mut self.world.borrow_mut().frozen));
            self.short = self.short.saturating_sub(1);
            Ok(self.short == 0 && self.broken != Some(self.world.borrow().freezes))
        }
        fn now(&self) -> f64 {
            self.world.borrow().clock
        }
    }

    // a computer whose partitions are part full, and that writes as told
    fn pc(writes: Writes) -> Pc {
        let s = |at: usize| (at / 512) as u64;
        let mut bytes = make_gpt(SIZE as u64, &[(s(OUTER.0), s(OUTER.1) - 1, MSR_TYPE, [1; 16]), (s(LUKS.0), s(LUKS.1) - 1, MSR_TYPE, [2; 16])], [9; 16]);
        let mut x = 88172645463325252u64;
        let mut noise = |b: &mut u8| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = x as u8;
        };
        bytes[OUTER.0..OUTER.0 + 9 * MIB].iter_mut().for_each(&mut noise);
        // zeros, through the mapping, and then something
        bytes[LUKS.0..LUKS.1].fill(0xff);
        bytes[LUKS.0 + DATA..LUKS.0 + 7 * MIB].iter_mut().for_each(&mut noise);
        let mut h = [0u8; 592];
        h[..6].copy_from_slice(b"LUKS\xba\xbe");
        h[7] = 1;
        h[8..11].copy_from_slice(b"aes");
        h[104..108].copy_from_slice(&((DATA / 512) as u32).to_be_bytes());
        h[168..177].copy_from_slice(b"some-uuid");
        bytes[LUKS.0..LUKS.0 + 592].copy_from_slice(&h);
        let world = Rc::new(RefCell::new(World { bytes, log: RangeSet::new(), frozen: false, moment: vec![], freezes: 0, clock: 0.0, writes: Some(writes), goes_on: false, read: 0 }));
        let disks = vec![Disk { serial: "A".into(), model: "M".into(), sector: 512, dev: Rc::new(Dev(world.clone(), false)) }];
        Pc { world, disks, open: true, short: 0, broken: None, lost: None }
    }

    // a block somewhere in either partition, and one just ahead of the reader
    fn busy() -> Writes {
        let mut n = 0usize;
        Box::new(move |_, read_to| {
            n += 1;
            let some = |k: usize| vec![(n * 31 + k) as u8; 4096];
            let (a, b) = (n * 7919 % 3900 * 4096, n * 104729 % 3400 * 4096);
            let mut out = vec![(OUTER.0 + a, some(1)), (LUKS.0 + DATA + b, some(2))];
            let ahead = read_to as usize / 4096 * 4096 + 8192;
            if (OUTER.0..OUTER.1 - 4096).contains(&ahead) || (LUKS.0 + DATA..LUKS.1 - 4096).contains(&ahead) {
                out.push((ahead, some(3)));
            }
            out
        })
    }

    fn small() -> Limits {
        Limits { map: 64 << 20, little: 256 << 10, memory: 1 << 20, rounds: 12 }
    }

    fn saved(store: &mut MemStore, pc: &mut Pc, limits: &Limits) -> Result<Snapshot> {
        let what = Running { device: "pc".into(), time: 100, about: Source::default(), not_saved: vec![], machine: pc };
        save_running(store, "s", what, limits, &|| 7)
    }

    // the container of the disk that is written
    #[derive(Clone)]
    struct To(Rc<RefCell<Vec<u8>>>, bool);
    impl ReadAt for To {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.0.borrow().read_at(off + if self.1 { (LUKS.0 + DATA) as u64 } else { 0 }, buf)?;
            if self.1 {
                buf.iter_mut().for_each(|b| *b = !*b);
            }
            Ok(())
        }
        fn size(&self) -> u64 {
            if self.1 { (LUKS.1 - LUKS.0 - DATA) as u64 } else { SIZE as u64 }
        }
    }
    impl WriteAt for To {
        fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
            let data: Vec<u8> = data.iter().map(|b| if self.1 { !*b } else { *b }).collect();
            self.0.borrow_mut().write_at(off + if self.1 { (LUKS.0 + DATA) as u64 } else { 0 }, &data)
        }
        fn size(&self) -> u64 {
            ReadAt::size(self)
        }
    }

    // what comes back, byte for byte, is the disk as it was at the last freeze
    fn comes_back(store: &MemStore, pc: &Pc) {
        let s = load(store, "pc", "100").unwrap();
        let to = To(Rc::new(RefCell::new(vec![0xee; SIZE])), false);
        let boot = BootSession::new();
        let mut held = HeldDisk::holding(to.clone(), "T", "N", 512);
        let permit = confirm_skip(&boot, &[&held], &[shown_size(SIZE as u64)]).unwrap().remove(0);
        let mut target = Target::new(&boot, permit, &mut held, &[]).unwrap();
        put_back(store, &s, 0, &mut target, &[], true, &mut |_| Ok(Box::new(To(to.0.clone(), true)))).unwrap();
        let (back, w) = (to.0.borrow(), pc.world.borrow());
        let differs = (0..SIZE / 4096).filter(|i| back[i * 4096..(i + 1) * 4096] != w.moment[i * 4096..(i + 1) * 4096]).collect::<Vec<_>>();
        // nothing was there in between, and nothing is written there
        let nothing = |i: &usize| (33 * 4096..SIZE).contains(&(i * 4096)) && w.moment[i * 4096..(i + 1) * 4096].iter().all(|b| *b == 0);
        let differs: Vec<_> = differs.into_iter().filter(|i| !nothing(i)).collect();
        assert!(differs.is_empty(), "blocks {differs:?}");
        assert!(w.bytes != w.moment, "nothing was written since: the test shows nothing");
    }

    #[test]
    fn a_running_computer_is_saved_as_it_was_at_one_moment() {
        // what is in use is known while it is frozen, or takes too long to learn
        for map in [64 << 20, 100 << 10] {
            for open in [true, false] {
                let mut pc = pc(busy());
                pc.open = open;
                let mut store = MemStore::new([1; 32]);
                let s = saved(&mut store, &mut pc, &Limits { map, ..small() }).unwrap();
                assert_eq!(s.volumes.iter().any(|v| v.inner.is_some()), open);
                assert!(!pc.world.borrow().frozen);
                comes_back(&store, &pc);
            }
        }
    }

    #[test]
    fn what_cannot_be_frozen_has_to_be_still_by_itself() {
        // it rests in two windows of four, whichever those are
        for rests in 0..4 {
            let mut pc = pc(busy());
            {
                let mut w = pc.world.borrow_mut();
                w.goes_on = true;
                let mut f = w.writes.take().unwrap();
                let mut n = 0;
                w.writes = Some(Box::new(move |w, at| {
                    n += 1;
                    // a trickle in the others
                    if w.frozen && ((w.freezes + rests) % 4 < 2 || n % 20 != 0) { vec![] } else { f(w, at) }
                }));
            }
            let mut store = MemStore::new([1; 32]);
            saved(&mut store, &mut pc, &Limits { rounds: 40, ..small() }).unwrap();
            assert!((pc.world.borrow().freezes + rests) % 4 < 2);
            comes_back(&store, &pc);
        }
    }

    // A backup that never settles is none, and what was there before stays
    #[test]
    fn live_image_that_does_not_settle_saves_nothing() {
        let fast: Writes = Box::new(|w, _| {
            let n = w.log.total() as usize + w.freezes as usize;
            (0..64).map(|i| (OUTER.0 + (n + i * 251) % 3900 * 4096, vec![i as u8; 4096])).collect()
        });
        let mut pc = pc(fast);
        let mut store = MemStore::new([1; 32]);
        store.records.insert(("pc".into(), "50".into()), vec![1]);
        let e = saved(&mut store, &mut pc, &small()).unwrap_err().to_string();
        assert!(e.contains("faster than") && e.contains("Nothing was saved") && e.contains("tried again"), "{e}");
        assert_eq!(store.records.len(), 1);
        assert!(!pc.world.borrow().frozen);
    }

    #[test]
    fn a_freeze_that_did_not_last_does_not_count() {
        // the first is over: it is asked for again only by the next backup
        let mut store = MemStore::new([1; 32]);
        for short in [3, 5, 99] {
            let mut pc = pc(busy());
            pc.short = short;
            assert!(saved(&mut store, &mut pc, &small()).is_err());
            assert!(store.records.is_empty());
        }
    }

    // A block that was freed and is used again just before a freeze that does not
    // last: what is known to be in use is older than that, and an earlier copy
    // has other bytes
    #[test]
    fn a_block_used_again_before_a_broken_freeze_is_copied_again() {
        const X: usize = OUTER.0 + 300 * 4096;
        let others = |from: usize, n: usize| (0..n).map(move |i| (OUTER.0 + (1000 + from + i) * 4096, vec![(from + i) as u8 | 1; 4096]));
        let mut done = 0;
        let writes: Writes = Box::new(move |w, read_to| {
            if w.frozen {
                return vec![];
            }
            match (w.freezes, done) {
                // copied as it was, and freed after that
                (1, 0) if read_to as usize > X + 4 * MIB => {
                    done = 1;
                    std::iter::once((X, vec![0; 4096])).chain(others(0, 200)).collect()
                }
                (2, 1) => {
                    done = 2;
                    std::iter::once((X, vec![0x77; 4096])).chain(others(300, 120)).collect()
                }
                // after the moment that counts, so that its copy is asked for
                (4.., 2) => {
                    done = 3;
                    vec![(X, vec![0x99; 4096])]
                }
                _ => vec![],
            }
        });
        let mut pc = pc(writes);
        pc.broken = Some(3);
        let mut store = MemStore::new([1; 32]);
        saved(&mut store, &mut pc, &small()).unwrap();
        assert_eq!(pc.world.borrow().moment[X], 0x77);
        comes_back(&store, &pc);
    }

    #[test]
    fn a_lost_word_of_the_kernel_saves_nothing() {
        for after in [0, 1, 3, 6, 10] {
            let mut pc = pc(busy());
            pc.lost = Some(after);
            let mut store = MemStore::new([1; 32]);
            let e = saved(&mut store, &mut pc, &small()).unwrap_err().to_string();
            assert!(e.contains("lost") && store.records.is_empty(), "{e}");
            assert!(!pc.world.borrow().frozen, "left frozen");
        }
    }

    #[test]
    fn little_memory_is_a_smaller_rest() {
        let l = Limits::fitting(256 << 20);
        assert_eq!((l.memory, l.little), (64 << 20, 32 << 20));
        let l = Limits::fitting(64 << 30);
        assert_eq!((l.memory, l.little), (512 << 20, 64 << 20));
    }
}
