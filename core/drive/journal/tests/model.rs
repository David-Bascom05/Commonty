//! The journal's model test (files-drive.md, The journal). A device with a
//! folder in memory (`truth`, what the person sees), a store (`sent`) that
//! another device changes too, and the journal. Operations drawn from a seed
//! change them; after each, and inside a send, the run stops: a kill, a power
//! cut, damage, another device's change to the same files. The journal is read
//! back and replayed over the store and compared with what the person was
//! told. Every failing seed is shrunk and the failures are told by cause.
//! JOURNAL_MODEL_RUNS: that many long sequences.
use commonty_drive_journal::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

// a stand-in for storage's sealing, fast rather than secret: a sum bound to
// the key and the context, the bytes masked
struct Plain;

fn sum(key: &[u8; 32], aad: &[u8], plain: &[u8]) -> [u8; 8] {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ plain.len() as u64;
    for part in [&key[..], aad, plain] {
        for c in part.chunks(8) {
            let mut w = [0; 8];
            w[..c.len()].copy_from_slice(c);
            h = (h ^ u64::from_le_bytes(w)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            h ^= h >> 29;
        }
    }
    h.to_le_bytes()
}

impl Seal for Plain {
    fn seal(&self, key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = plain.iter().map(|b| b ^ key[0]).collect();
        out.extend_from_slice(&sum(key, aad, plain));
        out
    }
    fn open(&self, key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let n = sealed.len().checked_sub(8)?;
        let plain: Vec<u8> = sealed[..n].iter().map(|b| b ^ key[0]).collect();
        (sum(key, aad, &plain) == sealed[n..]).then_some(plain)
    }
}

const TIP: [u8; 32] = [9; 32];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fault {
    None,
    DeleteBeforeMove,
    FoldersNotKept,
    DeleteNotKept,
    SentBeforeFlushed,
    NotSettled,
}

/// A file (its bytes, by number) or a folder (bytes 0)
#[derive(Clone, PartialEq, Debug)]
struct Node {
    ident: Ident,
    bytes: u64,
    // the versions it had before its folders were renamed
    was: Vec<Ident>,
}

#[derive(Clone, Default, PartialEq, Debug)]
struct M {
    nodes: BTreeMap<Place, Node>,
    view_only: BTreeSet<String>,
    // one's own versions made by this device, ever: a history cut short
    // still names them
    versions: BTreeMap<u64, (Place, Ident)>,
    // none it still names up to here: its list was cut
    cut: u64,
    // the bytes of each version
    known: BTreeMap<Ident, u64>,
    version: u64,
    scratches: BTreeMap<u64, u64>,
    hand: BTreeMap<usize, Vec<(String, Node)>>,
}

fn at_or_below(s: &Place, dir: &Place) -> bool {
    s == dir || s.below(dir).is_some()
}

impl M {
    fn parents(&mut self, at: &Place) {
        let mut dir = at.parent();
        while let Some(d) = dir.filter(|d| d.path != "Top") {
            dir = d.parent();
            self.nodes.entry(d).or_insert(Node { ident: Ident::Folder, bytes: 0, was: vec![] });
        }
    }
    fn under(&self, dir: &Place) -> Vec<Place> {
        self.nodes.keys().filter(|s| at_or_below(s, dir)).cloned().collect()
    }
    fn remove(&mut self, dir: &Place) {
        self.nodes.retain(|s, _| !at_or_below(s, dir));
    }
    fn moved(&mut self, from: &Place, to: &Place) {
        self.remove(to);
        self.lift(from, usize::MAX, false);
        self.put(usize::MAX, to, false);
    }
    fn bytes(&self, i: &Ident) -> u64 {
        match i {
            Ident::Scratch(n) => self.scratches.get(n).copied().unwrap_or(0),
            i => self.known.get(i).copied().unwrap_or(0),
        }
    }
    fn stored(&mut self, at: &Place, bytes: u64) -> Node {
        let ident = if bytes == 0 {
            Ident::Folder
        } else if at.space.is_some() {
            // a shared file's version is its bytes' hash
            Ident::Stored(0, bytes)
        } else {
            self.version += 1;
            Ident::Stored(1, self.version)
        };
        self.known.insert(ident.clone(), bytes);
        Node { ident, bytes, was: vec![] }
    }
    fn view(&self) -> BTreeMap<Place, u64> {
        // a folder with something in it is there
        let mut v: BTreeMap<Place, u64> = BTreeMap::new();
        for p in self.nodes.keys() {
            let mut dir = p.parent();
            while let Some(d) = dir.filter(|d| d.path != "Top") {
                dir = d.parent();
                v.insert(d, 0);
            }
        }
        v.extend(self.nodes.iter().map(|(p, n)| (p.clone(), n.bytes)));
        v
    }
    fn places_of(&self, bytes: u64) -> Vec<Place> {
        self.nodes.iter().filter(|(_, n)| n.bytes == bytes).map(|(p, _)| p.clone()).collect()
    }
}

impl Tree for M {
    fn at(&self, s: &Place) -> Ident {
        if s.path == "Top" {
            return Ident::Folder;
        }
        let below = || self.nodes.keys().any(|p| p.below(s).is_some());
        self.nodes.get(s).map(|n| n.ident.clone()).unwrap_or_else(|| if below() { Ident::Folder } else { Ident::Nothing })
    }
    fn still(&self, s: &Place, met: &Ident) -> bool {
        self.at(s) == *met || self.nodes.get(s).is_some_and(|n| n.was.contains(met))
    }
    fn empty(&self, s: &Place) -> bool {
        self.under(s).iter().all(|p| p == s)
    }
    fn writable(&self, space: Option<&str>) -> bool {
        space.is_none_or(|s| !self.view_only.contains(s))
    }
    fn sent(&self, id: Option<(u64, u64)>, at: &Place, ours: &Ident) -> Went {
        if let Some((_, n)) = id {
            // the id of a refused call goes to the next one, whatever it is
            return match self.versions.get(&n) {
                Some((p, i)) if self.bytes(i) == self.bytes(ours) && (*ours != Ident::Folder || p.path.starts_with(&at.path)) => Went::As(p.clone(), i.clone()),
                None if n <= self.cut => Went::Unknown,
                _ => Went::No,
            };
        }
        if *ours == Ident::Folder {
            return if self.at(at) == Ident::Folder { Went::As(at.clone(), Ident::Folder) } else { Went::No };
        }
        let mut p = at.clone();
        let mut n = 0;
        while let Some(x) = self.nodes.get(&p) {
            if x.bytes == self.bytes(ours) && x.bytes != 0 {
                return Went::As(p, x.ident.clone());
            }
            n += 1;
            p.path = format!("{} (conflict {n})", at.path);
        }
        if n == 0 { Went::Unknown } else { Went::No }
    }
    fn lift(&mut self, from: &Place, n: usize, _held: bool) {
        let what = self.under(from).into_iter().filter_map(|p| Some((p.path[from.path.len()..].to_string(), self.nodes.remove(&p)?))).collect();
        self.hand.insert(n, what);
    }
    fn put(&mut self, n: usize, to: &Place, _held: bool) -> Vec<(Ident, Place, Place)> {
        self.parents(to);
        let mut beside = vec![];
        for (rest, node) in self.hand.remove(&n).unwrap_or_default() {
            let mut p = Place { space: to.space.clone(), path: format!("{}{rest}", to.path) };
            match self.at(&p) {
                Ident::Nothing => {}
                Ident::Folder if node.bytes == 0 => {
                    self.nodes.entry(p).or_insert(node);
                    continue;
                }
                _ if !rest.is_empty() && self.nodes.get(&p).is_some_and(|x| x.bytes == node.bytes) => continue,
                _ => {
                    let free = self.conflict_name(&p);
                    if !rest.is_empty() && node.bytes != 0 {
                        beside.push((node.ident.clone(), p, free.clone()));
                    }
                    p = free;
                }
            }
            self.nodes.insert(p, node);
        }
        beside
    }
    fn make(&mut self, at: &Place, _held: bool) {
        self.parents(at);
        self.nodes.insert(at.clone(), Node { ident: Ident::Folder, bytes: 0, was: vec![] });
    }
    fn write(&mut self, at: &Place, scratch: u64, _held: bool) {
        self.parents(at);
        let ident = Ident::Scratch(scratch);
        self.nodes.insert(at.clone(), Node { bytes: self.bytes(&ident), ident, was: vec![] });
    }
    fn delete(&mut self, at: &Place, _held: bool) {
        self.remove(at);
    }
    fn conflict_name(&self, s: &Place) -> Place {
        (1..).map(|n| Place { space: s.space.clone(), path: format!("{} (conflict {n})", s.path) }).find(|c| self.at(c) == Ident::Nothing).unwrap()
    }
}

#[derive(Clone)]
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// One operation as data: its kind and the picks it makes, read against the
/// state when it runs (so a sequence with operations taken out still runs)
#[derive(Clone, Copy, Debug)]
struct Op {
    kind: u8,
    picks: [u64; 4],
}

const KINDS: u64 = 23;

fn ops_of(seed: u64, n: usize) -> Vec<Op> {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    (0..n).map(|_| Op { kind: (r.next() % KINDS) as u8, picks: [r.next(), r.next(), r.next(), r.next()] }).collect()
}

fn pick<T: Clone>(v: &[T], p: u64) -> Option<T> {
    (!v.is_empty()).then(|| v[(p % v.len() as u64) as usize].clone())
}

type Check = Result<(), (&'static str, String)>;

fn fail<T>(cause: &'static str, more: String) -> Result<T, (&'static str, String)> {
    Err((cause, more))
}

/// A disk that keeps what was flushed; the rest may be there or not
#[derive(Clone, Default)]
struct Mem {
    // each segment's bytes, and how many are flushed
    files: BTreeMap<u64, (Vec<u8>, usize)>,
    // files deleted, back after a power cut
    back: BTreeMap<u64, Vec<u8>>,
    tips: Vec<Vec<u8>>,
    // the errors to come: a write that stops after so many bytes, a flush
    // that loses what was not flushed, or some of it
    errors: Vec<Error>,
    // since the last one no flush went through
    refused: bool,
    // a broken record is no wonder
    rough: bool,
    // as last read, until something changes
    read: RefCell<Option<Rc<ReadBack>>>,
}

#[derive(Clone, Copy)]
enum Error {
    // this one goes through
    None,
    Write(usize),
    Flush(usize),
}

// damage that costs one entry at most
const ONE: &str = "a record of the last segment broken or dropped";

const HEADER: &[u8] = b"a header";

fn key(index: u64) -> [u8; 32] {
    *blake3::hash(&index.to_le_bytes()).as_bytes()
}

impl Disk for Mem {
    fn key(&mut self, index: u64) -> ([u8; 32], Vec<u8>) {
        (key(index), HEADER.to_vec())
    }
    fn append(&mut self, index: u64, bytes: &[u8]) -> bool {
        self.read.take();
        let f = &mut self.files.entry(index).or_default().0;
        if let Some(Error::Write(n)) = self.errors.last() {
            f.extend(&bytes[..n % bytes.len()]);
            self.errors.pop();
            (self.rough, self.refused) = (true, true);
            return false;
        }
        f.extend(bytes);
        self.through();
        true
    }
    fn flush(&mut self, index: u64) -> bool {
        self.read.take();
        let (bytes, flushed) = self.files.get_mut(&index).unwrap();
        if let Some(Error::Flush(n)) = self.errors.last() {
            let n = n % (bytes.len() - *flushed + 1);
            bytes[*flushed..*flushed + n].fill(0);
            self.errors.pop();
            (self.rough, self.refused) = (true, true);
            return false;
        }
        *flushed = bytes.len();
        self.through();
        self.refused = false;
        true
    }
    fn tip(&mut self, sealed: &[u8]) {
        self.read.take();
        self.tips.push(sealed.to_vec());
        if self.tips.len() > 2 {
            self.tips.remove(0);
        }
    }
}

impl Mem {
    fn through(&mut self) {
        if let Some(Error::None) = self.errors.last() {
            self.errors.pop();
        }
    }
    fn read(&self) -> Rc<ReadBack> {
        if let Some(r) = &*self.read.borrow() {
            return r.clone();
        }
        let files: Vec<File> = self.files.iter().map(|(i, (b, _))| File { index: *i, key: b.starts_with(HEADER).then(|| key(*i)), bytes: b }).collect();
        let tips: Vec<&[u8]> = self.tips.iter().map(|t| &t[..]).collect();
        let r = Rc::new(read(&Plain, &files, read_tip(&Plain, &TIP, &tips)));
        *self.read.borrow_mut() = Some(r.clone());
        r
    }
    // the power goes: of what was not flushed some is there, some not, some
    // of it nothing but zeros
    fn cut(&mut self, stops: &mut Rng) {
        self.read.take();
        for (b, f) in self.files.values_mut() {
            let n = stops.below(200).min(b.len() - *f);
            b.truncate(*f + n);
            if n > 0 && stops.below(3) == 0 {
                let at = *f + stops.below(n);
                let to = (at + stops.below(60)).min(b.len());
                b[at..to].fill(0);
            }
            *f = b.len();
        }
        self.files.retain(|_, (b, _)| !b.is_empty());
        for (i, b) in std::mem::take(&mut self.back) {
            if stops.below(2) == 0 {
                self.files.insert(i, (b.clone(), b.len()));
            }
        }
        self.rough = true;
        // the last tip was not flushed
        if self.tips.len() == 2 && stops.below(2) == 0 {
            self.tips.pop();
        }
        self.errors.clear();
    }
    // segments needed no more
    fn drop_below(&mut self, oldest: Option<u64>) {
        self.read.take();
        let keep = self.files.split_off(&oldest.unwrap_or(0));
        self.back = std::mem::replace(&mut self.files, keep).into_iter().map(|(i, f)| (i, f.0)).collect();
    }
}

#[derive(Clone)]
struct Device {
    sent: M,
    truth: M,
    disk: Mem,
    w: Writer,
    count: u64,
    fault: Fault,
    // what the person saw since the last flush
    since: Vec<BTreeMap<Place, u64>>,
    // questions not answered
    held: Vec<Vec<u64>>,
    stops: Rng,
    // what happened, told when a failure is run again
    tell: bool,
    trace: Vec<String>,
    // a folder went onto one that stayed
    joined: bool,
    // records were lost, and it was said
    hurt: bool,
    // what the person wrote over or deleted
    over: BTreeSet<u64>,
    // left in a folder that moves: they go where it goes
    loose: BTreeSet<u64>,
    // written beside themselves, as the catalog could not say
    doubled: BTreeSet<u64>,
    // a new file sent again unasked a second time
    more: bool,
    // the spaces the person ever saw each file in
    seen: BTreeSet<(u64, Option<String>)>,
}

fn show(v: &BTreeMap<Place, u64>) -> String {
    v.iter().map(|(p, b)| format!("{}{}={b}", p.space.as_ref().map_or(String::new(), |s| format!("{s}:")), p.path)).collect::<Vec<_>>().join(", ")
}

fn all(_: Of) -> bool {
    true
}

impl Device {
    fn new(fault: Fault, stops: u64) -> Device {
        let mut disk = Mem::default();
        let w = Writer::open(&Plain, &mut disk, TIP, &ReadBack::default(), vec![]);
        let mut d = Device { sent: M::default(), truth: M::default(), disk, w, count: 100, fault, since: vec![], held: vec![], stops: Rng(stops | 1), tell: false, trace: vec![], joined: false, hurt: false, loose: BTreeSet::new(), over: BTreeSet::new(), doubled: BTreeSet::new(), more: false, seen: BTreeSet::new() };
        // the same bytes in two spaces and twice in one, a file of one's own
        // that looks like a conflict copy, a folder that does
        let start = [
            (Place::own("Top/n0"), 10),
            (Place::own("Top/n0 (conflict 1)"), 11),
            (Place::own("Top/n1 (conflict 1)"), 0),
            (Place::own("Top/n1 (conflict 1)/n1"), 12),
            (Place::own("Top/n2"), 13),
            (Place::own("Top/d"), 0),
            (Place::own("Top/d/n3"), 14),
            (Place::space("s", "Top/n0"), 13),
            (Place::space("s", "Top/n1"), 13),
            (Place::space("s", "Top/n2"), 15),
            (Place::space("t", "Top/n0"), 13),
            (Place::space("t", "Top/n4"), 16),
        ];
        for (p, b) in start {
            let n = d.sent.stored(&p, b);
            d.sent.nodes.insert(p, n);
        }
        d.truth = d.sent.clone();
        d.since = vec![d.truth.view()];
        d
    }
    fn note(&mut self, what: impl FnOnce() -> String) {
        if self.tell {
            self.trace.push(what());
        }
    }
    fn say(&mut self, e: Action) -> u64 {
        let n = self.w.seq() + 1;
        self.note(|| format!("  {n} {e:?}"));
        self.w.say(&Plain, &mut self.disk, "model", e)
    }
    // whether it is kept: told to the person only then
    fn flush(&mut self) -> bool {
        let kept = self.w.flush(&Plain, &mut self.disk);
        self.told(kept)
    }
    fn told(&mut self, kept: bool) -> bool {
        if !kept {
            self.note(|| "  not kept".to_string());
        }
        if kept {
            self.since = vec![self.truth.view()];
        }
        kept
    }
    fn turn(&mut self, sent: bool) -> bool {
        if self.disk.errors.is_empty() && self.stops.next() % 4 == 0 {
            // the mark, its flush and maybe the new segment go through
            let n = self.stops.below(4096);
            self.disk.errors = if n % 2 == 0 { vec![Error::Write(n), Error::None, Error::None] } else { vec![Error::Flush(n), Error::None, Error::None, Error::None] };
        }
        let kept = self.w.turn(&Plain, &mut self.disk, sent);
        if kept && sent {
            self.disk.drop_below(self.w.oldest());
        }
        self.told(kept)
    }
    fn read(&self) -> Rc<ReadBack> {
        self.disk.read()
    }
    fn entries(&self) -> Vec<Entry> {
        self.read().entries.clone()
    }
    fn replayed(&self, rb: &ReadBack) -> (M, Replayed) {
        let mut t = self.sent.clone();
        t.scratches = self.truth.scratches.clone();
        let r = replay(&rb.entries, rb.missing, &mut t, &all);
        (t, r)
    }
    fn folders(&self, m: &M) -> Vec<Place> {
        let mut v = vec![Place::own("Top"), Place::space("s", "Top"), Place::space("t", "Top")];
        v.extend(m.nodes.iter().filter(|(_, n)| n.bytes == 0).map(|(p, _)| p.clone()));
        v
    }
    fn a_place(&self, m: &M, p: u64, q: u64) -> Place {
        pick(&self.folders(m), p).unwrap().join(&format!("n{}", q % 5))
    }
    fn refused(&self, s: &Place) -> bool {
        !self.truth.writable(s.space.as_deref())
    }
    fn new_bytes(&mut self) -> u64 {
        self.count += 1;
        self.count
    }
    // after a stop or a send the folder shows the store's versions
    fn adopt(&mut self, m: M) {
        self.truth = M { scratches: self.truth.scratches.clone(), ..m };
    }

    /// The state after a stop now is the one before or after the operation
    fn check(&mut self, before: &BTreeMap<Place, u64>) -> Check {
        let want = self.truth.view();
        let rb = self.read();
        if rb.missing || (rb.torn && !self.disk.rough) {
            return fail("a whole journal is said to miss something", String::new());
        }
        // what could not be written is known here only
        let (got, _) = self.replayed(&rb);
        let known = |v: &BTreeMap<Place, u64>| self.disk.refused && self.since.iter().any(|s| self.alike(v, s));
        if !self.alike(&got.view(), &want) && !self.alike(&got.view(), before) && !known(&got.view()) {
            return fail("a kill gives neither the state before nor after", format!("\n got {}\nwant {}", show(&got.view()), show(&want)));
        }
        let mut disk = self.disk.clone();
        disk.cut(&mut self.stops);
        let rb = disk.read();
        if rb.missing {
            return fail("a power cut is taken for damage", String::new());
        }
        let (got, _) = self.replayed(&rb);
        if ![&want, before].into_iter().chain(&self.since).any(|v| self.alike(&got.view(), v)) {
            return fail("a power cut gives a state that was never there", format!("\n got {}\nwant {}", show(&got.view()), show(&want)));
        }
        if self.stops.next() % 4 == 0 {
            self.damaged()?;
        }
        if self.stops.next() % 8 == 0 {
            let mut d = self.clone();
            if let Err(e) = d.meddled() {
                self.trace = d.trace;
                return Err(e);
            }
        }
        Ok(())
    }

    /// One kind of damage to what is on the disk
    fn damage(&mut self) -> &'static str {
        let (newest, was) = self.disk.files.last_key_value().map(|(i, f)| (*i, f.clone())).unwrap();
        let what = self.damage_one();
        self.disk.files.values_mut().for_each(|(b, f)| *f = b.len());
        self.disk.rough = true;
        self.disk.read.take();
        // a power cut may take the last tip too; the newest segment says how
        // far the others went
        if self.disk.files.get(&newest) == Some(&was) && self.disk.tips.len() == 2 && self.stops.below(2) == 0 {
            self.disk.tips.pop();
        }
        what
    }
    fn damage_one(&mut self) -> &'static str {
        let all: Vec<u64> = self.disk.files.keys().copied().collect();
        let which = all[self.stops.below(all.len())];
        let stops = &mut self.stops;
        let b = &mut self.disk.files.get_mut(&which).unwrap().0;
        let mut starts = vec![];
        let mut at = HEADER.len();
        while at + 36 <= b.len() {
            starts.push(at);
            at += 36 + u32::from_le_bytes(b[at + 32..at + 36].try_into().unwrap()) as usize;
        }
        let i = stops.below(starts.len());
        starts.push(at.min(b.len()));
        match stops.below(8) {
            0 if !b.is_empty() => {
                let at = stops.below(b.len());
                b[at] ^= 1 << stops.below(8);
                "a byte"
            }
            1 if b.len() >= HEADER.len() => {
                b[stops.below(HEADER.len())] ^= 0x41;
                "a header byte"
            }
            2 if starts.len() > 1 => {
                b[starts[i] + 32 + stops.below(4)] ^= 1 << stops.below(8);
                if i > 0 && Some(&which) == all.last() { ONE } else { "a length" }
            }
            3 => {
                let at = stops.below(b.len());
                b.truncate(at);
                "a cut"
            }
            4 if starts.len() > 1 => {
                b.drain(starts[i]..starts[i + 1]);
                if i > 0 && Some(&which) == all.last() { ONE } else { "a record dropped" }
            }
            5 if i + 2 < starts.len() => {
                b[starts[i]..starts[i + 2]].rotate_left(starts[i + 1] - starts[i]);
                "two records swapped"
            }
            6 => {
                self.disk.tips.clear();
                "the tips lost"
            }
            _ => {
                self.disk.files.remove(&which);
                "a segment lost"
            }
        }
    }

    /// All there, or said
    fn damaged(&mut self) -> Check {
        let mut d = self.clone();
        if !d.flush() {
            return Ok(());
        }
        let whole = d.read().entries.len();
        let what = d.damage();
        let rb = d.read();
        if what == ONE && rb.entries.len() + 1 < whole {
            return fail("one record lost takes others along", format!(" {} of {whole}", rb.entries.len()));
        }
        let (got, r) = d.replayed(&rb);
        if !rb.missing {
            if !self.alike(&got.view(), &d.truth.view()) {
                return fail("damage lost something and nothing said so", format!(" ({what})"));
            }
            return Ok(());
        }
        // what is left of moves and deletes waits for an answer
        let answered: BTreeSet<u64> = rb.entries.iter().filter_map(|e| if let Action::Answered { seqs, .. } = &e.action { Some(seqs.clone()) } else { None }).flatten().collect();
        for c in r.changes.iter().filter(|c| !c.held && c.from != c.to) {
            let e = rb.entries.iter().find(|e| e.seq == c.of.seq);
            if e.is_some_and(|e| matches!(e.action, Action::Deleted { .. } | Action::Moved { .. }) && !answered.contains(&e.seq)) {
                return fail("a delete or a move is applied unasked though records are missing", format!(" ({what}) {c:?}"));
            }
        }
        // and still does after the next start
        d.note(|| format!("  {what}"));
        d.settle(got, r)?;
        let rb = d.read();
        let (_, r) = d.replayed(&rb);
        let bad = r.changes.iter().find(|c| !c.held && c.from != c.to && rb.entries.iter().any(|e| e.seq == c.of.seq && e.program == "model" && matches!(e.action, Action::Deleted { .. } | Action::Moved { .. }) && !answered.contains(&e.seq)));
        if rb.missing || bad.is_some() {
            self.trace = d.trace;
            return fail("what waits for an answer is applied after the next start", format!(" missing {} {bad:?}", rb.missing));
        }
        Ok(())
    }

    /// Another device changed what this one did not see before the stop; the
    /// person goes on after it, and everything is sent
    fn meddled(&mut self) -> Check {
        if !self.flush() {
            return Ok(());
        }
        let (was, here) = (self.sent.clone(), self.truth.clone());
        let mut new = BTreeSet::new();
        for _ in 0..1 + self.stops.below(3) {
            let files: Vec<Place> = self.sent.nodes.keys().cloned().collect();
            let Some(p) = pick(&files, self.stops.next()) else { continue };
            let picks = [self.stops.next(), self.stops.next()];
            let to = self.a_place(&self.sent, picks[0], picks[1]);
            match self.stops.below(4) {
                0 if self.sent.nodes[&p].bytes != 0 => {
                    let b = self.new_bytes();
                    new.insert(b);
                    let n = self.sent.stored(&p, b);
                    self.note(|| format!("  another device writes {p:?} = {b}"));
                    self.sent.nodes.insert(p, n);
                }
                1 if self.sent.at(&to) == Ident::Nothing => {
                    let b = self.new_bytes();
                    new.insert(b);
                    let n = self.sent.stored(&to, b);
                    self.note(|| format!("  another device makes {to:?} = {b}"));
                    self.sent.nodes.insert(to, n);
                }
                2 if self.sent.nodes[&p].bytes != 0 => {
                    self.note(|| format!("  another device deletes {p:?}"));
                    self.sent.remove(&p);
                }
                3 if self.sent.nodes[&p].bytes != 0 && self.sent.at(&to) == Ident::Nothing => {
                    self.note(|| format!("  another device moves {p:?} to {to:?}"));
                    let n = self.sent.stored(&to, self.sent.nodes[&p].bytes);
                    self.sent.remove(&p);
                    self.sent.nodes.insert(to, n);
                }
                _ => {}
            }
        }
        let theirs = self.sent.clone();
        let rb = self.read();
        let (got, r) = self.replayed(&rb);
        self.judged(&was, &here, &theirs, &new, &got, &r)?;
        self.settle(got, r)?;
        let again = self.replayed(&self.read()).0;
        if !self.alike(&again.view(), &self.truth.view()) {
            return fail("a second stop after a conflict gives something else", format!("\n first {}\nsecond {}", show(&self.truth.view()), show(&again.view())));
        }
        // sent bit by bit, a stop anywhere: the same
        for n in 0..200 {
            if !self.send(n % 4)? {
                break;
            }
        }
        Ok(())
    }

    // `got` against what each side did; bytes that exist once only
    fn judged(&self, was: &M, here: &M, theirs: &M, new: &BTreeSet<u64>, got: &M, r: &Replayed) -> Check {
        let ctx = || format!("\n here {}\n  was {}\ntheirs {}\n  got {}\n{r:?}", show(&here.view()), show(&was.view()), show(&theirs.view()), show(&got.view()));
        let one = |m: &M, b: u64| if let [p] = &m.places_of(b)[..] { Some(p.clone()) } else { None };
        for b in here.nodes.values().chain(was.nodes.values()).chain(theirs.nodes.values()).map(|n| n.bytes).filter(|b| *b > 13).collect::<BTreeSet<_>>() {
            if self.hurt || self.doubled.contains(&b) {
                if !here.places_of(b).is_empty() && was.places_of(b).is_empty() && got.places_of(b).is_empty() {
                    return fail("something written here is lost", format!(" {b}{}", ctx()));
                }
                continue;
            }
            let unsure = r.changes.iter().any(|c| c.held && c.to.as_ref().is_some_and(|p| got.nodes.get(p).is_some_and(|n| n.bytes == b)));
            let (h, w, t, g) = (one(here, b), one(was, b), one(theirs, b), got.places_of(b));
            let stuck = !r.dropped.is_empty() && !theirs.view_only.is_empty();
            // what another device put somewhere is not our doing
            let has = |m: &M, p: &Place| m.nodes.get(p).is_some_and(|n| n.bytes == b);
            let theirs_too = g.iter().filter(|p| has(theirs, p) && !has(was, p) && !has(here, p)).count();
            // a move half done whose copy another device took elsewhere: both
            // are kept, and said
            let stuck = stuck || ((!r.dropped.is_empty() || was.places_of(b).len() >= g.len()) && theirs.places_of(b).len() >= g.len());
            if g.len() > 1.max(here.places_of(b).len()) + theirs_too && !unsure && !stuck {
                return fail("something is there twice", format!(" {b}{}", ctx()));
            }
            // what is in a folder goes where the folder goes
            let along = |p: &Place| r.changes.iter().any(|c| c.to.as_ref().is_some_and(|x| p.below(x).is_some()) && c.from.as_ref().is_some_and(|x| theirs.places_of(b).iter().any(|t| t.below(x).is_some())));
            let kept_out = h.as_ref().is_some_and(|h| !theirs.writable(h.space.as_deref()));
            let space_ok = |p: &Place| kept_out || (!r.dropped.is_empty() && self.seen.contains(&(b, p.space.clone()))) || along(p) || here.places_of(b).iter().any(|h| h.space == p.space) || theirs.places_of(b).iter().any(|t| t.space == p.space);
            if let Some(p) = g.first().filter(|p| !space_ok(p)) {
                return fail("bytes are in a space they were not in", format!(" {b} {p:?}{}", ctx()));
            }
            if new.contains(&b) && t.is_some() && g.is_empty() {
                return fail("another device's change is lost", format!(" {b}{}", ctx()));
            }
            if h.is_some() && was.places_of(b).is_empty() && g.is_empty() {
                return fail("something written here is lost", format!(" {b}{}", ctx()));
            }
            // written over by another device where we had put it, or one of
            // two copies taken off by each
            let over = h.as_ref().is_some_and(|h| has(was, h) && !has(theirs, h) && (theirs.at(h) != Ident::Nothing || t.as_ref().is_some_and(|t| has(was, t))));
            if h.is_some() && t.is_some() && g.is_empty() && !over {
                return fail("something both have is lost", format!(" {b}{}", ctx()));
            }
            if h.is_some() && h == w && h == t && g.first() != h.as_ref() {
                return fail("something nobody touched moved", format!(" {b}{}", ctx()));
            }
            let kept_out = w.as_ref().is_some_and(|w| !theirs.writable(w.space.as_deref()));
            if h.is_none() && w.is_some() && w == t && !kept_out && !g.is_empty() && r.dropped.is_empty() && !unsure {
                return fail("something deleted here is back", format!(" {b}{}", ctx()));
            }
            if w.is_some() && h == w && t.is_none() && !g.is_empty() && !unsure {
                return fail("something deleted elsewhere is back", format!(" {b}{}", ctx()));
            }
        }
        Ok(())
    }

    // as the app starts again: what the replay changed is written down
    fn settle(&mut self, got: M, r: Replayed) -> Check {
        self.seen.extend(got.nodes.iter().map(|(p, n)| (n.bytes, p.space.clone())));
        self.joined |= r.dropped.iter().any(|of| of.part != 0);
        self.adopt(got);
        let settled = if self.fault == Fault::NotSettled { vec![] } else { r.settled };
        let back = self.read();
        self.more |= settled.iter().any(|a| matches!(a, Action::Unsent { of, unsure: true } if back.entries.iter().any(|e| e.action == Action::Unsent { of: *of, unsure: true })));
        let from = back.entries.last().map_or(back.end, |e| e.seq);
        for (i, a) in settled.iter().enumerate() {
            self.note(|| format!("  {} {a:?}", from + 1 + i as u64));
        }
        if self.stops.next() % 4 == 0 {
            let n = self.stops.below(4096);
            self.disk.errors.push(if n % 2 == 0 { Error::Write(n) } else { Error::Flush(n) });
        }
        self.w = Writer::open(&Plain, &mut self.disk, TIP, &back, settled);
        while !self.w.kept() {
            self.unkept(&back)?;
            self.w.flush(&Plain, &mut self.disk);
        }
        self.disk.drop_below(self.w.oldest());
        self.told(true);
        if self.more {
            return fail("a new file is sent again unasked more than once", String::new());
        }
        Ok(())
    }

    // a new segment begun and cut short changes nothing
    fn unkept(&self, back: &ReadBack) -> Check {
        let rb = self.read();
        let got = self.replayed(&rb).0.view();
        if (rb.missing && !back.missing) || (!rb.missing && rb.entries.len() < back.entries.len()) || !self.alike(&got, &self.truth.view()) {
            return fail("a start cut short changes something", format!(" missing {} {}\n got {}\nwant {}", rb.missing, back.missing, show(&got), show(&self.truth.view())));
        }
        Ok(())
    }

    /// One change (and what must go with it) sent; `how`: 0 whole, 1 its
    /// answer never heard, 2 a move between two storages stopped half way.
    /// False: nothing to send
    fn send(&mut self, how: u64) -> Result<bool, (&'static str, String)> {
        let entries = self.entries();
        let (_, r) = self.replayed(&ReadBack { entries: entries.clone(), ..Default::default() });
        let by: BTreeMap<Of, &Change> = r.changes.iter().map(|c| (c.of, c)).collect();
        // everything a change waits for, itself too; none if some of it is held
        let whole = |c: &Change| {
            let (mut set, mut todo) = (BTreeSet::new(), vec![c.of]);
            while let Some(s) = todo.pop() {
                if let Some(c) = by.get(&s).filter(|_| set.insert(s)) {
                    if c.held {
                        return None;
                    }
                    todo.extend(&c.after);
                }
            }
            Some(set)
        };
        let ready: Vec<BTreeSet<Of>> = r.changes.iter().filter_map(whole).collect();
        let least = ready.iter().map(|s| s.len()).min().unwrap_or(0);
        let ready: Vec<_> = ready.into_iter().filter(|s| s.len() == least).collect();
        let Some(set) = pick(&ready, self.stops.next()) else { return Ok(false) };
        let version = self.sent.version;
        let own = |c: &Change| c.to.as_ref().is_some_and(|p| p.space.is_none());
        let mut next: Vec<(Of, Option<(u64, u64)>)> = set.iter().filter(|s| !by[s].sent).enumerate().map(|(i, s)| (*s, own(by[s]).then_some((1, version + 1 + i as u64)))).collect();
        // places to be cleared in a space
        let clears: Vec<(Place, u64)> = set.iter().filter(|s| by[s].sent).flat_map(|s| by[s].clear.clone()).filter(|p| p.space.is_some()).filter_map(|p| Some((p.clone(), self.sent.nodes.get(&p)?.bytes))).collect();
        self.loose = clears.iter().filter(|(p, _)| r.changes.iter().any(|c| c.from.as_ref().is_some_and(|f| c.from != c.to && p.below(f).is_some()))).map(|c| c.1).collect();
        next.extend(set.iter().filter(|s| by[s].sent).map(|s| (*s, None)));
        next.sort_by_key(|n| n.1.is_none());
        self.note(|| format!("  sends {set:?} ({how})"));
        if self.fault != Fault::SentBeforeFlushed {
            for (of, id) in &next {
                self.say(Action::Sending { of: *of, id: *id, what: by[of].what.clone() });
            }
            if !self.flush() {
                return Ok(false);
            }
        }
        let same = self.truth.view();
        // what cannot be told from another member's stays
        let here = self.truth.clone();
        let kept = |sent: &M| {
            let mut v = same.clone();
            for (p, _) in &clears {
                if let Some(n) = sent.nodes.get(p) {
                    // and ours, put there since, goes beside it
                    let ours: Vec<(Place, u64)> = v.iter().filter(|(q, _)| at_or_below(q, p)).map(|(q, b)| (q.clone(), *b)).collect();
                    let beside = here.conflict_name(p);
                    for (q, b) in ours {
                        v.remove(&q);
                        v.insert(Place { path: format!("{}{}", beside.path, &q.path[p.path.len()..]), ..q }, b);
                    }
                    v.insert(p.clone(), n.bytes);
                    // its folder stays with it
                    let mut dir = p.parent();
                    while let Some(d) = dir.filter(|d| d.path != "Top") {
                        dir = d.parent();
                        v.insert(d, 0);
                    }
                }
            }
            v
        };
        self.check_kill(&kept(&self.sent), "a stop before a change is sent changes something")?;

        // refused, and its id taken by another commit of this device
        if how == 3 {
            let (b, to) = (self.new_bytes(), Place::own(&format!("Top/other{}", self.count)));
            self.sent.version += 1;
            let n = Node { ident: Ident::Stored(1, self.sent.version), bytes: b, was: vec![] };
            self.sent.known.insert(n.ident.clone(), b);
            self.sent.versions.insert(self.sent.version, (to.clone(), n.ident.clone()));
            self.sent.nodes.insert(to.clone(), n);
            let mut want = kept(&self.sent);
            want.insert(to, b);
            self.check_kill(&want, "a refused change is taken for a sent one")?;
            self.restart()?;
            self.twice(&self.truth.clone());
            return Ok(true);
        }

        let before = self.sent.clone();
        let mut store = self.sent.clone();
        store.scratches = self.truth.scratches.clone();
        let done = replay(&entries, false, &mut store, &|s| set.contains(&s));
        store.version += set.len() as u64;
        let mut landed = BTreeMap::new();
        for (p, n) in store.nodes.clone() {
            if n.bytes != 0 && before.nodes.get(&p).is_none_or(|b| b.ident != n.ident) {
                let c = done.changes.iter().find(|c| c.to.as_ref() == Some(&p));
                let id = c.and_then(|c| next.iter().find(|x| x.0 == c.of)?.1);
                let mut new = match id {
                    Some((d, v)) => {
                        store.known.insert(Ident::Stored(d, v), n.bytes);
                        Node { ident: Ident::Stored(d, v), bytes: n.bytes, was: vec![] }
                    }
                    None => store.stored(&p, n.bytes),
                };
                if !matches!(n.ident, Ident::Scratch(_)) {
                    new.was = [n.was.clone(), vec![n.ident.clone()]].concat();
                }
                store.nodes.insert(p, new);
            }
        }
        for c in &done.changes {
            let at = c.to.as_ref().map(|p| (p.clone(), store.at(p)));
            if let (Some((_, Some((_, v)))), Some(at)) = (next.iter().find(|x| x.0 == c.of), &at) {
                store.versions.insert(*v, at.clone());
            }
            landed.insert(c.of, at);
        }
        store.scratches.clear();
        // between two storages the old place is cleared once the copy is
        // written down
        let mut left = BTreeSet::new();
        for c in done.changes.iter().filter(|c| !by[&c.of].sent) {
            if let (Some(f), Some(t)) = (&c.from, &c.to) {
                // a folder of one's own went in one commit, this file in it
                let along = done.changes.iter().filter_map(|c| Some((c.from.as_ref()?, c.to.as_ref()?))).find_map(|(a, b)| Some(b.join(f.below(a).filter(|_| a.space.is_none() && b.space.is_none())?)));
                let old = along.unwrap_or(f.clone());
                // a folder that goes too goes empty
                let whole = how == 0 && done.changes.iter().any(|d| d.of != c.of && d.from.as_ref().is_some_and(|d| old.below(d).is_some()));
                if !whole && f.space != t.space && store.at(&old) == Ident::Nothing && before.nodes.get(f).is_some_and(|n| n.bytes != 0 && store.nodes.get(t).is_some_and(|x| x.bytes == n.bytes)) {
                    store.nodes.insert(old, before.nodes[f].clone());
                    left.insert(c.of);
                }
            }
        }
        self.sent = store;
        if how == 4 {
            self.sent.versions.clear();
            self.sent.cut = self.sent.version;
            let (got, r) = self.replayed(&self.read());
            // asked, or beside: nothing lost, nothing written over
            let all = |v: &BTreeMap<Place, u64>| v.values().filter(|b| **b != 0).copied().collect::<BTreeSet<u64>>();
            let lost: Vec<u64> = all(&same).union(&all(&self.sent.view())).filter(|b| !all(&got.view()).contains(b)).copied().collect();
            if lost.iter().any(|b| same.values().any(|x| x == b)) {
                return fail("a change the catalog cannot vouch for is done unasked", format!(" {lost:?}\n got {}\nwant {}\n{r:?}", show(&got.view()), show(&same)));
            }
            self.twice(&got);
            self.settle(got, r)?;
            return Ok(true);
        }
        // another member puts the same there before the next start
        if how == 1 && self.stops.next() % 2 == 0 {
            for (p, b) in &clears {
                if self.sent.at(p) == Ident::Nothing {
                    let n = self.sent.stored(p, *b);
                    self.sent.nodes.insert(p.clone(), n);
                }
            }
        }
        self.check_kill(&kept(&self.sent), "a change whose answer was not heard is done again")?;
        if how != 0 {
            self.restart()?;
            self.twice(&self.truth.clone());
            return Ok(true);
        }
        for (of, at) in landed.into_iter().filter(|(s, _)| set.contains(s)) {
            self.say(if by[&of].sent { Action::Cleared { of, whole: true } } else { Action::Retired { of, landed: at, left: !left.contains(&of) } });
        }
        self.check_kill(&same, "a change sent and written down is done again")?;
        let (got, _) = self.replayed(&self.read());
        self.adopt(got);
        Ok(true)
    }

    // of two folders joined, which of two files of one name went beside is
    // not kept
    fn alike(&self, a: &BTreeMap<Place, u64>, b: &BTreeMap<Place, u64>) -> bool {
        let plain = |v: &BTreeMap<Place, u64>| {
            let mut v: Vec<_> = v.iter().map(|(p, b)| (p.space.clone(), p.path.replace(" (conflict 1)", "").replace(" (conflict 2)", "").replace(" (conflict 3)", ""), *b)).collect();
            v.sort();
            if !self.doubled.is_empty() {
                v.dedup();
            }
            v
        };
        let all = |v: &BTreeMap<Place, u64>| v.values().copied().filter(|b| *b != 0).collect::<BTreeSet<u64>>();
        let firm = |v: &BTreeMap<Place, u64>| v.iter().filter(|(_, b)| **b != 0 && !self.loose.contains(b)).map(|(p, b)| (p.clone(), *b)).collect::<Vec<_>>();
        let there = |v: &BTreeMap<Place, u64>| v.values().filter(|b| self.loose.contains(b)).count();
        a == b || (!self.loose.is_empty() && firm(a) == firm(b) && there(a) == there(b)) || (self.hurt && all(b).difference(&all(a)).all(|b| self.over.contains(b))) || ((self.joined || !self.doubled.is_empty()) && plain(a) == plain(b))
    }

    // both kept where nobody can say
    fn twice(&mut self, got: &M) {
        self.doubled.extend(got.nodes.values().map(|n| n.bytes).filter(|b| *b != 0 && got.places_of(*b).len() > 1));
    }

    fn check_kill(&self, want: &BTreeMap<Place, u64>, cause: &'static str) -> Check {
        for cut in [self.disk.refused, true] {
            let mut disk = self.disk.clone();
            if cut && disk.files.values().any(|(b, f)| b.len() > *f) {
                disk.read.take();
                disk.files.values_mut().for_each(|(b, f)| b.truncate(*f));
            }
            let got = self.replayed(&disk.read()).0.view();
            if !self.alike(&got, want) && !(cut && self.since.iter().any(|v| self.alike(&got, v))) {
                return fail(cause, format!("\n got {}\nwant {}", show(&got), show(want)));
            }
        }
        Ok(())
    }

    fn restart(&mut self) -> Check {
        let (got, r) = self.replayed(&self.read());
        self.settle(got, r)?;
        Ok(())
    }

    /// Whether another device's change at a place meets none of ours
    fn untouched(&self, p: &Place, changes: &[Change]) -> bool {
        changes.iter().flat_map(|c| c.from.iter().chain(&c.to)).all(|q| !at_or_below(p, q) && !at_or_below(q, p))
    }

    fn step(&mut self, op: Op) -> Check {
        let [a, b, c, e] = op.picks;
        let before = self.truth.view();
        // the drive sends and asks nothing while its journal is not kept
        if (10..=19).contains(&op.kind) && op.kind != 15 && !self.flush() {
            return Ok(());
        }
        match op.kind {
            0 | 1 => {
                let p = self.a_place(&self.truth, a, b);
                if self.truth.at(&p) != Ident::Nothing || self.refused(&p) {
                    return Ok(());
                }
                if self.fault != Fault::FoldersNotKept {
                    self.say(Action::Made { at: p.clone() });
                }
                self.truth.make(&p, false);
            }
            2..=4 => {
                let files: Vec<Place> = self.truth.nodes.keys().cloned().collect();
                let p = if c % 2 == 0 { pick(&files, a) } else { None }.unwrap_or_else(|| self.a_place(&self.truth, a, b));
                if self.truth.at(&p) == Ident::Folder || self.refused(&p) {
                    return Ok(());
                }
                let scratch = self.new_bytes();
                // the same bytes again, on purpose
                let bytes = if e % 6 == 0 { 13 } else { scratch };
                self.truth.scratches.insert(scratch, bytes);
                self.say(Action::Wrote { at: p.clone(), scratch, base: self.truth.at(&p), map: [0; 32] });
                self.truth.write(&p, scratch, false);
            }
            5..=7 => {
                let files: Vec<Place> = self.truth.nodes.keys().cloned().collect();
                let Some(from) = pick(&files, a) else { return Ok(()) };
                let to = if e % 3 == 0 { pick(&files, b).unwrap() } else { self.a_place(&self.truth, b, c) };
                let (met_from, met_to) = (self.truth.at(&from), self.truth.at(&to));
                let over_ok = met_to == Ident::Nothing || (met_from == Ident::Folder) == (met_to == Ident::Folder) && (met_to != Ident::Folder || self.truth.empty(&to));
                if at_or_below(&to, &from) || at_or_below(&from, &to) || !over_ok || self.refused(&from) || self.refused(&to) {
                    return Ok(());
                }
                if self.fault == Fault::DeleteBeforeMove && met_to != Ident::Nothing {
                    self.say(Action::Deleted { at: to.clone(), met: met_to, guarded: false });
                    self.truth.remove(&to);
                    self.check_kill(&before, "a stop inside a move over a file loses it")?;
                    self.say(Action::Moved { from: from.clone(), to: to.clone(), met_from, met_to: Ident::Nothing });
                } else {
                    self.say(Action::Moved { from: from.clone(), to: to.clone(), met_from, met_to });
                }
                self.truth.moved(&from, &to);
            }
            8 | 9 => {
                let files: Vec<Place> = self.truth.nodes.keys().filter(|p| self.truth.at(p) != Ident::Folder || self.truth.empty(p)).cloned().collect();
                let Some(p) = pick(&files, a).filter(|p| !self.refused(p)) else { return Ok(()) };
                let met = self.truth.at(&p);
                if self.fault != Fault::DeleteNotKept {
                    self.say(Action::Deleted { at: p.clone(), met, guarded: false });
                }
                self.truth.remove(&p);
            }
            10 => {}
            11..=13 => {
                self.send(a % 5)?;
            }
            14 => {
                // another device's change where nothing waits here
                self.flush();
                let changes = self.replayed(&self.read()).1.changes;
                let files: Vec<Place> = self.sent.nodes.iter().filter(|(p, n)| n.bytes != 0 && self.untouched(p, &changes)).map(|(p, _)| p.clone()).collect();
                let bytes = self.new_bytes();
                let p = match pick(&files, a) {
                    Some(p) if b % 2 == 0 => p,
                    _ => {
                        let p = self.a_place(&self.sent, a, b);
                        if self.sent.at(&p) != Ident::Nothing || self.truth.at(&p) != Ident::Nothing || !self.untouched(&p, &changes) {
                            return Ok(());
                        }
                        p
                    }
                };
                self.note(|| format!("  another device writes {p:?} = {bytes}"));
                let n = self.sent.stored(&p, bytes);
                self.sent.nodes.insert(p.clone(), n.clone());
                self.truth.nodes.insert(p, n);
                self.since = vec![self.truth.view()];
                let seen = self.truth.view();
                return self.check(&seen);
            }
            15 => {
                // a program deletes many: held back, a question asked
                let ps: Vec<Place> = self.truth.nodes.iter().filter(|(p, n)| n.bytes != 0 && !self.refused(p)).map(|(p, _)| p.clone()).take(1 + b as usize % 5).collect();
                let covered: Vec<u64> = (self.w.seq() + 2..=self.w.seq() + 1 + ps.len() as u64).collect();
                let first = c % 2 == 0;
                let covered: Vec<u64> = covered.iter().map(|s| s - !first as u64).collect();
                if first {
                    self.say(Action::Held { seqs: covered.clone() });
                }
                for p in ps {
                    let was = self.truth.view();
                    self.say(Action::Deleted { at: p.clone(), met: self.truth.at(&p), guarded: true });
                    self.over.extend(was.get(&p));
                    self.truth.remove(&p);
                    self.since.push(self.truth.view());
                    self.check_kill(&was, "").or_else(|_| self.check_kill(&self.truth.view(), "a stop inside a mass delete"))?;
                    let r = self.replayed(&self.read()).1;
                    if let Some(c) = r.changes.iter().find(|c| !c.held && covered.contains(&c.of.seq)) {
                        return fail("a guarded delete does not wait", format!(" {c:?}"));
                    }
                }
                if !first {
                    self.say(Action::Held { seqs: covered.clone() });
                }
                self.held.push(covered);
            }
            16 => {
                let r = self.replayed(&self.read()).1;
                let mut asked: Vec<u64> = if self.held.is_empty() { vec![] } else { self.held.remove(0) };
                let put_back = !asked.is_empty() && b % 2 == 0;
                if asked.is_empty() {
                    asked.extend(&r.held);
                }
                if asked.iter().any(|s| r.changes.iter().any(|c| c.of.seq == *s) && !r.changes.iter().any(|c| c.of.seq == *s && c.held)) {
                    return fail("a delete held back is applied unasked", String::new());
                }
                self.say(Action::Answered { seqs: asked.clone(), put_back });
                self.held.retain(|h| !h.iter().any(|s| asked.contains(s)));
                let (got, r) = self.replayed(&self.read());
                if r.held.iter().any(|s| asked.contains(s)) {
                    return fail("an answered question is asked again", String::new());
                }
                if put_back {
                    // back, and nothing else moved (what was written and
                    // deleted is over the stored one again)
                    let written = |p: &Place| matches!(got.at(p), Ident::Scratch(_));
                    if let Some((p, _)) = self.truth.nodes.iter().find(|(p, n)| n.bytes > 13 && !written(p) && got.places_of(n.bytes).is_empty() && self.truth.places_of(n.bytes) == [(*p).clone()]) {
                        return fail("putting deletes back lost something", format!(" {p:?}"));
                    }
                    self.settle(got, r)?;
                    return Ok(());
                }
            }
            17 => {
                self.sent.view_only.insert("s".into());
                let here = self.truth.clone();
                self.truth.view_only.insert("s".into());
                let (got, r) = self.replayed(&self.read());
                self.judged(&self.sent, &here, &self.sent, &BTreeSet::new(), &got, &r)?;
                self.settle(got, r)?;
            }
            18 => {
                if a % 2 == 0 {
                    self.turn(false);
                } else {
                    // another device's change to anything, and a new start
                    self.meddled_then_on()?;
                }
            }
            20 => {
                // the power goes, and a new start
                let mut stops = Rng(b | 1);
                self.disk.cut(&mut stops);
                let rb = self.read();
                let (got, r) = self.replayed(&rb);
                self.note(|| "  power cut".into());
                if rb.missing || !self.since.iter().any(|v| self.alike(&got.view(), v)) {
                    return fail("a power cut gives a state that was never there", format!("\n got {}\nwant {}", show(&got.view()), show(&before)));
                }
                let known: BTreeSet<u64> = rb.entries.iter().map(|e| e.seq).collect();
                self.held.retain(|h| h.iter().all(|s| known.contains(s)));
                let cut = got.view();
                self.settle(got, r)?;
                return self.check(&cut);
            }
            21 => {
                // the next writes or flushes take errors
                for n in 0..1 + b % 3 {
                    self.disk.errors.push(if (c >> n) % 2 == 0 { Error::Write((e >> n) as usize % 4096) } else { Error::Flush((e >> n) as usize % 4096) });
                }
                let n = self.disk.errors.len();
                self.note(|| format!("  {n} errors to come"));
            }
            22 => {
                // damage, and on from there
                if !self.flush() {
                    return Ok(());
                }
                let mut stops = Rng(b | 1);
                std::mem::swap(&mut stops, &mut self.stops);
                let what = self.damage();
                std::mem::swap(&mut stops, &mut self.stops);
                self.note(|| format!("  damage: {what}"));
                let (got, r) = self.replayed(&self.read());
                self.held.clear();
                let left = got.view();
                self.hurt = true;
                self.settle(got, r)?;
                return self.check(&left);
            }
            _ => {
                // everything sent: a new journal, the old one deleted
                if self.replayed(&self.read()).1.changes.is_empty() && self.truth.view() == self.sent.view() {
                    self.held.clear();
                    self.turn(true);
                }
            }
        }
        let now = self.truth.view();
        if (2..=9).contains(&op.kind) {
            self.over.extend(before.values().filter(|b| !now.values().any(|n| n == *b)));
        }
        self.since.push(now);
        self.seen.extend(self.truth.nodes.iter().map(|(p, n)| (n.bytes, p.space.clone())));
        self.check(&before)
    }

    fn meddled_then_on(&mut self) -> Check {
        self.meddled()
    }
}

