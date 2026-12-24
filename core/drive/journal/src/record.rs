use crate::{Action, Entry, Ident, Of, Place};
use std::collections::{BTreeMap, BTreeSet};

/// The sealing the journal's records use: the app gives storage's, the
/// model a plain stand-in
pub trait Seal {
    fn seal(&self, key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8>;
    fn open(&self, key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>>;
}

struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, n: u8) {
        self.0.push(n);
    }
    fn u64(&mut self, n: u64) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.0.extend_from_slice(&(b.len() as u32).to_le_bytes());
        self.0.extend_from_slice(b);
    }
    fn place(&mut self, s: &Place) {
        self.bytes(s.space.as_deref().unwrap_or_default().as_bytes());
        self.bytes(s.path.as_bytes());
    }
    fn ident(&mut self, i: &Ident) {
        match i {
            Ident::Nothing => self.u8(0),
            Ident::Stored(d, n) => {
                self.u8(1);
                self.u64(*d);
                self.u64(*n);
            }
            Ident::Scratch(n) => {
                self.u8(2);
                self.u64(*n);
            }
            Ident::Folder => self.u8(3),
        }
    }
    fn of(&mut self, of: &Of) {
        self.u64(of.seq);
        self.u8(of.part);
    }
    fn seqs(&mut self, seqs: &[u64]) {
        self.0.extend_from_slice(&(seqs.len() as u32).to_le_bytes());
        seqs.iter().for_each(|s| self.u64(*s));
    }
}

