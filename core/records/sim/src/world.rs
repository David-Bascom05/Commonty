//! The world a script runs in: devices with their disks, two boxes that only
//! hold bytes (and may lose or alter them), and the access list.
use crate::io::{MemDisk, SimSeal};
use crate::model;
use crate::script::{Config, Script, Step};
use commonty_records::replica::set;
use commonty_records::{Access, Batch, Checkpoint, Hash, Kind, LogId, Op, Replica, Seal};
use commonty_records::{hash, OpRef, Refused};
use std::collections::BTreeMap;

pub type Device = Replica<MemDisk, SimSeal>;

/// A device that folds into pages every few changes and clears them out at
/// once, so that both are tried all the time
fn small(replica: &mut Device) {
    replica.flush_at = 3;
    // every other device clears them whenever it may
    replica.spare_pages = if replica.log[0] % 2 == 0 { 0 } else { 16 << 10 };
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
    /// its disk is failing, until it is opened again
    failing: bool,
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
    pub failures: u64,
    pub counts: u64,
    pub heard: u64,
    pub lies: u64,
    pub restored: u64,
}

/// The member that keeps to no rule: the next number of its log and the hash
/// of its last batch
struct Liar {
    log: LogId,
    n: u64,
    prev: Hash,
}

pub struct World {
    pub people: Vec<Person>,
    pub boxes: [Box_; 2],
    pub access: Access,
    /// every batch any device ever confirmed
    pub written: Vec<Batch>,
    pub coverage: Coverage,
    /// the first promise found broken
    pub failure: Option<String>,
    liar: Option<Liar>,
    /// what it wrote
    pub lies: Vec<Batch>,
    /// records put back once deleted
    restored: std::collections::BTreeSet<[u8; 16]>,
    logs: u64,
    /// the ids made for each of the script's record numbers
    ids: BTreeMap<u64, Vec<[u8; 16]>>,
    made: u64,
    clock: u64,
    max_devices: usize,
    /// the liar writes to no record that was deleted: once forgotten, that is a
    /// new record, as any member may make
    pub known: bool,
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
        World { people: Vec::new(), boxes: Default::default(), access: Access::default(), written: Vec::new(), coverage: Coverage::default(), failure: None, liar: None, lies: Vec::new(), restored: Default::default(), logs: 0, ids: BTreeMap::new(), made: 0, clock: 0, max_devices: max_devices as usize, known: false }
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

    fn fail(&mut self, what: String) {
        self.failure.get_or_insert(what);
    }

    /// Own batches on a device's disk the model has not heard of, or has
    /// under a number they were since joined at. Joined, they say the same
    /// changes in the same order
    fn adopt(&mut self, i: usize) {
        let r = &self.people[i].replica;
        let log = r.log;
        let found: Vec<Batch> = r.batches().filter(|b| b.0 == log).filter_map(|b| Batch::decode(&SimSeal.open(&b.0, b.1, b.2)?)).collect();
        if let Some(from) = found.iter().filter(|f| self.written.iter().any(|w| w.log == log && w.n == f.n && w != *f)).map(|f| f.n).min() {
            fn changes(of: &[&Batch]) -> Vec<Op> {
                of.iter().flat_map(|b| b.ops.iter().cloned().map(|o| Op { replaces: Vec::new(), ..o })).collect()
            }
            let mut old: Vec<&Batch> = self.written.iter().filter(|w| w.log == log && w.n >= from).collect();
            old.sort_by_key(|b| b.n);
            let new: Vec<&Batch> = found.iter().filter(|f| f.n >= from).collect();
            if !changes(&new).starts_with(&changes(&old)) {
                self.fail(format!("device {i}: joining changed what it had written from its batch {from} on"));
            }
            self.written.retain(|w| w.log != log || w.n < from);
        }
        let new: Vec<Batch> = found.into_iter().filter(|f| !self.written.iter().any(|w| w.log == log && w.n == f.n)).collect();
        self.written.extend(new);
    }