struct Failure {
    cause: &'static str,
    message: String,
}

fn run(ops: &[Op], fault: Fault, seed: u64, tell: bool) -> Option<Failure> {
    let mut d = Device::new(fault, seed);
    d.tell = tell;
    for (i, op) in ops.iter().enumerate() {
        // the stops of an operation are its own: others taken out change none
        d.stops = Rng((op.picks[3] ^ seed) | 1);
        d.note(|| format!("operation {i} kind {}", op.kind));
        if let Err((cause, more)) = d.step(*op) {
            return Some(Failure { cause, message: format!("{}\n{cause}{more}", d.trace.join("\n")) });
        }
    }
    None
}

// the shortest sequence that still fails for the same cause
fn shrink(mut ops: Vec<Op>, fault: Fault, seed: u64, cause: &str) -> Vec<Op> {
    let mut chunk = ops.len() / 2;
    while chunk >= 1 {
        let mut i = 0;
        while i < ops.len() {
            let mut fewer = ops.clone();
            fewer.drain(i..(i + chunk).min(ops.len()));
            if run(&fewer, fault, seed, false).is_some_and(|f| f.cause == cause) {
                ops = fewer;
            } else {
                i += chunk;
            }
        }
        chunk /= 2;
    }
    ops
}

// every seed, in parallel; for each cause how many, and the shortest sequence
fn all_failures(seeds: u64, steps: usize, fault: Fault) -> BTreeMap<&'static str, (usize, u64, usize, String)> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() as u64).min(4);
    let found: Vec<(u64, &'static str)> = std::thread::scope(|s| {
        let hands: Vec<_> = (0..threads).map(|t| s.spawn(move || (1..=seeds).filter(|n| n % threads == t).filter_map(|n| run(&ops_of(n, steps), fault, n, false).map(|f| (n, f.cause))).collect::<Vec<_>>())).collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut out: BTreeMap<&'static str, (usize, u64, usize, String)> = BTreeMap::new();
    for (seed, cause) in found {
        let e = out.entry(cause).or_insert((0, seed, usize::MAX, String::new()));
        e.0 += 1;
        if e.0 <= 5 {
            let short = shrink(ops_of(seed, steps), fault, seed, cause);
            if short.len() < e.2 {
                (e.1, e.2, e.3) = (seed, short.len(), run(&short, fault, seed, true).map(|f| f.message).unwrap_or_default());
            }
        }
    }
    out
}

