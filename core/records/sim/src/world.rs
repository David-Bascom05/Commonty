//! The world a script runs in: devices with their disks, two boxes that only
//! hold bytes (and may lose or alter them), and the access list.
use crate::io::{MemDisk, SimSeal};
use crate::model;
use crate::script::{Config, Script, Step};
use commonty_records::replica::set;
use commonty_records::{Access, Batch, Checkpoint, Hash, Kind, LogId, Op, Replica, Seal};
use std::collections::BTreeMap;

pub type Device = Replica<MemDisk, SimSeal>;

/// A device that folds into pages every few changes and clears them out at
/// once, so that both are tried all the time
fn small(replica: &mut Device) {
    replica.flush_at = 3;
    replica.spare_pages = 16 << 10;
}

/// A settled checkpoint on a box: what it covers, its head and its pages
pub type Settled = (u64, Vec<u8>, BTreeMap<Hash, Vec<u8>>);

/// An untrusted box: batches written once, the settled checkpoint, and the one
/// being agreed for each (access version, checkpoint before)
#[derive(Default)]
pub struct Box_ {
    pub batches: BTreeMap<(LogId, u64), Vec<u8>>,
    pub settled: Option<Settled>,
    pub candidates: BTreeMap<(u64, Option<Hash>), Vec<u8>>,
}

impl Box_ {
    /// Written once, as far as what is held checks out: a box verifies what it
    /// is given, so a good copy replaces one that has gone bad
    fn put(&mut self, log: LogId, n: u64, sealed: &[u8]) {
        match self.batches.get(&(log, n)) {
            Some(held) if SimSeal.open(&log, n, held).is_some() => {}
            _ => drop(self.batches.insert((log, n), sealed.to_vec())),
        }
    }
}

pub struct Person {
    pub replica: Device,
    skew: u64,
    /// past every batch of this log that was sent
    tried: (LogId, u64),
}

#[derive(Default)]
pub struct Coverage {
    pub writes: u64,
    pub settled: u64,
    pub forgot: u64,
    pub removals: u64,
    pub rejoins: u64,
    pub gathered: u64,
    pub replayed: u64,
    pub unsure: u64,
    pub crashes: u64,
}

pub struct World {
    pub people: Vec<Person>,
    pub boxes: [Box_; 2],
    pub access: Access,
    /// every batch any device ever confirmed
    pub written: Vec<Batch>,
    pub coverage: Coverage,
    logs: u64,
    /// the ids made for each of the script's record numbers
    ids: BTreeMap<u64, Vec<[u8; 16]>>,
    made: u64,
    clock: u64,
    max_devices: usize,
}

/// The `made`th record id; every third one ends a page
fn new_id(made: u64) -> [u8; 16] {
    let mut r = [0; 16];
    let h = commonty_records::hash(&made.to_le_bytes());
    r.copy_from_slice(&h[..16]);
    if made % 3 == 0 {
        r[0] = 0;
        r[1] = 0;
    }
    r
}

impl World {
    pub fn new(max_devices: u64) -> World {
        World { people: Vec::new(), boxes: Default::default(), access: Access::default(), written: Vec::new(), coverage: Coverage::default(), logs: 0, ids: BTreeMap::new(), made: 0, clock: 0, max_devices: max_devices as usize }
    }

    fn new_log(&mut self) -> LogId {
        self.logs += 1;
        let h = commonty_records::hash(&self.logs.to_le_bytes());
        let mut log = [0; 16];
        log.copy_from_slice(&h[..16]);
        log
    }

    fn pick(&self, device: u64) -> Option<usize> {
        (!self.people.is_empty()).then(|| (device % self.people.len() as u64) as usize)
    }

    /// Keeps the model's copy of what a device's confirmed write was
    fn confirmed(&mut self, i: usize, n: u64) {
        let r = &self.people[i].replica;
        if r.disk.died() {
            return;
        }
        let log = r.log;
        let batch = r.batches().find(|b| b.0 == log && b.1 == n).and_then(|b| Batch::decode(&SimSeal.open(&log, n, b.2)?));
        match batch {
            Some(b) => self.written.push(b),
            // already folded into a settled checkpoint as it was written
            None => unreachable!("a write was settled before anyone agreed"),
        }
    }

    /// Own batches on a device's disk the model has not heard of, or has
    /// under a number they were since joined at
    fn adopt(&mut self, i: usize) {
        let r = &self.people[i].replica;
        let log = r.log;
        let found: Vec<Batch> = r.batches().filter(|b| b.0 == log).filter_map(|b| Batch::decode(&SimSeal.open(&b.0, b.1, b.2)?)).collect();
        if let Some(from) = found.iter().filter(|f| self.written.iter().any(|w| w.log == log && w.n == f.n && w != *f)).map(|f| f.n).min() {
            self.written.retain(|w| w.log != log || w.n < from);
        }
        let new: Vec<Batch> = found.into_iter().filter(|f| !self.written.iter().any(|w| w.log == log && w.n == f.n)).collect();
        self.written.extend(new);
    }