pub fn encode(e: &Entry) -> Vec<u8> {
    let mut o = Out(Vec::new());
    o.u64(e.seq);
    o.bytes(e.program.as_bytes());
    match &e.action {
        Action::Start { oldest, upto } => {
            o.u8(0);
            o.u64(*oldest);
            o.u64(*upto);
        }
        Action::End => o.u8(1),
        Action::Mark => o.u8(2),
        Action::Lost => o.u8(14),
        Action::Made { at } => {
            o.u8(3);
            o.place(at);
        }
        Action::Wrote { at, scratch, base, map } => {
            o.u8(4);
            o.place(at);
            o.u64(*scratch);
            o.ident(base);
            o.0.extend_from_slice(map);
        }
        Action::Moved { from, to, met_from, met_to } => {
            o.u8(5);
            o.place(from);
            o.place(to);
            o.ident(met_from);
            o.ident(met_to);
        }
        Action::Deleted { at, met, guarded } => {
            o.u8(6);
            o.place(at);
            o.ident(met);
            o.u8(*guarded as u8);
        }
        Action::Held { seqs } => {
            o.u8(7);
            o.seqs(seqs);
        }
        Action::Answered { seqs, put_back } => {
            o.u8(8);
            o.seqs(seqs);
            o.u8(*put_back as u8);
        }
        Action::Retired { of, landed, left } => {
            o.u8(9);
            o.of(of);
            o.u8(landed.is_some() as u8);
            if let Some((at, ident)) = landed {
                o.place(at);
                o.ident(ident);
            }
            o.u8(*left as u8);
        }
        Action::Settled { at, dropped } => {
            o.u8(10);
            o.0.extend_from_slice(&(at.len() as u32).to_le_bytes());
            for (seq, place) in at {
                o.of(seq);
                o.place(place);
            }
            o.0.extend_from_slice(&(dropped.len() as u32).to_le_bytes());
            dropped.iter().for_each(|d| o.of(d));
        }
        Action::Sending { of, id, what } => {
            o.u8(11);
            o.of(of);
            o.u8(id.is_some() as u8);
            if let Some((d, n)) = id {
                o.u64(*d);
                o.u64(*n);
            }
            o.ident(what);
        }
        Action::Unsent { of, unsure } => {
            o.u8(12);
            o.of(of);
            o.u8(*unsure as u8);
        }
        Action::Cleared { of, whole } => {
            o.u8(13);
            o.of(of);
            o.u8(*whole as u8);
        }
    }
    o.0
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn flag(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn string(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn place(&mut self) -> Option<Place> {
        let space = self.string()?;
        Some(Place { space: (!space.is_empty()).then_some(space), path: self.string()? })
    }
    fn ident(&mut self) -> Option<Ident> {
        Some(match self.u8()? {
            0 => Ident::Nothing,
            1 => Ident::Stored(self.u64()?, self.u64()?),
            2 => Ident::Scratch(self.u64()?),
            3 => Ident::Folder,
            _ => return None,
        })
    }
    fn of(&mut self) -> Option<Of> {
        Some(Of { seq: self.u64()?, part: self.u8()? })
    }
    fn seqs(&mut self) -> Option<Vec<u64>> {
        (0..self.u32()?).map(|_| self.u64()).collect()
    }
}

pub fn decode(b: &[u8]) -> Option<Entry> {
    let mut r = In(b);
    let seq = r.u64()?;
    let program = r.string()?;
    let action = match r.u8()? {
        0 => Action::Start { oldest: r.u64()?, upto: r.u64()? },
        1 => Action::End,
        2 => Action::Mark,
        14 => Action::Lost,
        3 => Action::Made { at: r.place()? },
        4 => Action::Wrote { at: r.place()?, scratch: r.u64()?, base: r.ident()?, map: r.take(32)?.try_into().ok()? },
        5 => Action::Moved { from: r.place()?, to: r.place()?, met_from: r.ident()?, met_to: r.ident()? },
        6 => Action::Deleted { at: r.place()?, met: r.ident()?, guarded: r.flag()? },
        7 => Action::Held { seqs: r.seqs()? },
        8 => Action::Answered { seqs: r.seqs()?, put_back: r.flag()? },
        9 => {
            let of = r.of()?;
            let landed = if r.flag()? { Some((r.place()?, r.ident()?)) } else { None };
            Action::Retired { of, landed, left: r.flag()? }
        }
        10 => {
            let n = r.u32()?;
            let at = (0..n).map(|_| Some((r.of()?, r.place()?))).collect::<Option<_>>()?;
            Action::Settled { at, dropped: (0..r.u32()?).map(|_| r.of()).collect::<Option<_>>()? }
        }
        11 => Action::Sending { of: r.of()?, id: if r.flag()? { Some((r.u64()?, r.u64()?)) } else { None }, what: r.ident()? },
        12 => Action::Unsent { of: r.of()?, unsure: r.flag()? },
        13 => Action::Cleared { of: r.of()?, whole: r.flag()? },
        _ => return None,
    };
    r.0.is_empty().then_some(Entry { seq, program, action })
}

const AAD: &[u8] = b"commonty drive journal v1";
// a length above it is damage, not followed
const LONGEST: usize = 1 << 26;

fn hash(b: &[u8]) -> [u8; 32] {
    *blake3::hash(b).as_bytes()
}

fn aad(index: u64, prev: &[u8]) -> Vec<u8> {
    [AAD, &index.to_le_bytes(), prev].concat()
}

// where a segment's next record goes. Each is the hash of the one before it,
// a length, and the entry sealed with that hash bound in: one whose
// predecessor is lost still proves itself
#[derive(Clone)]
struct Segment {
    index: u64,
    key: [u8; 32],
    last: [u8; 32],
}

impl Segment {
    fn record(&mut self, seal: &dyn Seal, e: &Entry) -> Vec<u8> {
        let sealed = seal.seal(&self.key, &aad(self.index, &self.last), &encode(e));
        let rec = [&self.last[..], &(sealed.len() as u32).to_le_bytes(), &sealed].concat();
        self.last = hash(&rec);
        rec
    }
}

/// The files the journal is written to
pub trait Disk {
    /// a segment's key, new, and the header that keeps it (sealed to the
    /// account)
    fn key(&mut self, index: u64) -> ([u8; 32], Vec<u8>);
    /// at the segment's end, a file not there yet made; false: not all of it
    fn append(&mut self, index: u64, bytes: &[u8]) -> bool;
    /// the segment on the disk, and its name in its folder
    fn flush(&mut self, index: u64) -> bool;
    /// into one of two places in turn, not flushed
    fn tip(&mut self, sealed: &[u8]);
}

/// Writes the journal. A segment that took an error is used no more: all
/// that is not on the disk for certain goes into a new one, and only then
/// is any of it told as kept
#[derive(Clone)]
pub struct Writer {
    tip_key: [u8; 32],
    segment: Segment,
    // the last segment begun, whether it came about or not
    index: u64,
    // the lowest one still needed; None: the one to come
    oldest: Option<u64>,
    seq: u64,
    kept: u64,
    since: Vec<Entry>,
    bad: bool,
}

impl Writer {
    /// After a start, in a segment above all there were: `back` as read and
    /// `settled` as its replay gave it, kept at once or not at all. What may
    /// not be on the disk is written again; where something is missing, all
    /// that is left is
    pub fn open(seal: &dyn Seal, disk: &mut dyn Disk, tip_key: [u8; 32], back: &ReadBack, settled: Vec<Action>) -> Writer {
        let mut w = Writer { tip_key, segment: Segment { index: back.last, key: [0; 32], last: [0; 32] }, index: back.last, oldest: back.oldest, seq: back.kept, kept: back.kept, since: vec![], bad: true };
        if back.missing {
            w.oldest = None;
            let first = back.entries.first().map_or(back.end, |e| e.seq - 1);
            (w.kept, w.seq) = (first, first);
        }
        let kept = w.kept;
        for e in back.entries.iter().filter(|e| e.seq > kept) {
            while w.seq + 1 < e.seq {
                w.note(String::new(), Action::Lost);
            }
            w.note(e.program.clone(), e.action.clone());
        }
        for a in settled {
            w.note(String::new(), a);
        }
        w.flush(seal, disk);
        w
    }

    fn note(&mut self, program: String, action: Action) -> &Entry {
        self.seq += 1;
        self.since.push(Entry { seq: self.seq, program, action });
        &self.since[self.since.len() - 1]
    }

    // a new segment with all that is not on the disk
    fn begin(&mut self, seal: &dyn Seal, disk: &mut dyn Disk) -> bool {
        self.index += 1;
        let (key, mut bytes) = disk.key(self.index);
        self.segment = Segment { index: self.index, key, last: hash(&bytes) };
        let oldest = self.oldest.unwrap_or(self.index);
        let start = Entry { seq: self.kept, program: String::new(), action: Action::Start { oldest, upto: self.seq } };
        for e in [&start].into_iter().chain(&self.since) {
            bytes.extend(self.segment.record(seal, e));
        }
        self.bad = !(disk.append(self.index, &bytes) && disk.flush(self.index));
        if !self.bad {
            self.oldest = Some(oldest);
            self.done(seal, disk);
        }
        !self.bad
    }

    fn done(&mut self, seal: &dyn Seal, disk: &mut dyn Disk) {
        self.kept = self.seq;
        self.since.clear();
        disk.tip(&seal.seal(&self.tip_key, TIP, &[self.index.to_le_bytes(), self.kept.to_le_bytes()].concat()));
    }

    /// The last entry's number
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// Whether everything said is on the disk
    pub fn kept(&self) -> bool {
        !self.bad && self.since.is_empty()
    }

    /// The segments below it are needed no more
    pub fn oldest(&self) -> Option<u64> {
        self.oldest
    }

    /// Appended, not on the disk before the next flush; its number
    pub fn say(&mut self, seal: &dyn Seal, disk: &mut dyn Disk, program: &str, action: Action) -> u64 {
        let e = self.note(program.to_string(), action).clone();
        if !self.bad {
            self.bad = !disk.append(self.index, &self.segment.record(seal, &e));
        }
        self.seq
    }

    /// Whether everything said is on the disk now
    pub fn flush(&mut self, seal: &dyn Seal, disk: &mut dyn Disk) -> bool {
        if !self.bad {
            let mark = self.segment.record(seal, &Entry { seq: self.kept, program: String::new(), action: Action::Mark });
            self.bad = !(disk.append(self.index, &mark) && disk.flush(self.index));
            if !self.bad {
                self.done(seal, disk);
                return true;
            }
        }
        self.begin(seal, disk)
    }

    /// On in a new segment; `sent`: everything is, and the ones before it are
    /// needed no more
    pub fn turn(&mut self, seal: &dyn Seal, disk: &mut dyn Disk, sent: bool) -> bool {
        if !self.flush(seal, disk) {
            return false;
        }
        let mut old = self.segment.clone();
        if sent {
            self.oldest = None;
        }
        let done = self.begin(seal, disk);
        if done {
            // the next one is there: said last, and nothing lost without it
            let end = old.record(seal, &Entry { seq: self.kept, program: String::new(), action: Action::End });
            let _ = disk.append(old.index, &end) && disk.flush(old.index);
        }
        done
    }
}

const TIP: &[u8] = b"commonty drive journal tip v1";

/// How far the journal was on the disk by the latest of the two tips: the
/// segment, and the entry in it
pub fn read_tip(seal: &dyn Seal, key: &[u8; 32], places: &[&[u8]]) -> Option<(u64, u64)> {
    let n = |b: &[u8]| Some(u64::from_le_bytes(b.try_into().ok()?));
    places.iter().filter_map(|b| seal.open(key, TIP, b).and_then(|p| Some((n(p.get(..8)?)?, n(p.get(8..)?)?)))).max()
}

/// A segment's file: its number, its key (None: the header does not open)
/// and its bytes
pub struct File<'a> {
    pub index: u64,
    pub key: Option<[u8; 32]>,
    pub bytes: &'a [u8],
}

/// The journal read back
#[derive(Debug, Default)]
pub struct ReadBack {
    pub entries: Vec<Entry>,
    /// something that was on the disk is lost: said, and what is left of
    /// deletes and moves is asked about
    pub missing: bool,
    /// a record is broken, and nothing that was on the disk is lost by it
    pub torn: bool,
    /// the last entry's number, and the last one on the disk for certain
    pub end: u64,
    pub kept: u64,
    /// the lowest segment still needed, and the last one there was
    pub oldest: Option<u64>,
    pub last: u64,
}

/// Every segment found, read. The entries are numbered without a gap, and a
/// segment begins by naming the last one that counts of those before it:
/// what is on the disk is whole when the numbers are, up to the last mark
/// and the tip
pub fn read(seal: &dyn Seal, files: &[File], tip: Option<(u64, u64)>) -> ReadBack {
    let mut all: Vec<(u64, One)> = files.iter().map(|f| (f.index, f.key.map_or(One { torn: true, ..Default::default() }, |k| read_segment(seal, f.index, &k, f.bytes, tip.is_some_and(|t| t.0 == f.index))))).collect();
    all.sort_by_key(|(i, _)| *i);
    let newest = all.iter().rev().find_map(|(i, one)| Some((*i, one.start?)));
    let oldest = newest.map(|(_, (oldest, _))| oldest);
    // one deleted may be back after a power cut
    all.retain(|(i, _)| oldest.is_none_or(|o| *i >= o));
    let first = all.first().filter(|(i, _)| Some(*i) == oldest).and_then(|(_, one)| one.start);
    let mut missing = tip.is_none();
    let mut torn = false;
    let mut by_seq: BTreeMap<u64, Entry> = BTreeMap::new();
    let (mut limit, mut kept, mut next) = (u64::MAX, 0, false);
    for (_, one) in all.into_iter().rev() {
        // its start named how far the ones before it count
        missing |= (one.start.is_none() && !one.entries.is_empty()) || (one.ended && !next);
        torn |= one.torn;
        kept = kept.max(one.kept.min(limit));
        for e in one.entries.into_iter().filter(|e| e.seq <= limit) {
            by_seq.entry(e.seq).or_insert(e);
        }
        next = one.start.is_some();
        limit = limit.min(one.start.map_or(u64::MAX, |s| s.1));
    }
    let mut end = first.map_or(0, |s| s.1);
    while by_seq.contains_key(&(end + 1)) {
        end += 1;
    }
    let at = newest.map_or(0, |n| n.0);
    missing |= end < kept || tip.is_some_and(|(i, seq)| at < i || (at == i && end < seq));
    if missing {
        end = by_seq.keys().next_back().copied().unwrap_or(0).max(end).max(tip.map_or(0, |t| t.1));
    }
    torn |= by_seq.split_off(&(end + 1)).into_iter().next().is_some();
    let kept = kept.max(tip.filter(|t| t.0 == at).map_or(0, |t| t.1)).min(end);
    let last = files.iter().map(|f| f.index).chain(tip.map(|t| t.0)).max().unwrap_or(0);
    ReadBack { entries: by_seq.into_values().collect(), missing, torn, end, kept, oldest, last }
}

#[derive(Default)]
struct One {
    entries: Vec<Entry>,
    // the lowest segment needed, and the last entry before this one
    start: Option<(u64, u64)>,
    // on the disk up to here for certain
    kept: u64,
    ended: bool,
    torn: bool,
}

// Nothing in the clear is believed: the records are found by opening them.
// `used`: a flush of it went through
fn read_segment(seal: &dyn Seal, index: u64, key: &[u8; 32], bytes: &[u8], mut used: bool) -> One {
    let mut out = One::default();
    let mut at = 0;
    let mut last = None;
    let mut begun = None;
    while at < bytes.len() {
        let entry = bytes.get(at..at + 36).and_then(|head| {
            let len = u32::from_le_bytes(head[32..].try_into().ok()?) as usize;
            let sealed = bytes.get(at + 36..at + 36 + len).filter(|_| len <= LONGEST)?;
            Some((decode(&seal.open(key, &aad(index, &head[..32]), sealed)?)?, at + 36 + len))
        });
        let Some((e, after)) = entry else {
            // before the first one it is the header
            out.torn |= last.is_some();
            at += 1;
            continue;
        };
        out.torn |= last.is_some_and(|h| bytes[at..at + 32] != h);
        last = Some(hash(&bytes[at..after]));
        at = after;
        match e.action {
            Action::Start { oldest, upto } => begun = Some((oldest, e.seq, upto)),
            Action::Mark | Action::End => {
                out.kept = out.kept.max(e.seq);
                out.ended |= e.action == Action::End;
                used = true;
            }
            _ => out.entries.push(e),
        }
    }
    // it came about once all that was written along with its start was there
    if let Some((oldest, after, upto)) = begun {
        let along: BTreeSet<u64> = out.entries.iter().map(|e| e.seq).filter(|s| (after + 1..=upto).contains(s)).collect();
        if used || along.len() as u64 == upto - after {
            out.start = Some((oldest, after));
            out.kept = out.kept.max(after);
        }
    }
    if out.start.is_none() && !used {
        out = One { torn: true, ..Default::default() };
    }
    out
}
