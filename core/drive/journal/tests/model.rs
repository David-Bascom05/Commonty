//! The journal's model test (files-drive.md, The journal). A small tree in
//! memory is the truth; a sequence of operations, generated from a seed as
//! data, changes it and writes the journal. After every operation the run
//! stops: a kill (all written), a power cut (what was flushed and maybe a
//! torn part), a bad byte. The journal is read back and replayed over what was
//! sent, and compared with the truth: before or after the operation in
//! progress (a kill), some state since the last flush (a power cut); replaying
//! twice equals once; a loss by damage is said. Every failing seed is shrunk
//! to its shortest failing sequence, and the failures are told by cause.
//! JOURNAL_MODEL_RUNS sets how many seeds (a thousand by default).
use commonty_drive_journal::{read_segment, replay, Action, Entry, Ident, Place, ReadBack, Seal, Segment, Tree};
use std::collections::{BTreeMap, BTreeSet};

// a stand-in for storage's sealing: keyed hash as the tag, bytes masked
struct Plain;
impl Seal for Plain {
    fn seal(&self, key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = plain.iter().map(|b| b ^ key[0]).collect();
        let tag = blake3::keyed_hash(key, &[aad, plain].concat());
        out.extend_from_slice(&tag.as_bytes()[..16]);
        out
    }
    fn open(&self, key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let n = sealed.len().checked_sub(16)?;
        let plain: Vec<u8> = sealed[..n].iter().map(|b| b ^ key[0]).collect();
        let tag = blake3::keyed_hash(key, &[aad, &plain].concat());
        (tag.as_bytes()[..16] == sealed[n..]).then_some(plain)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fault {
    None,
    DeleteBeforeMove,
    FoldersNotKept,
    DeleteNotKept,
}

#[derive(Clone, Default, PartialEq, Debug)]
struct M {
    nodes: BTreeMap<Place, Ident>,
    sent: BTreeSet<u64>,
    view_only: BTreeSet<String>,
}

fn parent(s: &Place) -> Option<Place> {
    s.path.rsplit_once('/').map(|(p, _)| Place { space: s.space.clone(), path: p.to_string() })
}

fn under(s: &Place, dir: &Place) -> bool {
    s.space == dir.space && (s.path == dir.path || s.path.starts_with(&format!("{}/", dir.path)))
}

impl M {
    fn all_under(&self, dir: &Place) -> Vec<Place> {
        self.nodes.keys().filter(|s| under(s, dir)).cloned().collect()
    }
}

impl Tree for M {
    fn at(&self, s: &Place) -> Ident {
        self.nodes.get(s).cloned().unwrap_or(Ident::Nothing)
    }
    fn has(&self, i: &Ident) -> bool {
        self.nodes.values().any(|x| x == i)
    }
    fn find(&self, i: &Ident) -> Option<Place> {
        self.nodes.iter().find(|(_, x)| *x == i).map(|(p, _)| p.clone())
    }
    fn sent(&self, seq: u64) -> bool {
        self.sent.contains(&seq)
    }
    fn writable(&self, space: Option<&str>) -> bool {
        space.is_none_or(|s| !self.view_only.contains(s))
    }
    fn make(&mut self, s: &Place, ident: Ident) {
        self.nodes.insert(s.clone(), ident);
    }
    fn write(&mut self, s: &Place, scratch: u64, base: &Ident, _seq: u64) {
        let now = self.at(s);
        let at = if now == *base || now == Ident::Nothing || matches!(now, Ident::Scratch(_)) { s.clone() } else { self.conflict_name(s) };
        self.nodes.insert(at, Ident::Scratch(scratch));
    }
    fn moved(&mut self, from: &Place, to: &Place) {
        for t in self.all_under(to) {
            self.nodes.remove(&t);
        }
        for s in self.all_under(from) {
            let ident = self.nodes.remove(&s).unwrap_or(Ident::Nothing);
            let path = format!("{}{}", to.path, &s.path[from.path.len()..]);
            self.nodes.insert(Place { space: to.space.clone(), path }, ident);
        }
    }
    fn delete(&mut self, s: &Place) {
        for t in self.all_under(s) {
            self.nodes.remove(&t);
        }
    }
    fn conflict_name(&self, s: &Place) -> Place {
        let mut n = 1;
        loop {
            let c = Place { space: s.space.clone(), path: format!("{} (conflict {n})", s.path) };
            if self.at(&c) == Ident::Nothing {
                return c;
            }
            n += 1;
        }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// One operation as data: its kind and the picks it makes, read against the
/// state when it runs (so a sequence with operations taken out still runs)
#[derive(Clone, Copy, Debug)]
struct Op {
    kind: u8,
    picks: [u64; 4],
}

fn ops_of(seed: u64, n: usize) -> Vec<Op> {
    let mut r = Rng(seed | 1);
    (0..n).map(|_| Op { kind: (r.next() % 15) as u8, picks: [r.next(), r.next(), r.next(), r.next()] }).collect()
}

struct Device {
    sent: M,
    truth: M,
    segments: Vec<(Segment, usize)>,
    seq: u64,
    scratch: u64,
    fault: Fault,
    key_n: u8,
    ops: Vec<(Vec<u64>, M)>,
    held: Vec<(Vec<u64>, Vec<(Place, Ident)>)>,
    part: Option<usize>,
    trace: Vec<String>,
}

fn pick<T: Clone>(v: &[T], p: u64) -> Option<T> {
    (!v.is_empty()).then(|| v[(p % v.len() as u64) as usize].clone())
}

impl Device {
    fn new(fault: Fault) -> Device {
        let mut d = Device { sent: M::default(), truth: M::default(), segments: vec![], seq: 0, scratch: 0, fault, key_n: 1, ops: vec![], held: vec![], part: None, trace: vec![] };
        for i in 0..4u64 {
            let s = if i % 2 == 0 { Place::own(&format!("Top/s{i}")) } else { Place::space("space", &format!("Top/s{i}")) };
            d.sent.make(&s, Ident::Stored(100 + i, 1));
            d.truth.make(&s, Ident::Stored(100 + i, 1));
        }
        d.rotate();
        d
    }
    // a segment is closed with a flush mark before the next one starts
    fn rotate(&mut self) {
        if !self.segments.is_empty() {
            self.flush();
        }
        let index = self.segments.len() as u64 + 1;
        self.key_n = self.key_n.wrapping_add(1);
        self.segments.push((Segment::new(index, [self.key_n; 32], b"head"), 0));
    }
    fn append(&mut self, action: Action) -> u64 {
        self.seq += 1;
        let e = Entry { seq: self.seq, program: "model".into(), action };
        self.segments.last_mut().unwrap().0.append(&Plain, &e);
        self.seq
    }
    fn flush(&mut self) {
        self.append(Action::Mark);
        for (s, f) in &mut self.segments {
            *f = s.bytes.len();
        }
    }
    fn refused(&self, s: &Place) -> bool {
        !self.truth.writable(s.space.as_deref())
    }
    fn places(&self) -> Vec<Place> {
        self.truth.nodes.keys().cloned().collect()
    }
    fn folders(&self) -> Vec<Place> {
        let mut v: Vec<Place> = self.truth.nodes.iter().filter(|(_, i)| matches!(i, Ident::Folder(_))).map(|(s, _)| s.clone()).collect();
        v.push(Place::own("Top"));
        v.push(Place::space("space", "Top"));
        v
    }
    fn new_place(&self, p: u64, q: u64) -> Place {
        let d = pick(&self.folders(), p).unwrap();
        Place { space: d.space.clone(), path: format!("{}/n{}", d.path, q % 6) }
    }
    fn live_entries(&self) -> Vec<Entry> {
        let mut all = vec![];
        for (s, _) in &self.segments {
            all.extend(read_segment(&Plain, s.index, &s.key(), &s.bytes).entries);
        }
        all
    }
    fn after_stop(&self, cut: Option<usize>) -> ReadBack {
        let mut out = ReadBack::default();
        for (s, flushed) in &self.segments {
            let bytes = match cut {
                None => s.bytes.clone(),
                Some(extra) => s.bytes[..(*flushed + extra).min(s.bytes.len())].to_vec(),
            };
            let rb = read_segment(&Plain, s.index, &s.key(), &bytes);
            out.missing |= rb.missing;
            out.entries.extend(rb.entries);
        }
        out
    }

    fn step(&mut self, op: Op) -> Option<Vec<u64>> {
        let before = self.seq;
        let got = self.run_op(op);
        if got.is_some() {
            let new: Vec<String> = self.live_entries().into_iter().filter(|e| e.seq > before).map(|e| format!("{:?}", e.action)).collect();
            self.trace.push(format!("op {}: {}", op.kind, new.join("; ")));
        }
        got
    }

    fn run_op(&mut self, op: Op) -> Option<Vec<u64>> {
        let [a, b, c, _] = op.picks;
        let mut seqs = vec![];
        match op.kind {
            0 => {
                let p = self.new_place(a, b);
                if self.truth.at(&p) != Ident::Nothing || self.refused(&p) {
                    return None;
                }
                let seq = if self.fault == Fault::FoldersNotKept {
                    self.seq += 1;
                    self.seq
                } else {
                    self.append(Action::Made { at: p.clone() })
                };
                seqs.push(seq);
                self.truth.make(&p, Ident::Folder(seq));
            }
            1 | 2 => {
                let p = if c % 2 == 0 { pick(&self.places(), a)? } else { self.new_place(a, b) };
                if matches!(self.truth.at(&p), Ident::Folder(_)) || self.refused(&p) {
                    return None;
                }
                self.scratch += 1;
                let base = self.truth.at(&p);
                seqs.push(self.append(Action::Wrote { at: p.clone(), scratch: self.scratch, base, map: [0; 32] }));
                self.truth.nodes.insert(p, Ident::Scratch(self.scratch));
            }
            3 | 4 => {
                let from = pick(&self.places(), a)?;
                let to = self.new_place(b, c);
                if under(&to, &from) || self.refused(&from) || self.refused(&to) {
                    return None;
                }
                let met_from = self.truth.at(&from);
                let met_to = self.truth.at(&to);
                if matches!(met_to, Ident::Folder(_)) {
                    return None;
                }
                if self.fault == Fault::DeleteBeforeMove && met_to != Ident::Nothing {
                    seqs.push(self.append(Action::Deleted { at: to.clone(), met: met_to.clone(), guarded: false }));
                    seqs.push(self.append(Action::Moved { from: from.clone(), to: to.clone(), met_from, met_to: Ident::Nothing }));
                } else {
                    seqs.push(self.append(Action::Moved { from: from.clone(), to: to.clone(), met_from, met_to }));
                }
                self.truth.moved(&from, &to);
            }
            5 => {
                let p = pick(&self.places(), a)?;
                if self.refused(&p) {
                    return None;
                }
                let met = self.truth.at(&p);
                if self.fault == Fault::DeleteNotKept && matches!(met, Ident::Scratch(_)) {
                    self.seq += 1;
                    seqs.push(self.seq);
                } else {
                    seqs.push(self.append(Action::Deleted { at: p.clone(), met, guarded: false }));
                }
                self.truth.delete(&p);
            }
            6 => {
                self.flush();
                seqs.push(self.seq);
            }
            7 => {
                // a change held back is not sent: the guard keeps it till answered
                let entries = self.live_entries();
                let guarded = |s: &Vec<u64>| entries.iter().any(|e| s.contains(&e.seq) && matches!(e.action, Action::Held { .. } | Action::Answered { .. }));
                let pos = self.ops.iter().position(|(s, _)| !s.is_empty() && !guarded(s) && s.iter().any(|q| !self.sent.sent.contains(q)))?;
                let op = self.ops[pos].0.clone();
                let mine: Vec<Entry> = self.live_entries().into_iter().filter(|e| op.contains(&e.seq)).collect();
                replay(&mine, &mut self.sent);
                self.sent.sent.extend(op.iter().copied());
                if b % 3 > 0 {
                    seqs.push(self.append(Action::Retired { seqs: op }));
                }
            }
            8 => {
                let p = self.new_place(a, b);
                let known = parent(&p).is_some_and(|d| d.path == "Top" || matches!(self.sent.at(&d), Ident::Folder(_)));
                if !known || self.truth.at(&p) != Ident::Nothing || self.sent.at(&p) != Ident::Nothing {
                    return None;
                }
                let v = c | 1;
                self.sent.make(&p, Ident::Stored(v, 1));
                self.truth.make(&p, Ident::Stored(v, 1));
                for (_, t) in &mut self.ops {
                    let had = t.at(&p);
                    if had != Ident::Nothing {
                        let c = t.conflict_name(&p);
                        t.make(&c, had);
                    }
                    t.make(&p, Ident::Stored(v, 1));
                }
            }
            10 => {
                let ps: Vec<Place> = self.places().into_iter().filter(|p| matches!(self.truth.at(p), Ident::Scratch(_) | Ident::Stored(_, 1)) && !self.refused(p)).collect();
                if ps.len() < 2 {
                    return None;
                }
                let k = ps.len().min(5);
                let covered: Vec<u64> = (self.seq + 2..=self.seq + 1 + k as u64).collect();
                seqs.push(self.append(Action::Held { seqs: covered.clone() }));
                for p in ps.iter().take(k) {
                    let met = self.truth.at(p);
                    seqs.push(self.append(Action::Deleted { at: p.clone(), met, guarded: true }));
                }
                let met: Vec<(Place, Ident)> = ps.into_iter().take(k).map(|p| {
                    let i = self.truth.at(&p);
                    (p, i)
                }).collect();
                self.held.push((covered, met));
            }
            11 => {
                if self.held.is_empty() {
                    return None;
                }
                let (covered, places) = self.held.remove(0);
                let put_back = a % 2 == 0;
                seqs.push(self.append(Action::Answered { seqs: covered, put_back }));
                // go ahead: each place still holding what was met goes; one
                // written or moved since stands
                if !put_back {
                    for (p, met) in places {
                        if self.truth.at(&p) == met {
                            self.truth.delete(&p);
                        }
                    }
                }
            }
            12 => {
                let (seg, _) = self.segments.last_mut().unwrap();
                let keep = seg.bytes.len();
                seg.bytes.extend_from_slice(&[0x5a; 17]);
                self.part = Some(keep);
                return None;
            }
            13 => {
                let waiting_in = self.live_entries().iter().any(|e| matches!(&e.action, Action::Moved { to, .. } if to.space.is_some()) && !self.sent.sent.contains(&e.seq));
                if waiting_in {
                    return None;
                }
                self.sent.view_only.insert("space".into());
                self.truth.view_only.insert("space".into());
            }
            14 => {
                self.truth = self.sent.clone();
                self.segments.clear();
                self.held.clear();
                self.rotate();
            }
            _ => self.rotate(),
        }
        Some(seqs)
    }
}

fn replayed(sent: &M, entries: &[Entry]) -> M {
    let mut t = sent.clone();
    replay(entries, &mut t);
    t.sent.clear();
    t
}

fn view(m: &M) -> BTreeMap<Place, Ident> {
    m.nodes.clone()
}

/// The cause of a failure, and its message with the steps that led to it
struct Failure {
    cause: &'static str,
    message: String,
}

// a sequence run with stops after every operation; its first failure
fn run(ops: &[Op], fault: Fault, cut_seed: u64) -> Option<Failure> {
    let mut d = Device::new(fault);
    let mut r = Rng(cut_seed | 1);
    d.ops.push((vec![], d.truth.clone()));
    let mut flushed_at = 0usize;
    let fail = |d: &Device, cause: &'static str, more: String| Some(Failure { cause, message: format!("{}\n{cause}{more}", d.trace.join("\n")) });
    for &op in ops {
        let before = d.truth.clone();
        let Some(seqs) = d.step(op) else {
            if let Some(keep) = d.part.take() {
                let got = replayed(&d.sent, &d.after_stop(None).entries);
                let mut want = d.truth.clone();
                want.sent.clear();
                if view(&got) != view(&want) {
                    return fail(&d, "a full disk's part entry changed the replay", String::new());
                }
                d.segments.last_mut().unwrap().0.bytes.truncate(keep);
            }
            continue;
        };
        d.ops.push((seqs.clone(), d.truth.clone()));
        if d.segments.iter().all(|(s, f)| *f == s.bytes.len()) {
            flushed_at = d.ops.len() - 1;
        }
        let mut want_after = d.truth.clone();
        want_after.sent.clear();
        let mut want_before = before.clone();
        want_before.sent.clear();
        let rb = d.after_stop(None);
        let got = replayed(&d.sent, &rb.entries);
        if view(&got) != view(&want_after) && view(&got) != view(&want_before) {
            return fail(&d, "a kill gives neither the state before nor after the operation", format!("\n got {:?}\nwant {:?}", view(&got), view(&want_after)));
        }
        // replayed again over its own result, as after its changes went up
        // (the catalog then shows each entry's seq): nothing changes
        let mut twice = got.clone();
        twice.sent = rb.entries.iter().map(|e| e.seq).collect();
        replay(&rb.entries, &mut twice);
        twice.sent.clear();
        if view(&twice) != view(&got) {
            return fail(&d, "replaying twice changed the tree", format!("\n once {:?}\ntwice {:?}", view(&got), view(&twice)));
        }
        if seqs.len() > 1 {
            let part: Vec<Entry> = rb.entries.iter().filter(|e| e.seq <= seqs[0] || !seqs.contains(&e.seq)).cloned().collect();
            let mid = replayed(&d.sent, &part);
            if view(&mid) != view(&want_after) && view(&mid) != view(&want_before) {
                return fail(&d, "a kill inside an operation gives neither before nor after", format!("\n got {:?}", view(&mid)));
            }
        }
        let cut = (r.next() % 64) as usize;
        let rb = d.after_stop(Some(cut));
        let got = replayed(&d.sent, &rb.entries);
        let ok = d.ops[flushed_at..].iter().any(|(_, t)| {
            let mut t = t.clone();
            t.sent.clear();
            view(&got) == view(&t)
        }) || view(&got) == view(&want_before);
        if !ok && !rb.missing {
            return fail(&d, "a power cut gives a state that was never there", format!("\n got {:?}", view(&got)));
        }
        if r.next() % 8 == 0 {
            let which = (r.next() % d.segments.len() as u64) as usize;
            if !d.segments[which].0.bytes.is_empty() {
                let mut all = vec![];
                let mut missing = false;
                for (i, (seg, _)) in d.segments.iter().enumerate() {
                    let mut bytes = seg.bytes.clone();
                    if i == which {
                        let at = (r.next() % bytes.len() as u64) as usize;
                        bytes[at] ^= 0x41;
                    }
                    let rb = read_segment(&Plain, seg.index, &seg.key(), &bytes);
                    missing |= rb.missing;
                    all.extend(rb.entries);
                }
                let got = replayed(&d.sent, &all);
                let torn_end = all.iter().map(|e| e.seq).max() < Some(d.seq);
                if view(&got) != view(&want_after) && !missing && !torn_end {
                    return fail(&d, "a bad byte lost something and nothing said so", String::new());
                }
            }
        }
    }
    None
}

// the shortest sequence that still fails for the same cause: operations
// taken out in halves, then one at a time
fn shrink(ops: Vec<Op>, fault: Fault, cut_seed: u64, cause: &str) -> Vec<Op> {
    let fails = |o: &[Op]| run(o, fault, cut_seed).is_some_and(|f| f.cause == cause);
    let mut ops = ops;
    let mut chunk = ops.len() / 2;
    while chunk >= 1 {
        let mut i = 0;
        while i < ops.len() {
            let mut fewer = ops.clone();
            fewer.drain(i..(i + chunk).min(ops.len()));
            if fails(&fewer) {
                ops = fewer;
            } else {
                i += chunk;
            }
        }
        chunk /= 2;
    }
    ops
}

// every seed, in parallel; for each cause the shortest failing sequence
fn all_failures(seeds: u64, steps: usize, fault: Fault) -> BTreeMap<&'static str, (u64, usize, String)> {
    let threads = 8u64;
    let found: Vec<(u64, Failure)> = std::thread::scope(|s| {
        let hands: Vec<_> = (0..threads)
            .map(|t| s.spawn(move || (1..=seeds).filter(|n| n % threads == t).filter_map(|n| run(&ops_of(n, steps), fault, n).map(|f| (n, f))).collect::<Vec<_>>()))
            .collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut out: BTreeMap<&'static str, (u64, usize, String)> = BTreeMap::new();
    for (seed, f) in found {
        let short = shrink(ops_of(seed, steps), fault, seed, f.cause);
        let msg = run(&short, fault, seed).map(|f| f.message).unwrap_or_default();
        let e = out.entry(f.cause).or_insert((seed, usize::MAX, String::new()));
        if short.len() < e.1 {
            *e = (seed, short.len(), msg);
        }
    }
    out
}

#[test]
fn the_journal_holds_against_stops_at_every_write() {
    let seeds: u64 = std::env::var("JOURNAL_MODEL_RUNS").ok().and_then(|n| n.parse().ok()).unwrap_or(1000);
    let t = std::time::Instant::now();
    let failures = all_failures(seeds, 40, Fault::None);
    let mut report = String::new();
    for (cause, (seed, len, msg)) in &failures {
        report.push_str(&format!("\n== {cause}: seed {seed}, {len} operations\n{msg}\n"));
    }
    eprintln!("{seeds} sequences of 40 operations in {:?}", t.elapsed());
    assert!(failures.is_empty(), "{} causes:{report}", failures.len());
}

#[test]
fn the_model_finds_each_known_fault() {
    for fault in [Fault::DeleteBeforeMove, Fault::FoldersNotKept, Fault::DeleteNotKept] {
        let found = all_failures(300, 40, fault);
        assert!(!found.is_empty(), "{fault:?} not found");
        for (cause, (_, len, _)) in &found {
            eprintln!("{fault:?}: {cause} ({len} operations)");
        }
    }
}