    fn write(&mut self, i: usize, ops: Vec<Op>) {
        self.clock += 1;
        let time = self.clock.wrapping_add(self.people[i].skew);
        // a device alone could settle in the same step: then keep the batch first
        let log = self.people[i].replica.log;
        let before = self.people[i].replica.applied().get(&log).map_or(0, |h| h.count);
        let mut probe = Replica::open(log, self.people[i].replica.disk.clone(), SimSeal, self.people[i].replica.access().clone()).expect("a journal in memory");
        small(&mut probe);
        probe.disk.fuse = None;
        if let Ok(n) = probe.write(ops.clone(), time) {
            debug_assert_eq!(n, before);
        }
        let probed = probe.batches().find(|b| b.0 == log && b.1 == before).and_then(|b| Batch::decode(&SimSeal.open(&log, before, b.2)?));
        if let Ok(n) = self.people[i].replica.write(ops, time) {
            self.coverage.writes += 1;
            match probed {
                Some(b) if !self.people[i].replica.disk.died() => self.written.push(b),
                _ => self.confirmed(i, n),
            }
        }
    }

    /// The record of the script's number `slot` that this device can see and
    /// has not seen deleted
    fn visible(&self, i: usize, slot: u64) -> Option<[u8; 16]> {
        let cells = self.people[i].replica.cells();
        self.ids.get(&slot)?.iter().copied().find(|id| !cells.record("t", id).is_empty() && !cells.is_deleted("t", id))
    }

    /// That record, or a new one with a random id, as an app makes
    fn record(&mut self, i: usize, slot: u64) -> [u8; 16] {
        self.visible(i, slot).unwrap_or_else(|| {
            self.made += 1;
            let id = new_id(self.made);
            self.ids.entry(slot).or_default().push(id);
            id
        })
    }

    /// Both ways with one box, as far as it answers
    pub fn sync(&mut self, i: usize, at: usize) {
        let was = self.people[i].replica.settled().map(Checkpoint::id);
        let access = self.access.clone();
        let p = &mut self.people[i];
        p.replica.set_access(access);
        let b = &mut self.boxes[at];
        // a box's settled checkpoint first: the batches under it may be gone
        if let Some((_, head, pages)) = &b.settled {
            p.replica.start_from_head(head, |name| pages.get(name).cloned());
        }
        for ((log, n), sealed) in &b.batches {
            p.replica.receive(*log, *n, sealed);
        }
        // a dead device sends nothing: what only its memory holds is gone
        if p.replica.disk.died() {
            return;
        }
        self.send(i, at);
        if self.people[i].replica.disk.died() {
            return;
        }
        let p = &mut self.people[i];
        let b = &mut self.boxes[at];
        let key = (p.replica.access().version, p.replica.settled().map(Checkpoint::id));
        if let Some(manifest) = b.candidates.get(&key) {
            if !p.replica.owes_ack() {
                p.replica.verify_manifest(manifest);
            }
        }
        let owes = p.replica.owes_ack();
        if owes {
            self.write(i, Vec::new());
            if self.people[i].replica.disk.died() {
                return;
            }
            self.send(i, at);
        }
        self.publish(i, was);
        self.people[i].replica.compact();
    }

    /// What a device holds goes to one box, its own that has not left in as
    /// few batches as can be
    fn send(&mut self, i: usize, at: usize) {
        let p = &mut self.people[i];
        let log = p.replica.log;
        let held = self.boxes[at].batches.range((log, 0)..=(log, u64::MAX)).next_back().map_or(0, |((_, n), _)| n + 1);
        let tried = if p.tried.0 == log { p.tried.1 } else { 0 };
        if p.replica.gather(held.max(tried)) {
            self.coverage.gathered += 1;
            if !self.people[i].replica.disk.died() {
                self.adopt(i);
            }
        }
        let p = &mut self.people[i];
        if p.replica.disk.died() {
            return;
        }
        let most = p.replica.batches().filter(|b| b.0 == log).map(|b| b.1 + 1).max().unwrap_or(0);
        p.tried = (log, most.max(tried));
        for (log, n, sealed) in p.replica.batches() {
            self.boxes[at].put(log, n, sealed);
        }
    }