#[test]
fn the_journal_holds_against_stops_everywhere() {
    // many short ones on every build, long ones when asked for
    let (seeds, steps) = std::env::var("JOURNAL_MODEL_RUNS").ok().and_then(|n| n.parse().ok()).map_or((3000, 10), |n| (n, 30));
    let t = std::time::Instant::now();
    let failures = all_failures(seeds, steps, Fault::None);
    eprintln!("{seeds} sequences of {steps} operations in {:?}", t.elapsed());
    let report: Vec<String> = failures.iter().map(|(cause, (n, seed, len, msg))| format!("\n== {cause}: {n} seeds, seed {seed}, {len} operations\n{msg}")).collect();
    assert!(failures.is_empty(), "{} causes:{}", failures.len(), report.join("\n"));
}

#[test]
fn the_model_finds_each_known_fault() {
    for fault in [Fault::DeleteBeforeMove, Fault::FoldersNotKept, Fault::DeleteNotKept, Fault::SentBeforeFlushed, Fault::NotSettled] {
        let found = all_failures(100, 30, fault);
        assert!(!found.is_empty(), "{fault:?} not found");
        for (cause, (n, _, len, _)) in &found {
            eprintln!("{fault:?}: {cause} ({n} seeds, {len} operations)");
        }
    }
}