    fn write(&mut self, i: usize, ops: Vec<Op>) {
        self.clock += 1;
        let time = self.clock.wrapping_add(self.people[i].skew);
        let p = &mut self.people[i];
        let log = p.replica.log;
        let n = p.replica.applied().get(&log).map_or(0, |h| h.count);
        // agreeing, it could settle in the same step, and the batch is folded
        // at once: a copy of the device says what it will have written
        let probed = p.replica.owes_ack().then(|| {
            let disk = p.replica.disk.clone();
            disk.mend();
            let mut probe = Replica::open(log, disk, SimSeal, p.replica.access().clone()).ok()?;
            small(&mut probe);
            probe.write(ops.clone(), time).ok()?;
            let found = probe.batches().find(|b| b.0 == log && b.1 == n).and_then(|b| Batch::decode(&SimSeal.open(&log, n, b.2)?));
            found
        });
        match self.people[i].replica.write(ops, time) {
            Ok(n) => {
                let r = &self.people[i].replica;
                if r.disk.died() {
                    return;
                }
                self.coverage.writes += 1;
                let held = r.batches().find(|b| b.0 == log && b.1 == n).and_then(|b| Batch::decode(&SimSeal.open(&log, n, b.2)?));
                match held.or(probed.flatten()) {
                    Some(b) => {
                        self.saw_what_it_replaces(i, &b);
                        self.written.push(b);
                    }
                    None => self.fail(format!("device {i}: a confirmed write is nowhere")),
                }
            }
            // what it needs has not reached it, or it is no writer now
            Err(Refused::NotAWriter) => {}
            Err(Refused::Disk) if self.people[i].failing => {}
            Err(e) => self.fail(format!("device {i} may write and was refused: {e:?}")),
        }
    }

    /// A write replaces the values its writer had, no more and no fewer, and
    /// says rightly whether the record was there
    fn saw_what_it_replaces(&mut self, i: usize, b: &Batch) {
        let records: std::collections::BTreeSet<[u8; 16]> = b.ops.iter().map(|o| o.record).collect();
        for record in records {
            let before: Vec<Batch> = (self.written.iter().chain(&self.lies))
                .filter(|w| w.n < b.saw(&w.log) && w.ops.iter().any(|o| o.record == record))
                .map(|w| Batch { ops: w.ops.iter().map(|o| if o.record == record { o.clone() } else { Op { record: [0; 16], ..o.clone() } }).collect(), ..w.clone() })
                .collect();
            let view = model::all(before.iter());
            // a deleted one may have been forgotten, or not yet; put back, it
            // may lack what was
            if model::deleted(&view, "t", &record) || self.restored.contains(&record) {
                continue;
            }
            let there = view.keys().any(|k| k.1 == record);
            for op in b.ops.iter().filter(|o| o.record == record) {
                let name = (op.table.clone(), op.record, op.field.clone(), op.member.clone(), op.kind);
                let mut had: Vec<OpRef> = if op.kind.replaces() { view.get(&name).map_or_else(Vec::new, |v| v.iter().map(|v| v.at).collect()) } else { Vec::new() };
                // one that takes out, made again, still names what it took out,
                // though it had not seen that count: it takes out nothing else
                let mut replaces: Vec<OpRef> = op.replaces.iter().filter(|r| op.value.is_some() || r.log == b.log || r.n < b.saw(&r.log)).copied().collect();
                had.sort_unstable();
                replaces.sort_unstable();
                if had != replaces || op.creates == there {
                    self.fail(format!("device {i} wrote over {replaces:?} where it had {had:?}; creates: {}, was there: {there}", op.creates));
                }
            }
        }
    }

    /// What a device shows is what the batches it says it has applied make, and
    /// among them is every one it confirmed itself and that counts
    fn look(&mut self, i: usize, when: &str) {
        let r = &self.people[i].replica;
        let applied = |b: &&Batch| b.n < r.applied().get(&b.log).map_or(0, |h| h.count);
        let lost = self.written.iter().find(|w| w.log == r.log && w.n < r.access().upto(&r.log) && !applied(w)).map(|w| w.n);
        let want = model::visible(model::all(self.written.iter().chain(&self.lies).filter(applied)));
        let got = model::of(r.cells());
        let broken = r.broken();
        if let Some(n) = lost {
            self.fail(format!("device {i} {when}: its confirmed batch {n} does not count"));
        }
        if broken {
            self.fail(format!("device {i} {when}: cannot read its own pages"));
        } else if !self.as_should(i, &got, &want) {
            self.fail(format!("device {i} {when}: {}", differs(&got, &want)));
        }
    }

