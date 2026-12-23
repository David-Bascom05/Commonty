//! The drive's journal (files-drive.md, The journal): what was changed here
//! and not sent yet, one sealed entry after another. Entries are chained by
//! hash and numbered by a seq that only grows; a flush appends a mark. Read
//! back, a break after the last mark is a torn end (a power cut: what follows
//! is dropped), a break before it is damage (said; the later entries that
//! prove themselves on their own are kept). Replay applies each live entry
//! only where the tree still holds what it met, so replaying twice changes
//! nothing.
/// A place in the drive: a path in one's own files (`space` None) or in a
/// shared space
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub space: Option<String>,
    pub path: String,
}

impl Place {
    pub fn own(path: &str) -> Place {
        Place { space: None, path: path.to_string() }
    }
    pub fn space(space: &str, path: &str) -> Place {
        Place { space: Some(space.to_string()), path: path.to_string() }
    }
}

/// The sealing the journal's records use: the app gives storage's, the
/// model a plain stand-in
pub trait Seal {
    fn seal(&self, key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8>;
    fn open(&self, key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>>;
}
use std::collections::{BTreeMap, BTreeSet};

/// What an entry found at a place and acts on
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ident {
    Nothing,
    /// a stored node at a version
    Stored(u64, u64),
    /// a file written here: its scratch
    Scratch(u64),
    /// a folder made here: the seq of the entry that made it
    Folder(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Made { at: Place },
    Wrote { at: Place, scratch: u64, base: Ident, map: [u8; 32] },
    Moved { from: Place, to: Place, met_from: Ident, met_to: Ident },
    /// `guarded`: held back by the guard against mass changes until an
    /// answer covering it is read (its own entry says so, not only the Held)
    Deleted { at: Place, met: Ident, guarded: bool },
    /// the change of these entries is sent
    Retired { seqs: Vec<u64> },
    /// changes the guard against mass changes held back, and the question
    Held { seqs: Vec<u64> },
    /// the person's answer to a held-back question: put back, or go ahead
    Answered { seqs: Vec<u64>, put_back: bool },
    /// everything up to here is on the disk
    Mark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub seq: u64,
    pub program: String,
    pub action: Action,
}

fn put(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn put_spot(out: &mut Vec<u8>, s: &Place) {
    put(out, s.space.as_deref().unwrap_or_default().as_bytes());
    put(out, s.path.as_bytes());
}

fn put_ident(out: &mut Vec<u8>, i: &Ident) {
    match i {
        Ident::Nothing => out.push(0),
        Ident::Stored(n, v) => {
            out.push(1);
            out.extend_from_slice(&n.to_le_bytes());
            out.extend_from_slice(&v.to_le_bytes());
        }
        Ident::Scratch(n) => {
            out.push(2);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Ident::Folder(n) => {
            out.push(3);
            out.extend_from_slice(&n.to_le_bytes());
        }
    }
}

fn put_seqs(out: &mut Vec<u8>, seqs: &[u64]) {
    out.extend_from_slice(&(seqs.len() as u32).to_le_bytes());
    for s in seqs {
        out.extend_from_slice(&s.to_le_bytes());
    }
}

pub fn encode(e: &Entry) -> Vec<u8> {
    let mut out = e.seq.to_le_bytes().to_vec();
    put(&mut out, e.program.as_bytes());
    match &e.action {
        Action::Made { at } => {
            out.push(0);
            put_spot(&mut out, at);
        }
        Action::Wrote { at, scratch, base, map } => {
            out.push(1);
            put_spot(&mut out, at);
            out.extend_from_slice(&scratch.to_le_bytes());
            put_ident(&mut out, base);
            out.extend_from_slice(map);
        }
        Action::Moved { from, to, met_from, met_to } => {
            out.push(2);
            put_spot(&mut out, from);
            put_spot(&mut out, to);
            put_ident(&mut out, met_from);
            put_ident(&mut out, met_to);
        }
        Action::Deleted { at, met, guarded } => {
            out.push(3);
            put_spot(&mut out, at);
            put_ident(&mut out, met);
            out.push(*guarded as u8);
        }
        Action::Retired { seqs } => {
            out.push(4);
            put_seqs(&mut out, seqs);
        }
        Action::Held { seqs } => {
            out.push(5);
            put_seqs(&mut out, seqs);
        }
        Action::Answered { seqs, put_back } => {
            out.push(6);
            put_seqs(&mut out, seqs);
            out.push(*put_back as u8);
        }
        Action::Mark => out.push(7),
    }
    out
}

struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at + n)?;
        self.at += n;
        Some(s)
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn string(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn spot(&mut self) -> Option<Place> {
        let root = self.string()?;
        let path = self.string()?;
        Some(if root.is_empty() { Place::own(&path) } else { Place::space(&root, &path) })
    }
    fn ident(&mut self) -> Option<Ident> {
        Some(match self.u8()? {
            0 => Ident::Nothing,
            1 => Ident::Stored(self.u64()?, self.u64()?),
            2 => Ident::Scratch(self.u64()?),
            3 => Ident::Folder(self.u64()?),
            _ => return None,
        })
    }
    fn seqs(&mut self) -> Option<Vec<u64>> {
        let n = self.u32()? as usize;
        (0..n).map(|_| self.u64()).collect()
    }
}

pub fn decode(b: &[u8]) -> Option<Entry> {
    let mut r = Rd { b, at: 0 };
    let seq = r.u64()?;
    let program = r.string()?;
    let action = match r.u8()? {
        0 => Action::Made { at: r.spot()? },
        1 => {
            let at = r.spot()?;
            let scratch = r.u64()?;
            let base = r.ident()?;
            let map: [u8; 32] = r.take(32)?.try_into().ok()?;
            Action::Wrote { at, scratch, base, map }
        }
        2 => {
            let from = r.spot()?;
            let to = r.spot()?;
            Action::Moved { from, to, met_from: r.ident()?, met_to: r.ident()? }
        }
        3 => Action::Deleted { at: r.spot()?, met: r.ident()?, guarded: r.u8()? == 1 },
        4 => Action::Retired { seqs: r.seqs()? },
        5 => Action::Held { seqs: r.seqs()? },
        6 => {
            let seqs = r.seqs()?;
            Action::Answered { seqs, put_back: r.u8()? == 1 }
        }
        7 => Action::Mark,
        _ => return None,
    };
    (r.at == b.len()).then_some(Entry { seq, program, action })
}

const AAD: &[u8] = b"commonty drive journal v1";

/// One segment's bytes: a header, then records. Each record is the entry
/// sealed with the hash of the record before it bound in, and that hash
/// itself in the clear, so a record whose predecessor is lost still proves
/// itself on its own
pub struct Segment {
    pub index: u64,
    key: [u8; 32],
    last: [u8; 32],
    pub bytes: Vec<u8>,
}

fn hash(b: &[u8]) -> [u8; 32] {
    *blake3::hash(b).as_bytes()
}

impl Segment {
    pub fn new(index: u64, key: [u8; 32], header: &[u8]) -> Segment {
        let mut bytes = Vec::new();
        put(&mut bytes, header);
        // the chain starts from the header: a header changed hides nothing
        let last = hash(&bytes);
        Segment { index, key, last, bytes }
    }

    pub fn key(&self) -> [u8; 32] {
        self.key
    }

    /// A record for `e`, appended; its bytes returned (as the file gets them)
    pub fn append(&mut self, seal: &dyn Seal, e: &Entry) -> Vec<u8> {
        let plain = encode(e);
        let aad = [AAD, &self.index.to_le_bytes(), &self.last].concat();
        let sealed = seal.seal(&self.key, &aad, &plain);
        let mut rec = Vec::with_capacity(36 + sealed.len());
        rec.extend_from_slice(&self.last);
        put(&mut rec, &sealed);
        self.last = hash(&rec);
        self.bytes.extend_from_slice(&rec);
        rec
    }
}

/// A segment read back
#[derive(Debug, Default)]
pub struct ReadBack {
    pub entries: Vec<Entry>,
    /// entries before a flush mark were lost (damage), not a torn end
    pub missing: bool,
}

/// Reads one segment's bytes (after its header) with its key
pub fn read_segment(seal: &dyn Seal, index: u64, key: &[u8; 32], bytes: &[u8]) -> ReadBack {
    let mut out = ReadBack::default();
    let mut at = match bytes.get(0..4) {
        Some(l) => 4 + u32::from_le_bytes(l.try_into().unwrap_or_default()) as usize,
        None => {
            out.missing = !bytes.is_empty();
            return out;
        }
    };
    if at > bytes.len() {
        // a header that cannot be read: damage, said, and every record that
        // proves itself still read
        out.missing = true;
        at = 0;
    }
    // every record that proves itself, in order, with whether it follows
    // the one before it
    let mut good: Vec<(Entry, bool)> = Vec::new();
    let mut last = hash(bytes.get(..at).unwrap_or_default());
    while at + 36 <= bytes.len() {
        let prev: [u8; 32] = bytes[at..at + 32].try_into().unwrap_or_default();
        let len = u32::from_le_bytes(bytes[at + 32..at + 36].try_into().unwrap_or_default()) as usize;
        let end = at + 36 + len;
        let opened = bytes.get(at + 36..end).and_then(|sealed| {
            let aad = [AAD, &index.to_le_bytes(), &prev].concat();
            seal.open(key, &aad, sealed).and_then(|p| decode(&p))
        });
        match opened {
            Some(e) => {
                good.push((e, prev == last));
                last = hash(&bytes[at..end]);
                at = end;
            }
            // a record that does not open: look for the next one that does,
            // a byte at a time (damage), or the end (torn)
            None => at += 1,
        }
    }
    // the last flush mark: before it, everything must be there
    let marked = good.iter().rposition(|(e, _)| e.action == Action::Mark);
    let mut chain_ok = true;
    for (i, (e, follows)) in good.into_iter().enumerate() {
        if !follows {
            chain_ok = false;
        }
        if chain_ok || marked.is_some_and(|m| i <= m) {
            if !follows {
                out.missing = true;
            }
            out.entries.push(e);
        } else if !follows {
            // after the last mark a break is a torn end: nothing after it
            break;
        } else {
            out.entries.push(e);
        }
    }
    out
}

/// What replay needs of the tree it applies to
pub trait Tree {
    /// what is at a place now
    fn at(&self, s: &Place) -> Ident;
    /// whether this identity is anywhere in the tree (a written file
    /// applied already, wherever a move took it since)
    fn has(&self, i: &Ident) -> bool;
    /// where this identity is, if anywhere
    fn find(&self, i: &Ident) -> Option<Place>;
    /// whether a change of this entry was already sent (its seq in the
    /// catalog)
    fn sent(&self, seq: u64) -> bool;
    /// whether the person may write in a root now
    fn writable(&self, space: Option<&str>) -> bool;
    fn make(&mut self, s: &Place, ident: Ident);
    fn write(&mut self, s: &Place, scratch: u64, base: &Ident, seq: u64);
    fn moved(&mut self, from: &Place, to: &Place);
    fn delete(&mut self, s: &Place);
    /// a free name beside `s` for a conflict
    fn conflict_name(&self, s: &Place) -> Place;
}

/// What a replay did not apply and why, for the person and the tests
#[derive(Debug, Default, PartialEq)]
pub struct Replayed {
    pub skipped: Vec<u64>,
    pub held: BTreeSet<u64>,
}

/// The live entries applied in seq order, each only where the tree still
/// holds what it met; sent ones and held-back ones are not applied
pub fn replay(entries: &[Entry], tree: &mut dyn Tree) -> Replayed {
    let mut out = Replayed::default();
    let mut by_seq: BTreeMap<u64, &Entry> = BTreeMap::new();
    for e in entries {
        by_seq.entry(e.seq).or_insert(e);
    }
    let mut retired: BTreeSet<u64> = BTreeSet::new();
    let mut held: BTreeSet<u64> = BTreeSet::new();
    let mut put_back: BTreeSet<u64> = BTreeSet::new();
    for e in by_seq.values() {
        match &e.action {
            Action::Retired { seqs } => retired.extend(seqs),
            Action::Held { seqs } => held.extend(seqs),
            Action::Answered { seqs, put_back: true } => {
                for s in seqs {
                    held.remove(s);
                    retired.insert(*s);
                    put_back.insert(*s);
                }
            }
            _ => {}
        }
    }
    // a guarded delete is held until an answer covering it is read, whatever
    // became of the Held entry
    let answered_any: BTreeSet<u64> = by_seq.values().filter_map(|e| match &e.action {
        Action::Answered { seqs, .. } => Some(seqs.clone()),
        _ => None,
    }).flatten().collect();
    for (seq, e) in &by_seq {
        if matches!(e.action, Action::Deleted { guarded: true, .. }) && !answered_any.contains(seq) {
            held.insert(*seq);
        }
    }
    // the go-ahead answers: what they cover is applied where they stand
    let mut answered: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for (seq, e) in &by_seq {
        if let Action::Answered { seqs, put_back: false } = &e.action {
            answered.insert(*seq, seqs.clone());
            for s in seqs {
                held.remove(s);
            }
        }
    }
    let covered: BTreeSet<u64> = answered.values().flatten().copied().collect();
    let bases: BTreeMap<u64, Ident> = by_seq.values().filter_map(|e| match &e.action {
        Action::Wrote { scratch, base, .. } => Some((*scratch, base.clone())),
        _ => None,
    }).collect();
    let order: Vec<u64> = by_seq.keys().copied().collect();
    for seq in order {
        let mut now = vec![seq];
        if let Some(c) = answered.get(&seq) {
            now = c.clone();
        } else if covered.contains(&seq) {
            continue;
        }
        for seq in now {
            let Some(e) = by_seq.get(&seq) else { continue };
            apply(seq, e, tree, &retired, &held, &bases, &mut out);
        }
    }
    out
}

// what an entry met, seen through writes not applied on their own: their base
fn resolve(met: &Ident, tree: &dyn Tree, bases: &BTreeMap<u64, Ident>) -> Ident {
    let mut m = met.clone();
    while let Ident::Scratch(k) = m {
        if tree.has(&m) {
            break;
        }
        match bases.get(&k) {
            Some(b) => m = b.clone(),
            None => break,
        }
    }
    m
}

#[allow(clippy::too_many_arguments)]
fn apply(seq: u64, e: &Entry, tree: &mut dyn Tree, retired: &BTreeSet<u64>, held: &BTreeSet<u64>, bases: &BTreeMap<u64, Ident>, out: &mut Replayed) {
    {
        if retired.contains(&seq) || tree.sent(seq) {
            return;
        }
        if held.contains(&seq) {
            out.held.insert(seq);
            return;
        }
        let seq = &seq;
        match &e.action {
            Action::Made { .. } if tree.has(&Ident::Folder(*seq)) => {}
            Action::Made { at } => match tree.at(at) {
                Ident::Nothing => tree.make(at, Ident::Folder(*seq)),
                Ident::Folder(s) if s == *seq => {}
                // taken meanwhile (another device's): made beside it under a
                // conflict name, never lost
                _ => {
                    let c = tree.conflict_name(at);
                    tree.make(&c, Ident::Folder(*seq));
                }
            },
            // applied where it was written; the moves after it, in order,
            // take it to its last place, so it never stays where it left
            Action::Wrote { at, scratch, base, .. } => {
                if !tree.has(&Ident::Scratch(*scratch)) {
                    // made over writes not applied on their own: on their base
                    let mut base = base.clone();
                    while let Ident::Scratch(k) = base {
                        if tree.has(&base) {
                            break;
                        }
                        match bases.get(&k) {
                            Some(b) => base = b.clone(),
                            None => break,
                        }
                    }
                    // over a write that landed beside its place (a conflict
                    // name): written over it there
                    let found = match &base {
                        Ident::Scratch(_) if tree.at(at) != base => tree.find(&base),
                        Ident::Nothing => None,
                        _ if tree.at(at) != base => tree.find(&base).filter(|p| p.space == at.space && p.path.starts_with(&format!("{} (conflict", at.path))),
                        _ => None,
                    };
                    tree.write(found.as_ref().unwrap_or(at), *scratch, &base, *seq);
                }
            }
            Action::Moved { from, to, met_from, met_to } => {
                let met_to = &resolve(met_to, tree, bases);
                // a written file is taken from wherever it landed
                // or, put under a conflict name beside its place by this
                // replay, from there
                let found = match met_from {
                    Ident::Scratch(_) if tree.at(from) != *met_from => tree.find(met_from),
                    Ident::Nothing => None,
                    _ if tree.at(from) != *met_from => tree.find(met_from).filter(|p| p.space == from.space && p.path.starts_with(&format!("{} (conflict", from.path))),
                    _ => None,
                };
                let from = found.as_ref().unwrap_or(from);
                if from == to {
                    // done already
                    return;
                }
                let now_from = tree.at(from);
                if now_from != *met_from {
                    // done already (it is at `to`), or another change came first
                    if !(now_from == Ident::Nothing && tree.at(to) == *met_from) {
                        out.skipped.push(*seq);
                    }
                    return;
                }
                if !tree.writable(to.space.as_deref()) {
                    out.skipped.push(*seq);
                    return;
                }
                // what it replaced, put beside its place by this replay: gone,
                // as the move went over it
                if *met_to != Ident::Nothing && tree.at(to) != *met_to {
                    if let Some(p) = tree.find(met_to).filter(|p| p.space == to.space && p.path.starts_with(&format!("{} (conflict", to.path))) {
                        tree.delete(&p);
                    }
                }
                let target = if tree.at(to) == *met_to || tree.at(to) == Ident::Nothing { to.clone() } else { tree.conflict_name(to) };
                tree.moved(from, &target);
            }
            Action::Deleted { at, met, .. } => {
                let met = &resolve(met, tree, bases);
                // put beside its place under a conflict name by this replay (a
                // move whose target was taken): deleted there
                let beside = (tree.at(at) != *met && *met != Ident::Nothing).then(|| tree.find(met)).flatten().filter(|p| {
                    p.space == at.space && p.path.starts_with(&format!("{} (conflict", at.path))
                });
                if let Some(p) = beside {
                    tree.delete(&p);
                } else if tree.at(at) == *met {
                    tree.delete(at);
                } else if tree.at(at) != Ident::Nothing {
                    out.skipped.push(*seq);
                }
            }
            Action::Retired { .. } | Action::Held { .. } | Action::Answered { .. } | Action::Mark => {}
        }
    }
}