    /// Puts what a device holds on both boxes, and drops what settled
    fn publish(&mut self, i: usize, was: Option<Hash>) {
        let p = &self.people[i];
        if p.replica.disk.died() {
            return;
        }
        let Some(cp) = p.replica.settled() else { return };
        if was != Some(cp.id()) {
            self.coverage.settled += 1;
            if !cp.floor.is_empty() {
                self.coverage.forgot += 1;
            }
        }
        let total: u64 = cp.frontier.values().map(|h| h.count).sum();
        let (Some(head), Some(names)) = (p.replica.settled_head(), p.replica.page_names(cp)) else { return };
        let pages: BTreeMap<Hash, Vec<u8>> = names.iter().filter_map(|n| Some((*n, p.replica.page(n)?))).collect();
        for b in &mut self.boxes {
            if b.settled.as_ref().is_none_or(|s| s.0 < total) {
                b.settled = Some((total, head.clone(), pages.clone()));
                b.batches.retain(|(log, n), _| *n >= cp.frontier.get(log).map_or(0, |h| h.count));
            }
        }
    }

    fn checkpoint(&mut self, i: usize, b: usize) {
        self.sync(i, b);
        let p = &mut self.people[i];
        if p.replica.access().version != self.access.version || p.replica.access().upto(&p.replica.log) != u64::MAX {
            return;
        }
        let key = (p.replica.access().version, p.replica.settled().map(Checkpoint::id));
        if !self.boxes[b].candidates.contains_key(&key) {
            let Some(cp) = p.replica.make_checkpoint() else { return };
            let log = p.replica.log;
            let own = p.replica.applied().get(&log).map_or(0, |h| h.count);
            p.tried = (log, own.max(if p.tried.0 == log { p.tried.1 } else { 0 }));
            for bx in &mut self.boxes {
                bx.candidates.entry(key).or_insert_with(|| cp.manifest());
            }
        }
        self.sync(i, b);
    }

    /// A writing device admits a log: the new one starts from what it has
    fn admit(&mut self, log: LogId) {
        let start = self
            .people
            .iter()
            .find(|p| self.access.upto(&p.replica.log) == u64::MAX)
            .map_or_else(Vec::new, |p| p.replica.applied().iter().map(|(l, h)| (*l, h.count)).collect());
        self.access.admit(log, start);
    }

    fn new_device(&mut self) {
        if self.people.len() >= self.max_devices {
            return;
        }
        let log = self.new_log();
        self.admit(log);
        let mut replica = Replica::open(log, MemDisk::default(), SimSeal, self.access.clone()).expect("a journal in memory");
        small(&mut replica);
        for b in &self.boxes {
            if let Some((_, head, pages)) = &b.settled {
                replica.start_from_head(head, |name| pages.get(name).cloned());
            }
        }
        self.people.push(Person { replica, skew: 0, tried: Default::default() });
    }

    fn remove(&mut self, admin: usize, device: usize) {
        let log = self.people[device].replica.log;
        if admin == device || self.access.upto(&log) != u64::MAX {
            return;
        }
        // the remover syncs first: what it then has seen stays
        self.sync(admin, 0);
        self.sync(admin, 1);
        let r = &self.people[admin].replica;
        if r.access().upto(&r.log) != u64::MAX {
            return;
        }
        let head = r.applied().get(&log).copied().unwrap_or_default();
        self.access.remove(log, head.count, head.last);
        self.coverage.removals += 1;
        self.sync(admin, 0);
    }

    fn rejoin(&mut self, i: usize) {
        let old_log = self.people[i].replica.log;
        let Some((count, _)) = self.access.cut(&old_log) else { return };
        self.people[i].replica.set_access(self.access.clone());
        let log = self.new_log();
        self.admit(log);
        let mut fresh = Replica::open(log, MemDisk::default(), SimSeal, self.access.clone()).expect("a journal in memory");
        small(&mut fresh);
        for b in &self.boxes {
            if let Some((_, head, pages)) = &b.settled {
                fresh.start_from_head(head, |name| pages.get(name).cloned());
            }
        }
        for b in &self.boxes {
            for ((log, n), sealed) in &b.batches {
                fresh.receive(*log, *n, sealed);
            }
        }
        let old = std::mem::replace(&mut self.people[i].replica, fresh);
        let (safe, unsure) = old.unsent(count, &self.people[i].replica);
        self.coverage.rejoins += 1;
        self.coverage.unsure += unsure.len() as u64;
        self.coverage.replayed += safe.len() as u64;
        // what it keeps for others (batches not on a box) is not lost with it
        for (log, n, sealed) in old.batches() {
            if n < self.access.upto(&log) {
                self.boxes[0].put(log, n, sealed);
            }
        }
        if !safe.is_empty() {
            self.write(i, safe);
        }
    }