    /// The same, but for the counts of a record that was put back: a clean-up may
    /// have forgotten what others had counted without knowing it was back, each
    /// time it was. All else of it stays
    fn as_should(&self, i: usize, got: &model::View, want: &model::View) -> bool {
        let r = &self.people[i].replica;
        if self.restored.is_empty() {
            return got == want;
        }
        let back: Vec<&Batch> = self.written.iter().filter(|b| b.ops.iter().any(|o| o.field == "deleted" && o.value.as_deref() == Some(&[0]))).collect();
        let knew = |record: &[u8; 16], at: &OpRef| {
            let mut of_it = back.iter().filter(|b| b.ops.iter().any(|o| o.record == *record && o.field == "deleted"));
            let Some(b) = self.written.iter().find(|b| b.log == at.log && b.n == at.n) else { return true };
            of_it.all(|r| (r.log, r.n) == (b.log, b.n) || b.saw(&r.log) > r.n || (r.log == b.log && r.n < b.n))
        };
        let none = Vec::new();
        want.keys().chain(got.keys()).all(|k| {
            let (g, w) = (got.get(k).unwrap_or(&none), want.get(k).unwrap_or(&none));
            g == w || k.4 == commonty_records::Kind::Counter && self.restored.contains(&k.1) && {
                let refs = |v: &[model::Held]| v.iter().map(|h| (h.at, h.bytes.clone())).collect::<Vec<_>>();
                let (g, w) = (refs(g), refs(w));
                // what stands where a later one was forgotten: the latest of
                // those whose writers knew
                let applied = |b: &&Batch| b.n < r.applied().get(&b.log).map_or(0, |h| h.count);
                let known: Vec<Batch> = self.written.iter().chain(&self.lies).filter(applied).map(|b| {
                    let at = OpRef { log: b.log, n: b.n, index: 0 };
                    Batch { ops: b.ops.iter().map(|o| if o.record != k.1 || knew(&k.1, &at) { o.clone() } else { Op { record: [0; 16], ..o.clone() } }).collect(), ..b.clone() }
                }).collect();
                let known = model::all(known.iter());
                let stands = known.get(k).map_or_else(Vec::new, |v| refs(v));
                g.iter().all(|v| w.contains(v) || stands.contains(v)) && w.iter().all(|v| g.contains(v) || !knew(&k.1, &v.0))
            }
        })
    }

