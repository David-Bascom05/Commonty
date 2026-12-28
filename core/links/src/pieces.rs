//! Where a door gets sealed bytes: from its own bounded cache, else from the
//! boxes that hold them. Each time boxes are read for a member, every one of
//! them may ask the users Worker about that member's space, once in ten
//! seconds; so reading from boxes is counted, and has a day's limit.

use crate::door::write;
use crate::link::Key;
use commonty_buckets::public::{checked, Chunk, Chunks};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// How long a box goes by the Worker's word on a space
/// (`commonty_storage_net`'s `GATE_FOR`).
const SPELL: u64 = 10;
/// Questions a day the boxes may put to the Worker for this door's reads.
pub const ASKS_A_DAY: u64 = 12_000;
/// Of these, what one member's links may always have. More only while less
/// than half of all are used, so that one with very many readers leaves the
/// others theirs.
pub const SHARE: u64 = 1_200;
const DAY: u64 = 24 * 3600;
/// Chunks fetched at once; readers of the same one wait for one fetch.
const LANES: usize = 32;

#[derive(Default)]
struct Kept {
    bytes: u64,
    by: HashMap<String, (u64, u64)>,
    order: BTreeMap<u64, String>,
    next: u64,
}

impl Kept {
    fn touch(&mut self, hash: &str, len: u64) {
        self.forget(hash);
        self.next += 1;
        self.by.insert(hash.into(), (len, self.next));
        self.order.insert(self.next, hash.into());
        self.bytes += len;
    }

    fn forget(&mut self, hash: &str) {
        if let Some((len, at)) = self.by.remove(hash) {
            self.order.remove(&at);
            self.bytes -= len;
        }
    }
}

#[derive(Default)]
struct Spells {
    day: u64,
    asks: u64,
    /// When each member's last spell began, and what they have used today.
    of: HashMap<Key, (u64, u64)>,
}

pub struct Pieces {
    from: Box<dyn Chunks>,
    /// How many boxes a read may reach.
    boxes: u64,
    dir: PathBuf,
    most: u64,
    kept: Mutex<Kept>,
    spells: Mutex<Spells>,
    lanes: Vec<Mutex<()>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn name_ok(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Pieces {
    /// `dir` is the cache's own and holds at most `most` bytes.
    pub fn new(dir: PathBuf, most: u64, boxes: usize, from: Box<dyn Chunks>) -> io::Result<Pieces> {
        std::fs::create_dir_all(&dir)?;
        let mut kept = Kept::default();
        for f in std::fs::read_dir(&dir)? {
            let f = f?;
            match f.file_name().to_str() {
                Some(name) if name_ok(name) => kept.touch(name, f.metadata()?.len()),
                // left by a stop in the middle of a write
                _ => std::fs::remove_file(f.path())?,
            }
        }
        let pieces = Pieces {
            from,
            boxes: boxes.max(1) as u64,
            dir,
            most,
            kept: Mutex::new(kept),
            spells: Mutex::default(),
            lanes: (0..LANES).map(|_| Mutex::default()).collect(),
        };
        pieces.trim(&mut lock(&pieces.kept));
        Ok(pieces)
    }

    fn trim(&self, kept: &mut Kept) {
        while kept.bytes > self.most {
            let Some(oldest) = kept.order.values().next().cloned() else { return };
            kept.forget(&oldest);
            let _ = std::fs::remove_file(self.dir.join(oldest));
        }
    }

    /// Lets go of what no link has any more.
    pub fn keep_only(&self, chunks: &HashSet<String>) {
        let mut kept = lock(&self.kept);
        let gone: Vec<String> = kept.by.keys().filter(|h| !chunks.contains(*h)).cloned().collect();
        for hash in gone {
            kept.forget(&hash);
            let _ = std::fs::remove_file(self.dir.join(hash));
        }
    }

    pub fn cached(&self) -> u64 {
        lock(&self.kept).bytes
    }

    /// The part `from..to` of a chunk of `account`'s, checked against what its
    /// index says. None: not to be had now.
    pub fn read(&self, account: &Key, chunk: &Chunk, from: u64, to: u64, now: u64) -> Option<Vec<u8>> {
        if !name_ok(&chunk.hash) {
            return None;
        }
        let lane = usize::from_str_radix(&chunk.hash[..4], 16).ok()? % LANES;
        let _one = lock(&self.lanes[lane]);
        let path = self.dir.join(&chunk.hash);
        if lock(&self.kept).by.contains_key(&chunk.hash) {
            if let Some(got) = checked(&Here(&path), chunk, from, to) {
                lock(&self.kept).touch(&chunk.hash, chunk.len);
                return Some(got);
            }
            // damaged here: read again from the boxes
            lock(&self.kept).forget(&chunk.hash);
            let _ = std::fs::remove_file(&path);
        }
        if !self.may_ask(account, now) {
            return None;
        }
        let mut whole = checked(&*self.from, chunk, 0, chunk.len)?;
        // a full disk costs the next reader time and this one nothing
        if chunk.len <= self.most && write(&path, &whole).is_ok() {
            let mut kept = lock(&self.kept);
            kept.touch(&chunk.hash, chunk.len);
            self.trim(&mut kept);
        }
        whole.truncate(to as usize);
        whole.drain(..from as usize);
        Some(whole)
    }

    fn may_ask(&self, account: &Key, now: u64) -> bool {
        let mut s = lock(&self.spells);
        if s.day != now / DAY {
            *s = Spells { day: now / DAY, ..Spells::default() };
        }
        let last = s.of.get(account).copied();
        if last.is_some_and(|(from, _)| now.saturating_sub(from) < SPELL) {
            return true;
        }
        let (all, own) = (s.asks + self.boxes, last.map_or(0, |(_, used)| used) + self.boxes);
        if all > ASKS_A_DAY || (own > SHARE && all > ASKS_A_DAY / 2) {
            return false;
        }
        s.asks = all;
        s.of.insert(*account, (now, own));
        true
    }

    /// The questions the boxes may have asked today for this door.
    pub fn asks(&self) -> u64 {
        lock(&self.spells).asks
    }
}

struct Here<'a>(&'a std::path::Path);

impl Chunks for Here<'_> {
    fn chunk(&self, _: &Chunk) -> Option<Vec<u8>> {
        std::fs::read(self.0).ok()
    }
}