    pub fn step(&mut self, s: &Step) {
        match *s {
            Step::Write { device, record: rec, field, value } => {
                let Some(i) = self.pick(device) else { return };
                let id = self.record(i, rec);
                let kind = [Kind::Latest, Kind::Latest, Kind::Both, Kind::Newest][field as usize % 4];
                let v = value.to_le_bytes();
                self.write(i, vec![set("t", id, &format!("f{}", field % 4), kind, b"", Some(&v))]);
            }
            Step::Delete { device, record: rec } => {
                let Some(i) = self.pick(device) else { return };
                if let Some(id) = self.visible(i, rec) {
                    self.write(i, vec![set("t", id, "deleted", Kind::Latest, b"", Some(&[1]))]);
                }
            }
            Step::Member { device, record: rec, member, add } => {
                let Some(i) = self.pick(device) else { return };
                let id = self.record(i, rec);
                self.write(i, vec![set("t", id, "labels", Kind::Member, &[member as u8], add.then_some(&[][..]))]);
            }
            Step::Sync { device, box_ } => {
                let Some(i) = self.pick(device) else { return };
                self.sync(i, box_ as usize % 2);
            }
            Step::Checkpoint { device, box_ } => {
                let Some(i) = self.pick(device) else { return };
                self.checkpoint(i, box_ as usize % 2);
            }
            Step::Crash { device, after, torn } => {
                let Some(i) = self.pick(device) else { return };
                self.coverage.crashes += 1;
                // die in the middle of whatever the next few operations are
                self.people[i].replica.disk.fuse = Some(after);
                let id = self.record(i, torn % 6);
                self.write(i, vec![set("t", id, "f0", Kind::Latest, b"", Some(b"c"))]);
                // a dead device sends nothing
                if !self.people[i].replica.disk.died() {
                    self.sync(i, (torn % 2) as usize);
                }
                let p = &mut self.people[i];
                let mut disk = std::mem::take(&mut p.replica.disk);
                disk.crash(torn);
                let log = p.replica.log;
                let access = p.replica.access().clone();
                p.replica = Replica::open(log, disk, SimSeal, access).expect("a journal in memory");
                small(&mut p.replica);
                // a write not yet confirmed may still have reached the disk
                self.adopt(i);
            }
            Step::NewDevice => self.new_device(),
            Step::Remove { admin, device } => {
                let (Some(a), Some(d)) = (self.pick(admin), self.pick(device)) else { return };
                self.remove(a, d);
            }
            Step::Rejoin { device } => {
                let Some(i) = self.pick(device) else { return };
                self.rejoin(i);
            }
            Step::Skew { device, by } => {
                let Some(i) = self.pick(device) else { return };
                self.people[i].skew = by;
            }
            Step::BoxWipe { box_ } => self.boxes[box_ as usize % 2] = Box_::default(),
            Step::BoxForget { box_, pick } => {
                let b = &mut self.boxes[box_ as usize % 2];
                if let Some(k) = b.batches.keys().nth((pick % b.batches.len().max(1) as u64) as usize).copied() {
                    b.batches.remove(&k);
                }
            }
            Step::BoxFlip { box_, pick } => {
                let b = &mut self.boxes[box_ as usize % 2];
                let at = (pick % b.batches.len().max(1) as u64) as usize;
                if let Some(v) = b.batches.values_mut().nth(at) {
                    let i = (pick >> 8) as usize % v.len();
                    v[i] ^= 1 << (pick % 8);
                }
            }
        }
    }

    /// Faults stop and every device syncs until nothing more moves; then all
    /// must show what the model says
    pub fn check(&mut self) -> Result<(), String> {
        // altered bytes are replaced by the devices' own copies
        for b in &mut self.boxes {
            b.batches.retain(|(log, n), v| SimSeal.open(log, *n, v).is_some());
        }
        for _ in 0..4 {
            for i in 0..self.people.len() {
                self.sync(i, 0);
                self.sync(i, 1);
            }
        }
        let want = model::expected(&self.written, &self.access);
        for (i, p) in self.people.iter().enumerate() {
            if self.access.upto(&p.replica.log) != u64::MAX {
                continue;
            }
            let got = model::of(p.replica.cells());
            if got != want {
                let cell = want.keys().chain(got.keys()).find(|k| want.get(*k) != got.get(*k));
                return Err(format!("device {i} differs at {cell:?}: has {:?}, should have {:?}", cell.and_then(|c| got.get(c)), cell.and_then(|c| want.get(c))));
            }
        }
        Ok(())
    }
}

pub struct Outcome {
    pub failure: Option<String>,
    pub coverage: Coverage,
}

pub fn run(script: &Script, cfg: &Config) -> Outcome {
    let mut w = World::new(cfg.devices);
    for s in &script.steps {
        w.step(s);
    }
    let failure = w.check().err();
    Outcome { failure, coverage: w.coverage }
}