    /// The app is opened again: after a crash that left `torn` of what was not
    /// synced, or after the disk failed
    fn reopen(&mut self, i: usize, torn: Option<u64>) {
        let p = &mut self.people[i];
        let mut disk = std::mem::take(&mut p.replica.disk);
        match torn {
            Some(torn) => disk.crash(torn),
            // what a refused write left in the journal is read again, and by
            // then the system has written it out
            None => {
                disk.mend();
                disk.synced = disk.data.len();
            }
        }
        p.failing = false;
        let (log, access) = (p.replica.log, p.replica.access().clone());
        match Replica::open(log, disk, SimSeal, access) {
            Ok(replica) => p.replica = replica,
            Err(e) => {
                self.fail(format!("device {i} does not open again: {e}"));
                return;
            }
        }
        small(&mut self.people[i].replica);
        // a write not yet confirmed may still have reached the disk
        self.adopt(i);
        self.look(i, "opened again");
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

    /// Takes in what one box has
    fn hear(&mut self, i: usize, at: usize) {
        let access = self.access.clone();
        let p = &mut self.people[i];
        p.replica.set_access(access);
        let b = &self.boxes[at];
        // a box's settled checkpoint first: the batches under it may be gone
        // taken only where it covers more than the one held, as a store does
        let have: u64 = p.replica.settled().map_or(0, |c| c.frontier.values().map(|h| h.count).sum());
        if let Some((_, head, pages)) = b.settled.as_ref().filter(|s| s.0 > have) {
            p.replica.start_from_head(head, |name| pages.get(name).cloned());
        }
        for ((log, n), sealed) in &b.batches {
            p.replica.receive(*log, *n, sealed);
        }
    }

    /// Both ways with one box, as far as it answers
    pub fn sync(&mut self, i: usize, at: usize) {
        let was = self.people[i].replica.settled().map(Checkpoint::id);
        self.hear(i, at);
        let p = &mut self.people[i];
        // a dead device sends nothing: what only its memory holds is gone
        if p.replica.disk.died() {
            return;
        }
        // what it sent can never count: it joins again
        let p = &self.people[i];
        let own = p.replica.log;
        let shut = p.replica.shut_out(&own).filter(|_| self.access.upto(&own) == u64::MAX && !p.failing);
        if let Some(from) = shut {
            let under = p.replica.settled().and_then(|c| c.frontier.get(&own)).copied().unwrap_or_default();
            let last = match from.checked_sub(1).filter(|_| from > under.count) {
                Some(last) => p.replica.batches().find(|b| b.0 == own && b.1 == last).and_then(|b| SimSeal.open(&own, last, b.2)).map_or(under.last, |plain| commonty_records::hash(&plain)),
                None => under.last,
            };
            self.access.remove(own, from, last);
            self.rejoin(i);
        }
        self.send(i, at);
        if self.people[i].replica.disk.died() {
            return;
        }
        let p = &mut self.people[i];
        let b = &mut self.boxes[at];
        let key = (p.replica.access().version, p.replica.settled().map(Checkpoint::id));
        if let Some(manifest) = b.candidates.get(&key) {
            if !p.replica.owes_ack() && !p.replica.verify_manifest(manifest) && p.replica.stands_before(manifest) {
                if let Some(own) = p.replica.next_checkpoint() {
                    b.candidates.insert(key, own.manifest());
                }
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
        // its journal may not say what it would send: a store that sent it all
        // the same goes on with a new log (store/tests/hunt.rs)
        if self.people[i].replica.broken() {
            return;
        }
        let p = &mut self.people[i];
        let most = p.replica.batches().filter(|b| b.0 == log).map(|b| b.1 + 1).max().unwrap_or(0);
        // noted before anything goes, or nothing does
        if p.replica.disk.died() || (most > tried && !p.replica.disk.notes()) || p.replica.disk.died() {
            return;
        }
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
        // one that covers no more than the last, or nothing, can stop every
        // later one (store/tests/hunt.rs, a_checkpoint_of_nothing); a store
        // offers one by itself only over much that is new
        let covers = |f: &commonty_records::checkpoint::Frontier| f.values().map(|h| h.count).sum::<u64>();
        if covers(p.replica.applied()) <= p.replica.settled().map_or(0, |c| covers(&c.frontier)) {
            return;
        }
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
        self.people.push(Person { replica, skew: 0, tried: Default::default(), failing: false });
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
        // not while a box shows it something it cannot read yet (`Store::remove`)
        let held = |n: u64| r.batches().any(|x| x.0 == log && x.1 == n);
        let more = self.boxes.iter().any(|b| {
            b.batches.keys().any(|(l, n)| *l == log && *n >= head.count && !held(*n)) || b.settled.as_ref().is_some_and(|(_, head, _)| r.would_take(head) && r.sound(head))
        });
        if more || r.lacks(&log) {
            return;
        }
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
        let (safe, unsure) = old.unsent(count, &self.people[i].replica).expect("its own batches open");
        self.coverage.rejoins += 1;
        self.coverage.unsure += unsure.len() as u64;
        self.coverage.replayed += safe.len() as u64;
        let mut safe = self.counted_again(i, &old_log, count, safe, &unsure);
        // what it keeps for others (batches not on a box) is not lost with it
        for (log, n, sealed) in old.batches() {
            if n < self.access.upto(&log) {
                self.boxes[0].put(log, n, sealed);
            }
        }
        safe.retain(|o| self.failure.is_none() || o.kind != Kind::Counter);
        if !safe.is_empty() {
            self.write(i, safe);
        }
    }

    /// What a device coming back had counted and no one has: given to it as
    /// what to add, whichever way it is to be made again. Each as one change,
    /// under the new log's own total
    fn counted_again(&mut self, i: usize, old: &LogId, cut: u64, safe: Vec<Op>, unsure: &[Op]) -> Vec<Op> {
        let plays = |o: &Op| o.value.as_deref().and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes);
        let most = |upto: u64, record: [u8; 16]| self.written.iter().filter(|w| w.log == *old && w.n < upto).flat_map(|w| &w.ops).filter(|o| o.kind == Kind::Counter && o.record == record).map(plays).max().unwrap_or(0);
        let records: std::collections::BTreeSet<[u8; 16]> = self.written.iter().filter(|w| w.log == *old && w.n >= cut).flat_map(|w| &w.ops).filter(|o| o.kind == Kind::Counter).map(|o| o.record).collect();
        let mut wrong = None;
        // forgotten and put back, a count starts again from nothing
        for record in records.into_iter().filter(|r| !self.restored.contains(r)) {
            let want = most(u64::MAX, record) - most(cut, record);
            // one no longer there: what is kept for the person is dropped today
            if !safe.iter().any(|o| o.kind == Kind::Counter && o.record == record) && unsure.iter().any(|o| o.kind == Kind::Counter && o.record == record) {
                continue;
            }
            let given = safe.iter().chain(unsure).filter(|o| o.kind == Kind::Counter && o.record == record).map(plays).max().unwrap_or(0);
            if given != want {
                wrong = Some(format!("device {i} counted {want} that no one has, and is given {given} to add"));
            }
        }
        if let Some(wrong) = wrong {
            self.fail(wrong);
        }
        let member = self.people[i].replica.log.to_vec();
        let mut again: Vec<Op> = Vec::new();
        for mut op in safe {
            if op.kind == Kind::Counter {
                op.member.clone_from(&member);
                again.retain(|o| !(o.kind == Kind::Counter && o.record == op.record));
            }
            again.push(op);
        }
        again
    }

    /// One batch of the member that keeps to no rule: signed, in its place in
    /// its own log, and for the rest anything
    fn lie(&mut self, at: usize, pick: u64) {
        let mut r = crate::rng::Rng(pick);
        if self.liar.is_none() {
            let log = self.new_log();
            self.admit(log);
            self.liar = Some(Liar { log, n: 0, prev: [0; 32] });
        }
        let Some(liar) = &self.liar else { return };
        let (log, n, prev) = (liar.log, liar.n, liar.prev);
        let everyone = self.written.iter().chain(&self.lies);
        // it saw what is there, or less, or more, or nothing
        let mut seen = BTreeMap::new();
        for b in everyone.clone().filter(|b| b.log != log) {
            let c: &mut u64 = seen.entry(b.log).or_default();
            *c = (*c).max(b.n + 1);
        }
        match r.below(5) {
            0 | 1 => {}
            2 => seen.values_mut().for_each(|c| *c = r.below(*c + 1)),
            3 => seen.clear(),
            _ => seen.values_mut().for_each(|c| *c += r.below(2)),
        }
        let top = everyone.clone().map(|b| b.num).max().unwrap_or(0);
        let num = match r.below(4) {
            0 | 1 => top + 1,
            2 => r.below(top + 2),
            _ => top + r.below(1 << 24),
        };
        let offered: Vec<Hash> = self.boxes.iter().flat_map(|b| b.candidates.values()).map(|m| hash(m)).collect();
        let ack = (!offered.is_empty() && r.chance(700)).then(|| offered[r.below(offered.len() as u64) as usize]);
        let known: Vec<(OpRef, &Op)> = everyone.flat_map(|b| b.ops.iter().enumerate().map(|(i, o)| (OpRef { log: b.log, n: b.n, index: i as u32 }, o))).collect();
        let mut ops = Vec::new();
        for _ in 0..r.below(3) {
            let Some((at, op)) = known.get(r.below(known.len() as u64) as usize) else { break };
            let mut op = Op::clone(op);
            op.value = r.chance(800).then(|| r.next_u64().to_le_bytes().to_vec());
            op.time = r.next_u64() >> r.below(64);
            op.creates = r.chance(500);
            op.replaces = if r.chance(500) { vec![*at] } else { op.replaces };
            if op.field == "deleted" && r.chance(500) {
                op.value = Some(vec![1]);
            }
            ops.push(op);
        }
        if self.known {
            // to a record deleted and forgotten it is a new one, of one field:
            // it could make any other as well
            let gone: std::collections::BTreeSet<[u8; 16]> =
                self.written.iter().chain(&self.lies).flat_map(|b| &b.ops).filter(|o| o.field == "deleted" && o.value.as_deref() == Some(&[1])).map(|o| o.record).collect();
            ops.retain(|o| !gone.contains(&o.record));
        }
        let batch = Batch { log, n, num, prev, seen: seen.into_iter().collect(), ack, ops };
        let plain = batch.encode();
        self.boxes[at].put(log, n, &SimSeal.seal(&log, n, &plain));
        self.liar = Some(Liar { log, n: n + 1, prev: hash(&plain) });
        self.lies.push(batch);
        self.coverage.lies += 1;
    }

    /// Nothing but a failing disk stops a device
    fn unbroken(&mut self) {
        if let Some(i) = self.people.iter().position(|p| p.replica.broken()) {
            self.fail(format!("device {i} cannot read its own pages, and no disk failed"));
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
            Step::Restore { device, record: rec } => {
                let Some(i) = self.pick(device) else { return };
                let cells = self.people[i].replica.cells();
                let Some(id) = self.ids.get(&rec).and_then(|ids| ids.iter().copied().find(|id| cells.is_deleted("t", id))) else { return };
                let mut ops = vec![set("t", id, "deleted", Kind::Latest, b"", Some(&[0]))];
                let own = self.people[i].replica.log;
                cells.each(|k, v| {
                    // another's count is its own to write: made again here, it
                    // would stand over what that one counts meanwhile
                    if k.record == id && &*k.field != "deleted" && (k.kind != Kind::Counter || k.member == own) {
                        if let Some(v) = commonty_records::state::shown(k.kind, v) {
                            ops.push(set("t", id, &k.field, k.kind, &k.member, Some(&v.bytes)));
                        }
                    }
                });
                self.coverage.restored += 1;
                self.restored.insert(id);
                self.write(i, ops);
            }
            Step::Member { device, record: rec, member, add } => {
                let Some(i) = self.pick(device) else { return };
                let id = self.record(i, rec);
                self.write(i, vec![set("t", id, "labels", Kind::Member, &[member as u8], add.then_some(&[][..]))]);
            }
            Step::Count { device, record: rec, by } => {
                let Some(i) = self.pick(device) else { return };
                let id = self.record(i, rec);
                let r = &self.people[i].replica;
                let had = total(r, id);
                let member = r.log;
                self.coverage.counts += 1;
                self.write(i, vec![set("t", id, "plays", Kind::Counter, &member, Some(&(had + by).to_le_bytes()))]);
            }
            Step::Hear { device, box_ } => {
                let Some(i) = self.pick(device) else { return };
                self.coverage.heard += 1;
                self.hear(i, box_ as usize % 2);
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
                self.people[i].replica.disk.dies_after(after);
                let id = self.record(i, torn % 6);
                self.write(i, vec![set("t", id, "f0", Kind::Latest, b"", Some(b"c"))]);
                // a dead device sends nothing
                if !self.people[i].replica.disk.died() {
                    self.sync(i, (torn % 2) as usize);
                }
                self.reopen(i, Some(torn));
            }
            Step::DiskFails { device, after, on } => {
                let Some(i) = self.pick(device) else { return };
                self.coverage.failures += 1;
                self.people[i].failing = true;
                self.people[i].replica.disk.fails_after(after, on);
                let id = self.record(i, u64::from(after) % 6);
                self.write(i, vec![set("t", id, "f0", Kind::Latest, b"", Some(b"d"))]);
                // the app does not know, and syncs on
                self.sync(i, after as usize % 2);
                self.reopen(i, None);
            }
            Step::Lie { box_, pick } => self.lie(box_ as usize % 2, pick),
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
            Step::PageFlip { box_, pick } => {
                let Some((_, _, pages)) = &mut self.boxes[box_ as usize % 2].settled else { return };
                let at = (pick % pages.len().max(1) as u64) as usize;
                if let Some(v) = pages.values_mut().nth(at).filter(|v| !v.is_empty()) {
                    let i = (pick >> 8) as usize % v.len();
                    v[i] ^= 1 << (pick % 8);
                }
            }
        }
    }

    /// Faults stop and every device syncs until nothing more moves; then all
    /// must show what the model says
    pub fn check(&mut self) -> Result<(), String> {
        self.failure.take().map_or(Ok(()), Err)?;
        // altered bytes are replaced by the devices' own copies
        for b in &mut self.boxes {
            b.batches.retain(|(log, n), v| SimSeal.open(log, *n, v).is_some());
            if b.settled.as_ref().is_some_and(|(_, _, pages)| pages.iter().any(|(name, page)| hash(page) != *name)) {
                b.settled = None;
            }
        }
        for _ in 0..4 {
            self.all_sync();
        }
        let writes = |w: &World, i: usize| w.access.upto(&w.people[i].replica.log) == u64::MAX;
        let mut want = model::expected(&self.written, &self.access);
        let writers: Vec<usize> = (0..self.people.len()).filter(|i| writes(self, *i)).collect();
        if let (true, Some(first)) = (!self.lies.is_empty(), writers.first()) {
            // which lies count is the devices' to say, and all say the same:
            // `look` has checked what each makes of them, and that what it
            // confirmed itself counts
            want = model::of(self.people[*first].replica.cells());
        }
        let first = writers.first().map(|i| model::of(self.people[*i].replica.cells()));
        for &i in &writers {
            self.look(i, "at the end");
            let got = model::of(self.people[i].replica.cells());
            if let Some(first) = first.as_ref().filter(|f| **f != got) {
                self.fail(format!("device {i} and another at the end: {}", differs(&got, first)));
            }
            if !self.as_should(i, &got, &want) {
                self.fail(format!("device {i} at the end: {}", differs(&got, &want)));
            }
        }
        self.failure.take().map_or(Ok(()), Err)?;
        self.cleans_up(&writers)
    }

    fn all_sync(&mut self) {
        for i in 0..self.people.len() {
            self.sync(i, 0);
            self.sync(i, 1);
        }
    }

    /// Whatever went before, all there is can still settle
    fn cleans_up(&mut self, writers: &[usize]) -> Result<(), String> {
        let Some(&first) = writers.first().filter(|_| self.liar.is_none()) else { return Ok(()) };
        let covered: Vec<(LogId, u64)> = self.people[first].replica.applied().iter().map(|(l, h)| (*l, h.count)).collect();
        for _ in 0..3 {
            self.checkpoint(first, 0);
            self.all_sync();
            self.all_sync();
        }
        for &i in writers {
            self.look(i, "cleaned up");
            let settled = self.people[i].replica.settled().map(|c| c.frontier.clone()).unwrap_or_default();
            if covered.iter().any(|(log, n)| settled.get(log).map_or(0, |h| h.count) < *n) {
                self.fail(format!("device {i}: what there was does not settle: {:?} of {covered:?}, upto {:?}", settled.iter().map(|(l, h)| (l[0], h.count)).collect::<Vec<_>>(), covered.iter().map(|c| self.access.upto(&c.0)).collect::<Vec<_>>()));
            }
        }
        self.failure.take().map_or(Ok(()), Err)
    }
}

/// This device's own count of a record's plays
fn total(r: &Device, record: [u8; 16]) -> u64 {
    r.cells().record("t", &record).iter().find(|(k, _)| k.kind == Kind::Counter && k.member == r.log).and_then(|(_, v)| v.last().map(|v| v.bytes.clone())).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes)
}

/// The first cell two views tell differently
fn differs(got: &model::View, want: &model::View) -> String {
    let cell = want.keys().chain(got.keys()).find(|k| want.get(*k) != got.get(*k));
    format!("differs at {cell:?}: has {:?}, should have {:?}", cell.and_then(|c| got.get(c)), cell.and_then(|c| want.get(c)))
}

pub struct Outcome {
    pub failure: Option<String>,
    pub coverage: Coverage,
}

pub fn run(script: &Script, cfg: &Config) -> Outcome {
    let mut w = World::new(cfg.devices);
    w.known = cfg.known;
    for s in &script.steps {
        w.step(s);
        w.unbroken();
        if w.failure.is_some() {
            break;
        }
    }
    let failure = w.check().err();
    Outcome { failure, coverage: w.coverage }
}
