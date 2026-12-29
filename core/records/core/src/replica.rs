//! One device's copy of a store: the batches it holds above its last settled
//! checkpoint, the cells they fold into, and its own log.
use commonty_records_rules::{self as rules, Cut, Need, Vote, Word};
use crate::batch::{Batch, Kind, Op, OpRef, MOST_BATCH, MOST_MEMBER, MOST_NAME};
use crate::checkpoint::{self, PageStore};
use crate::checkpoint::{count, Checkpoint, Frontier, Head};
use crate::codec::{Reader, Writer};
use crate::disk::{entries, frame, salvage, Disk};
use crate::state::{Cells, Key, DELETED};
use crate::{hash, Access, Hash, ListKeys, LogId, Seal};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

/// a batch of more changes than this is not kept decoded
const SHED_OVER: usize = 16;
const E_BATCH: u8 = 1;
/// Changed cells held in memory before they are put into pages
const FLUSH_AT: usize = 32 << 10;
/// Pages no longer in use that are not worth clearing out
const SPARE_PAGES: u64 = 8 << 20;
// about the most the batches joined into one may take, sealed
const GATHERED: usize = 1 << 20;
const E_BASE: u8 = 2;
const E_CANDIDATE: u8 = 3;
/// a batch written here, not one read back or another writer's
const E_OWN: u8 = 4;

/// Why a write was not made
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// this log is not admitted, or was removed
    NotAWriter,
    /// what this log's own is to be written again on top of has not come yet
    Behind,
    TooBig,
    /// own batches are missing from the journal (a box holds more than we do)
    Forked,
    /// the journal could not be written: the write is not confirmed
    Disk,
}

struct Held {
    /// its changes were let go once applied; they are read from `sealed` again
    shed: bool,
    /// written by this copy of this device
    own: bool,
    hash: Hash,
    sealed: Vec<u8>,
    batch: Batch,
}

#[derive(Clone, Default)]
struct Fold {
    cells: Cells,
    applied: Frontier,
    /// what each log's last applied batch had seen
    seen: BTreeMap<LogId, Vec<(LogId, u64)>>,
    /// checkpoint id to the logs that agreed, each with its agreeing batch
    acks: BTreeMap<Hash, BTreeMap<LogId, u64>>,
}

/// The settled checkpoint everything held stands on
#[derive(Clone, Default)]
struct Base {
    checkpoint: Checkpoint,
    id: Option<Hash>,
    /// who agreed to it: each writer's batch saying so, kept as it was sealed
    /// so that a device new to the store can check them
    acks: BTreeMap<LogId, Agreed>,
}

#[derive(Clone, Default)]
struct Agreed {
    n: u64,
    sealed: Vec<u8>,
}

pub struct Replica<D: Disk, S: Seal> {
    /// see [`Replica::raise`]
    after: u64,
    pub log: LogId,
    pub disk: D,
    pages: Arc<dyn PageStore>,
    /// a page failed to read: nothing more is confirmed until reopened
    failed: Arc<AtomicBool>,
    /// changes held past this many are put into pages of this device's own
    pub flush_at: usize,
    /// pages out of use are cleared once they are this much more than twice those in use
    pub spare_pages: u64,
    /// how many bytes of pages were in use when last counted
    live: u64,
    seal: S,
    access: Access,
    base: Base,
    /// by log and number; more than one variant is a fork
    held: BTreeMap<(LogId, u64), Vec<Held>>,
    /// the first number under which each log holds more than one
    forks: BTreeMap<LogId, u64>,
    fold: Fold,
    /// a checkpoint being agreed, and the one this device will agree to next
    candidate: Option<(Hash, Checkpoint)>,
    ack: Option<Hash>,
    /// a journal write failed: nothing more is confirmed until reopened
    broken: bool,
    /// see [`Replica::keep_own`]
    keeps_own: bool,
    /// something was appended and not yet synced
    loose: bool,
    /// see [`Replica::still_here`]
    still: BTreeSet<LogId>,
    /// see [`Replica::writes_on`]
    on: BTreeSet<LogId>,
    /// see [`Replica::find_lacking`]
    lacking: BTreeMap<LogId, u64>,
    /// see [`Replica::shut_out`]
    shut: BTreeMap<LogId, u64>,
    /// records that a new base changed, though no batch came: it forgot their
    /// deletion, or fields under it, and something written since still holds them
    again: BTreeSet<(String, crate::RecordId)>,
    /// what a checkpoint settled here counted and was let go of since the start,
    /// each by the hash of its sealed bytes
    let_go: BTreeSet<(LogId, u64, Hash)>,
}

impl<D: Disk, S: Seal> Replica<D, S> {
    /// Opens what the journal holds; a torn tail is cut off. An unreadable
    /// journal is an error, never an empty store.
    pub fn open(log: LogId, disk: D, seal: S, access: Access) -> std::io::Result<Self> {
        let pages = disk.pages();
        let mut r = Replica { after: 0, log, disk, pages, failed: Arc::default(), flush_at: FLUSH_AT, spare_pages: SPARE_PAGES, live: 0, seal, access, base: Base::default(), held: BTreeMap::new(), forks: BTreeMap::new(), fold: Fold::default(), candidate: None, ack: None, broken: false, keeps_own: false, loose: true, still: BTreeSet::new(), on: BTreeSet::new(), lacking: BTreeMap::new(), shut: BTreeMap::new(), again: BTreeSet::new(), let_go: BTreeSet::new() };
        let journal = r.disk.read()?;
        let read = entries(&journal);
        // anything that does not open is said, never passed over: it may be
        // the only copy of a confirmed write
        let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_string());
        if read.damaged {
            return Err(bad("the journal is damaged"));
        }
        for (kind, body) in read.found {
            match kind {
                E_BATCH | E_OWN => {
                    let mut b = Reader(body);
                    let (Some(log), Some(n)) = (b.array(), b.varint()) else { return Err(bad("a journal entry is not a batch")) };
                    let under = n < count(&r.base.checkpoint.frontier, &log);
                    let held = r.held.get(&(log, n)).is_some_and(|v| v.iter().any(|h| h.sealed == b.0));
                    if !r.hold(log, n, b.0, kind == E_OWN) && !under && !held {
                        return Err(bad("a batch in the journal does not open: a key is missing, or it is damaged"));
                    }
                }
                E_BASE => {
                    // what the batches stand on: without it, nothing is shown as if whole
                    let base = r.seal.open_local(body).as_deref().and_then(read_base);
                    let keys = r.seal.list_keys();
                    r.base = base.filter(|b| b.checkpoint.cells(&keys, &r.pages).is_some()).ok_or_else(|| bad("the journal's checkpoint does not open"))?;
                }
                E_CANDIDATE => {
                    let keys = r.seal.list_keys();
                    let kept = r.seal.open_local(body).as_deref().and_then(Checkpoint::decode_manifest).filter(|c| c.cells(&keys, &r.pages).is_some());
                    r.candidate = kept.map(|c| (c.id(), c));
                }
                _ => return Err(bad("the journal holds what a newer version wrote")),
            }
        }
        // where the torn end cannot be cut off now, nothing is written behind
        // it: what is there can be read all the same
        if read.good < journal.len() && r.disk.replace(&journal[..read.good]).is_err() {
            r.broken = true;
        }
        r.refold();
        Ok(r)
    }

    /// Goes on taking and showing this log's own writes though the list has
    /// cut it: for a device about to make them again under a new log, so that
    /// it can write until it does. Nothing that agrees with others is changed
    pub fn keep_own(&mut self, keep: bool) {
        if std::mem::replace(&mut self.keeps_own, keep) != keep && self.access.cut(&self.log).is_some() {
            self.refold();
        }
    }

    /// Whether what this log wrote past its end is shown here
    pub fn shows_own(&self) -> bool {
        self.keeps_own && self.access.cut(&self.log).is_some()
    }

    /// Whether the journal failed to take something: reopen before writing
    pub fn broken(&self) -> bool {
        self.broken || self.failed.load(Ordering::Relaxed)
    }

    /// Nothing more is written, what is held can be read: the disk may lack
    /// some of it and cannot be given it now
    pub fn read_only(&mut self) {
        self.broken = true;
    }

    /// All held here is on the disk when this returns; an error where any of
    /// it may not be
    pub fn keep(&mut self) -> Result<(), Refused> {
        if self.broken() || (self.loose && (self.pages.sync().is_err() || self.disk.sync().is_err())) {
            self.broken = true;
            return Err(Refused::Disk);
        }
        self.loose = false;
        Ok(())
    }

    fn append(&mut self, entry: &[u8]) {
        self.loose = true;
        if !self.broken && self.disk.append(entry).is_err() {
            self.broken = true;
        }
    }

    /// A new device's start, or one left behind: a settled checkpoint taken
    /// from the store, as [`Replica::settled_head`] gives it, and each page by
    /// its hash from `page`. A page this device already holds is not asked for.
    pub fn start_from_head(&mut self, head: &[u8], mut page: impl FnMut(&Hash) -> Option<Vec<u8>>) -> bool {
        let Some((acks, manifest)) = read_acks(head) else { return false };
        let Some(checkpoint) = Checkpoint::decode_manifest(manifest) else { return false };
        let id = hash(manifest);
        let base = Base { id: Some(id), checkpoint, acks };
        // checked first: nothing is fetched for one that would not be taken
        if !self.would_take(head) {
            return false;
        }
        if !base.checkpoint.root.is_empty() && !checkpoint::gather(&base.checkpoint.root, &self.seal.list_keys(), &*self.pages, Some(&mut page)) {
            return false;
        }
        if !self.sound(head) {
            return false;
        }
        self.adopt(base);
        true
    }

    /// Whether every value in a settled checkpoint is one its writer could have
    /// written under it: of a batch it counts, and a count only its own. Where
    /// all who could write agreed, one of them honest, they are. One vouched for
    /// is one device's word, and all who agreed may be its own. True where its
    /// pages are not all here: that is not known yet
    pub fn sound(&self, head: &[u8]) -> bool {
        let Some((acks, manifest)) = read_acks(head) else { return false };
        let Some(checkpoint) = Checkpoint::decode_manifest(manifest) else { return false };
        let base = Base { id: Some(hash(manifest)), checkpoint, acks };
        if self.agreed(&base) {
            return true;
        }
        let Some(cells) = base.checkpoint.cells(&self.seal.list_keys(), &self.pages) else { return true };
        let mut sound = true;
        cells.each(|key, values| {
            sound &= values.iter().all(|v| {
                let by = base.checkpoint.frontier.get(&v.at.log);
                by.is_some_and(|h| v.at.n < h.count && v.num <= h.num) && (key.kind != Kind::Counter || key.member.starts_with(&v.at.log))
            });
        });
        sound
    }

    /// Whether what comes next of `log` cannot be read yet, though it may come:
    /// it is not here, or something its writer had seen is not. Not so for a
    /// batch that can never count, nor for two under one number
    pub fn lacks(&self, log: &LogId) -> bool {
        let applied = self.fold.applied.get(log).copied().unwrap_or_default();
        match self.held.get(&(*log, applied.count)).map(Vec::as_slice) {
            None => self.held.range((*log, applied.count)..=(*log, u64::MAX)).next().is_some(),
            Some([next]) => next.batch.prev == applied.last && next.batch.seen.iter().any(|(of, c)| count(&self.fold.applied, of) < (*c).min(self.upto(of))),
            Some(_) => false,
        }
    }

    /// Whether [`Replica::start_from_head`] would take `head`, its pages aside
    pub fn would_take(&self, head: &[u8]) -> bool {
        let Some((acks, manifest)) = read_acks(head) else { return false };
        let Some(checkpoint) = Checkpoint::decode_manifest(manifest) else { return false };
        let id = hash(manifest);
        let base = Base { id: Some(id), checkpoint, acks };
        base.id != self.base.id && base.checkpoint.id() == id && self.ahead_of_base(&base.checkpoint.frontier) && (self.agreed(&base) || self.vouched(&base))
    }

    /// What [`checkpoint::gather`] and [`checkpoint::page_names`] read the
    /// list of a [`Replica::settled_head`] with, for one who must not hold this
    /// while its pages are fetched
    pub fn list_under(&self, head: &[u8]) -> Option<(Vec<u8>, ListKeys, Arc<dyn PageStore>)> {
        let checkpoint = Checkpoint::decode_manifest(read_acks(head)?.1)?;
        (!checkpoint.root.is_empty()).then(|| (checkpoint.root, self.seal.list_keys(), self.pages.clone()))
    }

    /// Whether a checkpoint counts more of a log than the list does. It settled
    /// among devices that had not heard of that log's end: of two side by side,
    /// all go on from the other
    fn past_an_end(&self, cp: &Checkpoint) -> bool {
        cp.frontier.iter().any(|(log, h)| h.count > self.access.cut(log).map_or(u64::MAX, |cut| cut.0))
    }

    /// The same of what is settled here
    pub fn settled_past_an_end(&self) -> bool {
        self.base.id.is_some() && self.past_an_end(&self.base.checkpoint)
    }

    /// The same of a [`Replica::settled_head`]
    pub fn contradicts(&self, head: &[u8]) -> bool {
        read_acks(head).and_then(|(_, manifest)| Checkpoint::decode_manifest(manifest)).is_some_and(|cp| self.past_an_end(&cp))
    }

    /// Whether what is settled here counts more of a log than the list does, and
    /// such a checkpoint does not and is no later or earlier one of it: all go on
    /// from that one, and this log only by beginning anew
    pub fn stands_beside(&self, head: &[u8]) -> bool {
        let Some((acks, manifest)) = read_acks(head) else { return false };
        let Some(checkpoint) = Checkpoint::decode_manifest(manifest) else { return false };
        let ours = &self.base.checkpoint;
        // one that this grew from counts no more, and knew of no later list
        let earlier = checkpoint.access <= ours.access && checkpoint.frontier.iter().all(|(log, h)| count(&ours.frontier, log) >= h.count);
        let base = Base { id: Some(hash(manifest)), checkpoint, acks };
        self.settled_past_an_end() && !self.past_an_end(&base.checkpoint) && !self.ahead_of_base(&base.checkpoint.frontier) && !earlier && (self.agreed(&base) || self.vouched(&base))
    }

    /// The version of the list such a checkpoint settled under
    pub fn made_under(&self, head: &[u8]) -> u64 {
        read_acks(head).and_then(|(_, manifest)| Checkpoint::decode_manifest(manifest)).map_or(0, |cp| cp.access)
    }

    /// How much of `log` the writers among `by` had seen when they wrote what is
    /// held here
    pub fn seen_by(&self, log: &LogId, by: impl Fn(&LogId) -> bool) -> u64 {
        self.held.iter().filter(|((of, _), _)| of != log && by(of)).flat_map(|(_, v)| v).map(|h| h.batch.saw(log)).max().unwrap_or(0)
    }

    /// How many batches of `log` such a checkpoint counts
    pub fn counts_under(&self, head: &[u8], log: &LogId) -> u64 {
        read_acks(head).and_then(|(_, manifest)| Checkpoint::decode_manifest(manifest)).map_or(0, |cp| count(&cp.frontier, log))
    }

    /// The batches of `log` that such a checkpoint counts and that do not count
    /// here so far. None where not all of them are held
    pub fn counted_only_under(&self, head: &[u8], log: &LogId) -> Option<Vec<(u64, Vec<u8>)>> {
        let checkpoint = Checkpoint::decode_manifest(read_acks(head)?.1)?;
        let from = self.fold.applied.get(log).copied().unwrap_or_default();
        let mut at = checkpoint.frontier.get(log).copied().unwrap_or_default();
        let mut out = Vec::new();
        while at.count > from.count {
            let n = at.count - 1;
            let h = self.held.get(&(*log, n))?.iter().find(|h| h.hash == at.last)?;
            out.push((n, h.sealed.clone()));
            at = Head { count: n, last: h.batch.prev, num: 0 };
        }
        (at.count < from.count || at.last == from.last).then_some(out)
    }

    /// Whether what a box holds as a settled checkpoint reads as one, that of an
    /// empty store too
    pub fn is_checkpoint(&self, head: &[u8]) -> bool {
        read_acks(head).is_some_and(|(_, manifest)| Checkpoint::decode_manifest(manifest).is_some())
    }

    /// The names of the pages of a checkpoint held here
    pub fn page_names(&self, checkpoint: &Checkpoint) -> Option<BTreeSet<Hash>> {
        checkpoint::page_names(&checkpoint.root, &self.seal.list_keys(), &*self.pages, None)
    }

    /// One of them
    pub fn page(&self, name: &Hash) -> Option<Vec<u8>> {
        self.pages.get(name).ok().flatten().filter(|p| hash(p) == *name)
    }

    /// Lets go of pages nothing stands on any more, once they are as much as
    /// those in use. Only for the one replica that writes here
    pub fn compact(&mut self) {
        if self.broken() || self.pages.len() <= 2 * self.live + self.spare_pages {
            return;
        }
        let keys = self.seal.list_keys();
        let mut keep = BTreeSet::new();
        let checkpoints = [Some(&self.base.checkpoint), self.candidate.as_ref().map(|c| &c.1)];
        let roots = checkpoints.into_iter().flatten().map(|c| c.root.clone()).chain(self.fold.cells.root());
        for root in roots {
            // what cannot be named is not thrown away
            let Some(names) = checkpoint::page_names(&root, &keys, &*self.pages, None) else { return };
            keep.extend(names);
        }
        // a sync that failed may have lost pages that are named later as if they
        // were on the disk
        if self.pages.sync().is_err() || self.pages.retain(&|name| keep.contains(name)).is_err() {
            self.broken = true;
            return;
        }
        self.live = self.pages.len();
    }

    fn adopt(&mut self, base: Base) {
        let marked = self.fold.cells.marked();
        self.base = base;
        self.candidate = None;
        self.ack = None;
        self.rewrite_journal();
        self.refold();
        self.note_again(marked);
    }

    /// Whether a box's settled checkpoint counted other batches of this
    /// device's own log than the ones held: the first `sent` of them are known
    /// to be on a box, the rest were never sent. How many it counted, if so
    pub fn own_differs(&self, head: &[u8], sent: u64) -> Option<u64> {
        let cp = read_acks(head).and_then(|(_, manifest)| Checkpoint::decode_manifest(manifest))?;
        cp.frontier.get(&self.log).filter(|h| self.own_ends_otherwise(h.count, &h.last, sent)).map(|h| h.count)
    }

    /// Whether a log closed at `count` batches, the last of them `last`, ends
    /// with what was written here, and so all before that is this one's too: each
    /// names the one before
    pub fn own_ends_at(&self, count: u64, last: &Hash) -> bool {
        let end = count.checked_sub(1).and_then(|n| self.held.get(&(self.log, n)));
        end.is_some_and(|v| v.iter().any(|h| h.own && h.hash == *last))
    }

    /// The same, of anything that says how many batches of this log count and
    /// what the last of them is: the link that closed it does
    pub fn own_ends_otherwise(&self, count: u64, last: &Hash, sent: u64) -> bool {
        let Some(at) = count.checked_sub(1) else { return false };
        match self.held.get(&(self.log, at)) {
            Some(mine) => mine.iter().all(|h| h.hash != *last),
            // it counts past the end of what is here, over numbers not yet sent
            None => sent < count && self.held.range((self.log, sent)..(self.log, count)).next().is_some(),
        }
    }

    /// Whether this log's batch `n` from a box can be one written after those
    /// here: it names the one before it. True where that one is not here, or
    /// where it cannot be read
    pub fn goes_on(&self, n: u64, sealed: &[u8]) -> bool {
        let Some(before) = n.checked_sub(1) else { return true };
        let Some(batch) = self.seal.open(&self.log, n, sealed).as_deref().and_then(Batch::decode) else { return true };
        let settled = self.base.checkpoint.frontier.get(&self.log).filter(|h| h.count == n);
        match (self.held.get(&(self.log, before)), settled) {
            (Some(held), _) => held.iter().any(|h| h.hash == batch.prev),
            (None, Some(h)) => h.last == batch.prev,
            (None, None) => true,
        }
    }

    /// What this log had added to a counter before its batch `before`, and with
    /// the first `skip` changes of that
    fn own_total(&self, op: &Op, before: u64, skip: usize) -> u64 {
        let same = |o: &&Op| o.kind == Kind::Counter && o.table == op.table && o.record == op.record && o.field == op.field && o.member == op.member;
        let held = self.held.range((self.log, 0)..(self.log, before)).rev().find_map(|((_, n), v)| self.ops(&self.log, *n, v.iter().find(|h| h.own).or(v.first())?).iter().rev().find(|o| same(o))?.value.clone());
        let folded = || {
            let key = Key { table: op.table.as_str().into(), record: op.record, field: op.field.as_str().into(), member: op.member.clone(), kind: op.kind };
            checkpoint::cells_of(&self.base.checkpoint.root, &self.seal.list_keys(), &self.pages, &self.failed).get(&key)?.last().map(|v| v.bytes.clone())
        };
        let part = || self.own_ops(before)?.iter().take(skip).rev().find(|o| same(o))?.value.clone();
        part().or(held).or_else(folded).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes)
    }

    /// Every change held of `log`, whoever wrote it, and none where a settled
    /// checkpoint covers some of it: those are no longer told apart
    pub fn held_of(&self, log: &LogId) -> Option<Vec<Op>> {
        let settled = count(&self.base.checkpoint.frontier, log) > 0;
        (!settled).then(|| self.held.range((*log, 0)..=(*log, u64::MAX)).flat_map(|((_, n), v)| v.iter().map(move |h| (*n, h))).flat_map(|(n, h)| self.ops(log, n, h).into_owned()).collect())
    }

    /// The changes of this log's own batches from `from` on, as they were written
    pub fn own_from(&self, from: u64) -> Vec<Op> {
        self.held.range((self.log, from)..=(self.log, u64::MAX)).filter_map(|((_, n), v)| Some(self.ops(&self.log, *n, v.iter().find(|h| h.own)?).into_owned())).flatten().collect()
    }

    fn own_ops(&self, n: u64) -> Option<std::borrow::Cow<'_, [Op]>> {
        let held = self.held.get(&(self.log, n))?.iter().find(|h| h.own)?;
        Some(self.ops(&self.log, n, held))
    }

    /// What this device settled under an earlier log of its own, when it joins
    /// again: it agreed to that checkpoint and may be the only one left that
    /// holds what is under it
    pub fn take_over(&mut self, own: &Self) {
        // its pages brought over, where they are not kept in one place
        let mut theirs = |name: &Hash| own.page(name);
        let root = &own.base.checkpoint.root;
        if own.base.id.is_some() && self.ahead_of_base(&own.base.checkpoint.frontier) && (root.is_empty() || checkpoint::gather(root, &self.seal.list_keys(), &*self.pages, Some(&mut theirs))) {
            let marked = self.fold.cells.marked();
            self.base = own.base.clone();
            self.rewrite_journal();
            self.refold();
            self.note_again(marked);
        }
    }

    /// Whether every writer that had to agree to `base` did, by its own batch.
    /// So no one writer can hand a newcomer a state of its own making.
    fn agreed(&self, base: &Base) -> bool {
        let version = base.checkpoint.access;
        let was_writer = |log: &LogId| self.access.since(log).is_some_and(|since| since <= version);
        // a writer removed since may have agreed past where it was cut
        let said = |log: &LogId| self.said(base, log);
        self.access.open().filter(|log| was_writer(log)).all(said) && base.acks.keys().any(|log| was_writer(log) && said(log))
    }

    /// Whether `log`'s own signed agreement to `base` comes with it
    fn said(&self, base: &Base, log: &LogId) -> bool {
        base.acks.get(log).is_some_and(|a| self.seal.open(log, a.n, &a.sealed).as_deref().and_then(Batch::decode).is_some_and(|b| b.log == *log && b.n == a.n && b.ack == base.id && self.saw_under(&b, &base.checkpoint)))
    }

    /// The same for one that settled under a list the first box lost: a listed
    /// device says who could write then, and each of those agreed by its own
    /// hand. That it leaves nobody out is its word alone (records-safety.md, G2)
    fn vouched(&self, base: &Base) -> bool {
        let Some(then) = base.id.and_then(|id| self.access.vouched(&id)) else { return false };
        let logs: BTreeSet<&LogId> = then.iter().chain(self.access.open()).collect();
        let words: Vec<Word> = logs
            .into_iter()
            .map(|log| {
                let named = then.contains(log);
                // what it says is forgotten of a writer it decides over as much
                // as what it says it holds
                let forgotten = base.checkpoint.floor.get(log).copied().unwrap_or(0);
                Word { then: named, now: self.access.upto(log) == u64::MAX || named && self.still.contains(log), agreed: named && self.said(base, log), covered: count(&base.checkpoint.frontier, log).max(forgotten) }
            })
            .collect();
        // nor may it hide what a writer since removed wrote and this device
        // shows: that one is not here to make it again. One that writes on under
        // another log is, and must, or this device stays apart from the others
        // for good
        let hides = |log: &LogId| {
            let covered = count(&base.checkpoint.frontier, log);
            let floor = base.checkpoint.floor.iter().map(|(log, c)| (*log, *c));
            count(&self.fold.applied, log) > covered && self.chosen(log, covered).is_none_or(|h| !self.saw_all(&h.batch, floor))
        };
        // no number in it is past what all it counts allows a batch: nobody
        // could write above it
        let counted = base.checkpoint.frontier.values().fold(0, |sum: u64, h| sum.saturating_add(h.count));
        let most = rules::most_num(counted.saturating_sub(1), &[], self.closed());
        let numbered = base.checkpoint.frontier.values().all(|h| h.num <= most);
        numbered && rules::vouched(&words) && !self.access.removed().any(|(log, _)| !self.on.contains(log) && hides(log))
    }

    /// The settled checkpoint and the agreements to it, to keep on the boxes
    /// beside its pages
    pub fn settled_head(&self) -> Option<Vec<u8>> {
        self.base.id.map(|_| {
            let mut w = write_acks(&self.base);
            w.raw(&self.base.checkpoint.manifest());
            w.0
        })
    }

    pub fn access(&self) -> &Access {
        &self.access
    }

    /// The closed logs whose device may write still, under another log: its
    /// word in the old one is as good as ever
    pub fn still_here(&mut self, logs: BTreeSet<LogId>) {
        self.still = logs;
    }

    /// Those of them whose device has come back since and writes on under a log
    /// that is open: what a checkpoint leaves out of theirs it makes again. One
    /// that was silent for long may never
    pub fn writes_on(&mut self, logs: BTreeSet<LogId>) {
        self.on = logs;
    }

    pub fn set_access(&mut self, access: Access) {
        if access.version > self.access.version {
            self.access = access;
            self.candidate = None;
            self.ack = None;
            self.refold();
        }
    }

    /// The same where the list was told over again from an earlier change of
    /// it, so that it may be no longer than the one here
    pub fn replace_access(&mut self, access: Access) {
        self.access = access;
        self.candidate = None;
        self.ack = None;
        self.refold();
    }

    pub fn cells(&self) -> &Cells {
        &self.fold.cells
    }

    pub fn applied(&self) -> &Frontier {
        &self.fold.applied
    }

    /// The records written by the batches applied since `before` (the applied
    /// count of each log then). None when that cannot say what changed: a
    /// batch of them is under a checkpoint now. `base`: what was settled then
    /// ([`Replica::settled_id`])
    pub fn changed_since(&self, before: &Frontier, base: Option<Hash>) -> Option<std::collections::BTreeSet<(String, crate::RecordId)>> {
        let then = base;
        let mut out = self.again.clone();
        let logs: BTreeSet<&LogId> = self.fold.applied.keys().chain(before.keys()).collect();
        for log in logs {
            let head = self.fold.applied.get(log).copied().unwrap_or_default();
            let base = self.base.checkpoint.frontier.get(log).copied().unwrap_or_default();
            let was = before.get(log).copied().unwrap_or_default();
            // whether what was applied then still stands: batches may have been
            // joined or written again under the same numbers since, or a fork
            // found among them
            let stands = match was.count {
                0 => true,
                n if n > head.count => false,
                n if n == base.count => was.last == base.last,
                n if !self.held.contains_key(&(*log, n - 1)) => true,
                // of two under a number, the one that counts may be the other now
                n => self.chosen(log, n - 1).is_some_and(|h| h.hash == was.last),
            };
            if !stands {
                // under another checkpoint, what was changed may be under it
                if was.count <= base.count || self.base.id != then {
                    return None;
                }
                // all it holds: what stood there is among it
                for ((_, n), variants) in self.held.range((*log, 0)..=(*log, u64::MAX)) {
                    for h in variants {
                        out.extend(self.ops(log, *n, h).iter().map(|o| (o.table.clone(), o.record)));
                    }
                }
                continue;
            }
            for n in was.count..head.count {
                // a fork holds several under one number: all they touch
                for h in self.held.get(&(*log, n))? {
                    out.extend(self.ops(log, n, h).iter().map(|o| (o.table.clone(), o.record)));
                }
            }
        }
        Some(out)
    }

    /// Holds a batch of this log's own again that its journal lost, for one that
    /// reads a log only to make its changes again: nothing goes to the disk
    pub fn take_back(&mut self, n: u64, sealed: &[u8]) {
        if self.hold(self.log, n, sealed, true) {
            self.refold();
        }
    }

    /// What others of the folders `log` was written in put under numbers where,
    /// now that it is closed, another batch counts: each line of them by itself,
    /// in order
    pub fn passed_over(&self, log: &LogId) -> Vec<Vec<(u64, Vec<u8>)>> {
        let Some((end, _)) = self.access.cut(log) else { return Vec::new() };
        let under = || self.held.range((*log, 0)..(*log, end)).filter(|(_, v)| v.len() > 1);
        let lost: BTreeMap<Hash, (u64, &Held)> = under().filter_map(|((_, n), v)| Some((*n, v, self.chosen(log, *n)?.hash))).flat_map(|(n, v, counts)| v.iter().filter(move |h| h.hash != counts).map(move |h| (h.hash, (n, h)))).collect();
        let followed: BTreeSet<Hash> = lost.values().map(|(_, h)| h.batch.prev).collect();
        let last = lost.keys().filter(|hash| !followed.contains(*hash));
        last.map(|hash| {
            let mut line: Vec<(u64, Vec<u8>)> = std::iter::successors(lost.get(hash), |(_, h)| lost.get(&h.batch.prev)).map(|(n, h)| (*n, h.sealed.clone())).collect();
            line.reverse();
            line
        })
        .collect()
    }

    /// The batches held of a closed log: before its end those that count, not
    /// what another self of its writer has under the same numbers
    pub fn closed_batches(&self, log: &LogId) -> Vec<(u64, Vec<u8>)> {
        let (end, mut last) = self.access.cut(log).unwrap_or_default();
        let mut out: Vec<(u64, Vec<u8>)> = Vec::new();
        for ((_, n), v) in self.held.range((*log, 0)..=(*log, u64::MAX)).rev() {
            let counts = v.iter().find(|h| *n < end && h.hash == last);
            if let Some(h) = counts {
                last = h.batch.prev;
            }
            out.extend(v.iter().filter(|h| counts.is_none_or(|c| c.hash == h.hash)).map(|h| (*n, h.sealed.clone())));
        }
        out.reverse();
        out
    }

    /// What was let go of `log` under a checkpoint that counts it, since the
    /// start: by number and the hash of its sealed bytes
    pub fn let_go(&self, log: &LogId) -> impl Iterator<Item = (u64, &Hash)> {
        self.let_go.range((*log, 0, [0; 32])..=(*log, u64::MAX, [255; 32])).map(|(_, n, h)| (*n, h))
    }

    /// Lets go of this log's batches from `n` on, for one that reads a log
    /// only to make its changes again
    pub fn drop_own_from(&mut self, n: u64) {
        let log = self.log;
        self.held.retain(|(l, at), _| *l != log || *at < n);
        self.find_forks();
        self.refold();
    }

    /// The logs whose writers agreed to the settled checkpoint
    pub fn agreed_by(&self) -> impl Iterator<Item = &LogId> {
        self.base.acks.keys()
    }

    /// The settled checkpoint held, if any
    pub fn settled(&self) -> Option<&Checkpoint> {
        self.base.id.map(|_| &self.base.checkpoint)
    }

    pub fn settled_id(&self) -> Option<Hash> {
        self.base.id
    }

    /// The batches held above the settled checkpoint, for sending on
    pub fn batches(&self) -> impl Iterator<Item = (LogId, u64, &[u8])> {
        self.held.iter().flat_map(|((log, n), v)| v.iter().map(move |h| (*log, *n, h.sealed.as_slice())))
    }

    /// How many of this log's first batches came from a box: an earlier self of
    /// this folder had sent them
    pub fn came_back(&self) -> u64 {
        let settled = count(&self.base.checkpoint.frontier, &self.log);
        (settled..).find(|n| self.held.get(&(self.log, *n)).is_none_or(|v| v.iter().all(|h| h.own))).unwrap_or(settled)
    }

    /// Whether what counts at `(log, n)` is `sealed`
    pub fn counts_as(&self, log: &LogId, n: u64, sealed: &[u8]) -> bool {
        n < count(&self.fold.applied, log) && self.chosen(log, n).is_some_and(|h| h.sealed == sealed)
    }

    /// Whether `sealed`, held at `(log, n)`, was written here
    pub fn wrote(&self, log: &LogId, n: u64, sealed: &[u8]) -> bool {
        self.held.get(&(*log, n)).is_some_and(|v| v.iter().any(|h| h.own && h.sealed == sealed))
    }

    /// How much the journal's batches take
    pub fn held_bytes(&self) -> usize {
        self.held.values().flatten().map(|h| h.sealed.len()).sum()
    }

    fn hold(&mut self, log: LogId, n: u64, sealed: &[u8], own: bool) -> bool {
        if n < count(&self.base.checkpoint.frontier, &log) || sealed.len() > MOST_BATCH + 1024 {
            return false;
        }
        let Some(plain) = self.seal.open(&log, n, sealed) else { return false };
        let Some(batch) = Batch::decode(&plain) else { return false };
        if batch.log != log || batch.n != n {
            return false;
        }
        let hash = hash(&plain);
        let variants = self.held.entry((log, n)).or_default();
        if let Some(v) = variants.iter_mut().find(|v| v.hash == hash) {
            v.own |= own;
            return false;
        }
        variants.push(Held { shed: false, own, hash, sealed: sealed.to_vec(), batch });
        if variants.len() > 1 {
            let first = self.forks.entry(log).or_insert(n);
            *first = n.min(*first);
        }
        true
    }

    /// How many batches of `log` can count for now. A log that forked stops
    /// there until the list names one, and one that is shut out stops for good;
    /// what others wrote having seen past that waits for it no more than for a
    /// batch past a cut
    fn upto(&self, log: &LogId) -> u64 {
        let open = self.open_to(log);
        self.shut.get(log).filter(|_| *log != self.log).map_or(open, |n| open.min(*n))
    }

    /// The same, but for what is shut out
    fn open_to(&self, log: &LogId) -> u64 {
        let listed = self.access.upto(log);
        match self.forks.get(log) {
            Some(fork) if *log != self.log && self.access.cut(log).is_none() => listed.min(*fork),
            _ => listed,
        }
    }

    /// Whether the batch of `(log, n)` had not seen what is first to be seen:
    /// what its writer's joining and the floor ask of it
    fn is_shut(&self, log: &LogId, n: u64) -> bool {
        self.chosen(log, n).is_some_and(|held| self.misses_first(&held.batch))
    }

    fn misses_first(&self, b: &Batch) -> bool {
        let floor = self.base.checkpoint.floor.iter().map(|(log, c)| (*log, *c));
        let needs: Vec<Need> = floor.chain(self.access.start(&b.log).iter().copied()).filter(|(of, _)| *of != b.log).map(|(of, c)| Need { seen: b.saw(&of), need: c, upto: self.open_to(&of) }).collect();
        !rules::saw_all(&needs)
    }

    /// Whether this batch can never count, wherever its log ends: its writer had
    /// not seen what was first to be seen
    pub fn never_counts(&self, log: &LogId, n: u64, sealed: &[u8]) -> bool {
        self.seal.open(log, n, sealed).as_deref().and_then(Batch::decode).is_some_and(|b| b.log == *log && self.misses_first(&b))
    }

    fn note_shut(&mut self, log: &LogId, n: u64) {
        if self.is_shut(log, n) {
            let first = self.shut.entry(*log).or_insert(n);
            *first = n.min(*first);
        }
    }

    fn find_shut(&mut self) {
        let mut shut = BTreeMap::new();
        for (log, n) in self.held.keys() {
            if !shut.contains_key(log) && *n >= count(&self.base.checkpoint.frontier, log) && self.is_shut(log, *n) {
                shut.insert(*log, *n);
            }
        }
        self.shut = shut;
    }

    /// Finds the forks again, once held batches were let go
    fn find_forks(&mut self) {
        self.forks.clear();
        for ((log, n), variants) in &self.held {
            if variants.len() > 1 {
                self.forks.entry(*log).or_insert(*n);
            }
        }
    }

    fn entry(log: &LogId, n: u64, sealed: &[u8], own: bool) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(log);
        w.varint(n);
        w.raw(sealed);
        frame(if own { E_OWN } else { E_BATCH }, &w.0)
    }

    /// Takes a batch from elsewhere. Anything not a signed batch of that log
    /// and number is dropped.
    pub fn receive(&mut self, log: LogId, n: u64, sealed: &[u8]) -> bool {
        if !self.hold(log, n, sealed, false) {
            return false;
        }
        self.append(&Self::entry(&log, n, sealed, false));
        // a second batch under an applied number undoes it, and where
        // a log forked anything of it may say which one counts. One of its own
        // read back may stand on what is not here yet
        if n < count(&self.fold.applied, &log) || log == self.log || self.lacking.contains_key(&log) || self.forks.contains_key(&log) || self.undone(&log) {
            self.refold();
        } else {
            self.note_shut(&log, n);
            let mut fold = std::mem::take(&mut self.fold);
            self.advance(&mut fold, None);
            self.fold = fold;
            if self.held_up() {
                self.refold();
            }
        }
        self.settle();
        self.shed();
        true
    }

    /// Whether the last batch applied of a closed log is not the one that counts,
    /// now that more is here: alone under its number it stood for a while, and
    /// what came since goes on from another
    fn undone(&self, log: &LogId) -> bool {
        let Some(head) = self.fold.applied.get(log).filter(|_| self.access.cut(log).is_some()) else { return false };
        let at = head.count.checked_sub(1).filter(|at| self.held.contains_key(&(*log, *at)));
        at.is_some_and(|at| self.chosen(log, at).is_none_or(|h| h.hash != head.last))
    }

    /// Where a log is two from its next number on: the end of the longest run of
    /// batches held that goes on from what is applied of it, by count and last.
    /// None that `mine` says yes to is in it, nor one that can never count. None
    /// where the log is not two there
    pub fn branch(&self, log: &LogId, mine: impl Fn(u64, &[u8]) -> bool) -> Option<Head> {
        let from = self.fold.applied.get(log).copied().unwrap_or_default();
        if self.held.get(&(*log, from.count)).is_none_or(|v| v.len() < 2) {
            return None;
        }
        let mut ends = vec![from];
        let mut longest = None;
        while let Some(at) = ends.pop() {
            let next = self.held.get(&(*log, at.count)).into_iter().flatten().filter(|h| h.batch.prev == at.last && h.batch.num > at.num && !self.misses_first(&h.batch) && !mine(at.count, &h.sealed));
            ends.extend(next.map(|h| Head { count: at.count + 1, last: h.hash, num: h.batch.num }));
            if at.count > longest.map_or(from.count, |l: Head| l.count) {
                longest = Some(at);
            }
        }
        longest
    }

    /// A held batch's changes
    fn ops<'a>(&self, log: &LogId, n: u64, h: &'a Held) -> std::borrow::Cow<'a, [Op]> {
        use std::borrow::Cow;
        match h.shed {
            false => Cow::Borrowed(&h.batch.ops),
            // it opened when it was taken, under the same keys. Where it does
            // not, it is not taken for empty: nothing more is written
            true => Cow::Owned(self.seal.open(log, n, &h.sealed).as_deref().and_then(Batch::decode).map(|b| b.ops).unwrap_or_else(|| {
                self.failed.store(true, Ordering::Relaxed);
                Vec::new()
            })),
        }
    }

    /// Lets go of the decoded changes of large batches that have been applied:
    /// decoded, they are several times their sealed size
    fn shed(&mut self) {
        let applied = &self.fold.applied;
        for ((log, n), variants) in &mut self.held {
            if *n < count(applied, log) {
                for h in variants.iter_mut().filter(|h| !h.shed && h.batch.ops.len() > SHED_OVER) {
                    h.batch.ops = Vec::new();
                    h.shed = true;
                }
            }
        }
    }

    /// The batch of `(log, n)` that counts, if one does
    fn chosen(&self, log: &LogId, n: u64) -> Option<&Held> {
        if self.keeps_own && *log == self.log {
            return self.held.get(&(*log, n)).filter(|v| v.len() == 1).map(|v| &v[0]);
        }
        if n >= self.access.upto(log) {
            return None;
        }
        let variants = self.held.get(&(*log, n))?;
        let Some((cut, last)) = self.access.cut(log) else {
            return (variants.len() == 1).then(|| &variants[0]);
        };
        // the removal names the last batch: walk back from it
        let mut want = last;
        let mut at = cut;
        while at > n + 1 {
            let above = self.held.get(&(*log, at - 1)).and_then(|v| v.iter().find(|h| h.hash == want));
            match above {
                Some(h) => want = h.batch.prev,
                // folded already, or not here yet: a single variant stands
                None => return (variants.len() == 1).then(|| &variants[0]),
            }
            at -= 1;
        }
        variants.iter().find(|h| h.hash == want)
    }

    /// The highest number a batch may state: by how much history it has seen.
    /// An honest writer's number is one past one it saw, so it is always under
    /// this, whoever among those it saw stated a high one.
    fn most_num(&self, b: &Batch) -> u64 {
        let seen: Vec<Need> = b.seen.iter().map(|(log, c)| Need { seen: *c, need: 0, upto: self.upto(log) }).collect();
        rules::most_num(b.n, &seen, self.closed())
    }

    /// How many logs are at an end: removed, two under one name, or shut out
    fn closed(&self) -> u64 {
        let ended: BTreeSet<&LogId> = self.forks.keys().chain(self.shut.keys()).filter(|log| self.access.cut(log).is_none()).collect();
        (self.access.removed().count() + ended.len()) as u64
    }

    /// Whether `b`'s writer had seen all of `needs` that counts
    fn saw_all(&self, b: &Batch, needs: impl Iterator<Item = (LogId, u64)>) -> bool {
        let needs: Vec<Need> = needs.map(|(log, c)| Need { seen: b.saw(&log), need: c, upto: self.upto(&log) }).collect();
        rules::saw_all(&needs)
    }

    /// Whether the writer of an agreement had seen all it agrees to. One that
    /// had not is no agreement: what it wrote could not stand on what the
    /// checkpoint forgets
    fn saw_under(&self, b: &Batch, checkpoint: &Checkpoint) -> bool {
        self.saw_all(b, checkpoint.frontier.iter().map(|(log, h)| (*log, h.count)))
    }

    /// Whether a batch held waits for another that is not here: one its writer
    /// had seen, or one before it in its own log
    pub fn waits(&self) -> bool {
        let here = |log: &LogId, n: u64| n < count(&self.fold.applied, log) || self.held.contains_key(&(*log, n));
        // a log may since have been cut below what is applied of it
        let past = |log: LogId| self.held.range((log, count(&self.fold.applied, &log).min(self.upto(&log)))..(log, self.upto(&log)));
        self.access.open().chain(self.access.removed().map(|(log, _)| log)).any(|log| {
            past(*log).any(|((_, n), v)| {
                *n > 0 && !here(log, n - 1) || v.iter().flat_map(|h| &h.batch.seen).any(|(of, c)| (*c).min(self.upto(of)).checked_sub(1).is_some_and(|last| !here(of, last)))
            })
        })
    }

    fn ready(&self, fold: &Fold, held: &Held) -> bool {
        let b = &held.batch;
        let head = fold.applied.get(&b.log).copied().unwrap_or_default();
        if b.prev != head.last || b.num <= head.num || b.num > self.most_num(b) {
            return false;
        }
        // what a writer had seen never shrinks, and covers what its joining
        // and the floor ask of it. This device's own that does not is shown here
        // all the same, until it is made again in a new log
        let before = fold.seen.get(&b.log).into_iter().flatten();
        let shut = b.log != self.log && self.shut.get(&b.log).is_some_and(|n| *n <= b.n);
        if shut || !self.saw_all(b, before.copied()) {
            return false;
        }
        // everything it saw that counts is applied, so replaced values are gone.
        // And it is numbered past that, as an honest writer's is: if not, it saw
        // another batch under that number than the one here, from before that
        // folder was put back. All who hold the same say the same
        b.seen.iter().all(|(log, c)| {
            let c = (*c).min(self.upto(log)).min(self.lacking.get(log).copied().unwrap_or(u64::MAX));
            count(&fold.applied, log) >= c && !self.saw_another(fold, b, log, c)
        })
    }

    /// Whether another batch than the one its writer saw counts as the last of
    /// the first `c` of `log`
    fn saw_another(&self, fold: &Fold, b: &Batch, log: &LogId, c: u64) -> bool {
        let head = fold.applied.get(log).copied().unwrap_or_default();
        let last = || if head.count == c { Some(head.num) } else { self.chosen(log, c - 1).map(|h| h.batch.num) };
        c > 0 && head.count >= c && last().is_some_and(|num| num >= b.num)
    }

    /// From where on this log can never count: shut out, or written on a batch
    /// of another in whose place another one counts now, as where that folder
    /// was put back from a copy and its log closed
    pub fn own_shut_out(&self) -> Option<u64> {
        self.never_from(&self.log)
    }

    /// The same of any log
    pub fn never_from(&self, of: &LogId) -> Option<u64> {
        let n = count(&self.fold.applied, of);
        let b = self.held.get(&(*of, n)).filter(|v| v.len() == 1).map(|v| &v[0].batch);
        let astray = b.filter(|b| b.seen.iter().any(|(log, c)| self.access.cut(log).is_some() && self.saw_another(&self.fold, b, log, (*c).min(self.upto(log))))).map(|_| n);
        self.shut_out(of).into_iter().chain(astray).min()
    }

    /// Applies every batch that can be, up to `limit` for each log
    fn advance(&self, fold: &mut Fold, limit: Option<&Frontier>) {
        loop {
            let mut moved = false;
            let mut after = None;
            loop {
                let from = after.map_or(Bound::Unbounded, |l| Bound::Excluded((l, u64::MAX)));
                let Some((&(log, _), _)) = self.held.range((from, Bound::Unbounded)).next() else { break };
                after = Some(log);
                loop {
                    let n = count(&fold.applied, &log);
                    if limit.is_some_and(|l| n >= count(l, &log)) {
                        break;
                    }
                    let Some(held) = self.chosen(&log, n).filter(|h| self.ready(fold, h)) else { break };
                    let b = &held.batch;
                    for (index, op) in self.ops(&log, n, held).iter().enumerate() {
                        // only what its writer had seen can it replace: the
                        // rest may come before it here and after it elsewhere
                        let blind = |r: &OpRef| r.log != log && r.n >= b.saw(&r.log);
                        // a count is its own log's to write
                        if op.anothers_count(&log) {
                            continue;
                        }
                        let mut op = std::borrow::Cow::Borrowed(op);
                        if op.replaces.iter().any(blind) {
                            op.to_mut().replaces.retain(|r| !blind(r));
                        }
                        fold.cells.apply(&op, b.num, OpRef { log, n, index: index as u32 });
                    }
                    if fold.cells.changed().len() >= self.flush_at {
                        self.flush(fold);
                    }
                    if let Some(ack) = b.ack {
                        fold.acks.entry(ack).or_default().entry(log).or_insert(n);
                    }
                    fold.applied.insert(log, Head { count: n + 1, last: held.hash, num: b.num });
                    fold.seen.insert(log, b.seen.clone());
                    moved = true;
                }
            }
            if !moved {
                return;
            }
        }
    }

    /// Puts a fold's changes into pages of this device's own, so that memory
    /// holds only the latest. The journal does not name them: they are made
    /// again if lost
    fn flush(&self, fold: &mut Fold) {
        let keys = self.seal.list_keys();
        if let Some(root) = checkpoint::tree(&fold.cells, &keys, &*self.pages) {
            fold.cells = checkpoint::cells_of(&root, &keys, &self.pages, &self.failed);
        }
    }

    fn base_fold(&self) -> Fold {
        // checked when it was taken
        let cells = checkpoint::cells_of(&self.base.checkpoint.root, &self.seal.list_keys(), &self.pages, &self.failed);
        Fold { cells, applied: self.base.checkpoint.frontier.clone(), ..Fold::default() }
    }

    /// Where the batches of a log end that this log's own stand on and that are
    /// not all here. The list may have named that log's writer only after they
    /// were written: what was shown and written here stands meanwhile as it did
    /// before, and all is folded again once the rest is here. Nothing is agreed
    /// to until then
    fn find_lacking(&mut self) {
        let base = &self.base.checkpoint.frontier;
        let mut lacking: BTreeMap<LogId, u64> = BTreeMap::new();
        let mut looked: BTreeMap<LogId, u64> = BTreeMap::new();
        let mut next: Vec<(LogId, u64)> = self.held.range((self.log, 0)..=(self.log, u64::MAX)).flat_map(|(_, v)| v).flat_map(|h| h.batch.seen.iter().copied()).collect();
        while let Some((log, c)) = next.pop() {
            let from = looked.get(&log).copied().unwrap_or_else(|| count(base, &log));
            let to = c.min(self.upto(&log));
            if log == self.log || to <= from || lacking.contains_key(&log) {
                continue;
            }
            looked.insert(log, to);
            for n in from..to {
                let Some(held) = self.chosen(&log, n) else {
                    lacking.insert(log, n);
                    break;
                };
                next.extend(held.batch.seen.iter().copied());
            }
        }
        self.lacking = lacking;
    }

    fn refold(&mut self) {
        self.find_shut();
        self.find_lacking();
        let mut fold = self.base_fold();
        self.advance(&mut fold, None);
        self.fold = fold;
        while self.held_up() {
            let mut fold = self.base_fold();
            self.advance(&mut fold, None);
            self.fold = fold;
        }
        self.settle();
        self.shed();
    }

    /// Whether this log's own next batch waits for one of another log that can
    /// never count: its writer makes that again in a new log and ends the old
    /// one, but may be away for long. What was written here stands meanwhile, as
    /// it does over what is not here yet ([`Replica::find_lacking`]): noted so
    fn held_up(&mut self) -> bool {
        let own = (self.log, count(&self.fold.applied, &self.log));
        let Some(b) = self.held.get(&own).filter(|v| v.len() == 1).map(|v| &v[0].batch) else { return false };
        let ends: Vec<(LogId, u64)> = b.seen.iter().filter_map(|(log, c)| {
            let at = count(&self.fold.applied, log);
            let waits = *log != own.0 && at < (*c).min(self.upto(log)) && !self.lacking.contains_key(log);
            (waits && self.never_from(log) == Some(at)).then_some((*log, at))
        }).collect();
        self.lacking.extend(ends.iter().copied());
        !ends.is_empty()
    }

    /// The highest number this device has seen on a batch
    pub fn top(&self) -> u64 {
        let held = self.held.values().flatten().map(|h| h.batch.num).max();
        self.fold.applied.values().map(|h| h.num).max().max(held).unwrap_or(0)
    }

    /// Writes from here are numbered past `num`: for a device going on with a
    /// new log, so that what it writes next counts as after what it wrote
    /// before, though it has not read that back yet
    pub fn raise(&mut self, num: u64) {
        self.after = self.after.max(num);
    }

    /// Writes one batch: confirmed, on disk, when this returns
    pub fn write(&mut self, mut ops: Vec<Op>, time: u64) -> Result<u64, Refused> {
        stamp_time(&mut ops, time);
        self.write_again(ops)
    }

    /// The same for changes made before: each keeps its writer's time
    pub fn write_again(&mut self, mut ops: Vec<Op>) -> Result<u64, Refused> {
        let mut back = self.kept_back();
        // more than one batch takes goes before the agreement, in its own
        while back.iter().map(size_of_op).sum::<usize>() > MOST_BATCH / 4 {
            let mut size = 0;
            let fits = back.iter().take_while(|o| { size += size_of_op(o); size <= MOST_BATCH / 4 }).count().max(1);
            let part: Vec<Op> = back.drain(..fits).collect();
            let ack = self.ack.take();
            let done = self.write_one(part);
            self.ack = ack.filter(|id| self.candidate.as_ref().is_some_and(|c| c.0 == *id));
            done?;
        }
        // what is written now stands over it
        back.retain(|b| !ops.iter().any(|o| o.table == b.table && o.record == b.record && o.field == b.field && o.member == b.member));
        ops.extend(back);
        self.write_one(ops)
    }

    fn write_one(&mut self, ops: Vec<Op>) -> Result<u64, Refused> {
        let (n, plain, batch) = self.next(ops, false)?;
        // what it replaces was not all read
        if self.broken() {
            return Err(Refused::Disk);
        }
        let sealed = self.seal.seal(&self.log, n, &plain);
        self.append(&Self::entry(&self.log, n, &sealed, true));
        if self.broken || self.disk.sync().is_err() {
            self.broken = true;
            return Err(Refused::Disk);
        }
        self.loose = false;
        self.take_own(n, &plain, sealed, batch);
        Ok(n)
    }

    /// How far this log's batches are held with none lacking
    pub fn own_whole_to(&self) -> u64 {
        let mut n = count(&self.base.checkpoint.frontier, &self.log);
        while self.held.contains_key(&(self.log, n)) {
            n += 1;
        }
        n
    }

    /// Own batches held that do not count, though the log may still write
    pub fn stuck(&self) -> bool {
        if self.shut.contains_key(&self.log) {
            return true;
        }
        let applied = count(&self.fold.applied, &self.log);
        self.held.range((self.log, applied)..=(self.log, u64::MAX)).next().is_some() && applied < self.access.upto(&self.log)
    }

    /// Whether own batches held would stop counting, were this log let in with
    /// all that is applied here to be seen first
    pub fn behind_itself(&self) -> bool {
        let others = || self.fold.applied.iter().filter(|(log, _)| **log != self.log).map(|(log, h)| (*log, h.count));
        self.held.range((self.log, 0)..=(self.log, u64::MAX)).flat_map(|(_, v)| v).any(|h| !self.saw_all(&h.batch, others()))
    }

    /// Writes own batches again on top of what is here now. Only for a log
    /// none of whose batches has left this device (a number sent twice with
    /// two contents is a fork). The journal changes at once or not at all.
    pub fn rewrite_own(&mut self) -> Result<(), Refused> {
        // on top of what they stand on, or they would replace less
        // and on all that is first to be seen, or they would count no more than now
        let behind = |(log, c): &(LogId, u64)| *log != self.log && count(&self.fold.applied, log) < (*c).min(self.upto(log));
        if !self.lacking.is_empty() || self.access.start(&self.log).iter().any(behind) {
            return Err(Refused::Behind);
        }
        let own: Vec<(u64, Vec<Op>)> = self.held.range((self.log, 0)..=(self.log, u64::MAX)).filter_map(|((_, n), v)| Some((*n, self.ops(&self.log, *n, v.first()?).into_owned()))).collect();
        let was = self.held.split_off(&(self.log, 0));
        let (mine, others): (BTreeMap<_, _>, _) = was.into_iter().partition(|((log, _), _)| *log == self.log);
        self.held.extend(others);
        // said once all are written: until then nothing may settle on part
        let ack = self.ack.take();
        self.refold();
        for (_, ops) in own {
            // what it stands on was not all read: written so, it would replace less
            let (n, plain, batch) = match self.next(ops, true).and_then(|next| if self.broken() { Err(Refused::Disk) } else { Ok(next) }) {
                Ok(next) => next,
                Err(e) => {
                    self.held.retain(|(log, _), _| *log != self.log);
                    self.held.extend(mine);
                    self.ack = ack;
                    self.refold();
                    return Err(e);
                }
            };
            let sealed = self.seal.seal(&self.log, n, &plain);
            self.take_own(n, &plain, sealed, batch);
        }
        self.ack = ack;
        self.rewrite_journal();
        if self.broken {
            return Err(Refused::Disk);
        }
        Ok(())
    }

    /// The batch at `n` that holds the changes of `run`, in order. `moved`: from
    /// where to where each went, for those that name them
    fn join(&self, run: &[&Held], n: u64, prev: Hash, moved: &mut BTreeMap<(u64, u32), (u64, u32)>) -> Option<Batch> {
        let mut ops = Vec::new();
        for h in run {
            for (index, mut op) in self.ops(&self.log, h.batch.n, h).iter().cloned().enumerate() {
                for r in op.replaces.iter_mut().filter(|r| r.log == self.log) {
                    if let Some(&(n, index)) = moved.get(&(r.n, r.index)) {
                        (r.n, r.index) = (n, index);
                    }
                }
                moved.insert((h.batch.n, index as u32), (n, ops.len() as u32));
                ops.push(op);
            }
        }
        let (first, last) = (&run.first()?.batch, &run.last()?.batch);
        (!self.broken()).then(|| Batch { log: self.log, n, num: first.num, prev, seen: first.seen.clone(), ack: last.ack, ops })
    }

    /// Takes this log's batches from `from` on as a box has them (`there`),
    /// where those are the ones here joined into fewer: they were sent from this
    /// folder before it was put back from a copy. What follows them goes on
    /// after them. `from` is past every batch that left this folder as it is.
    /// False where the first of them is another
    pub fn joined_there(&mut self, from: u64, there: &BTreeMap<u64, Vec<u8>>) -> bool {
        let own: Vec<&Held> = (from..).map_while(|n| self.held.get(&(self.log, n)).filter(|v| v.len() == 1 && v[0].own).map(|v| &v[0])).collect();
        let all = self.held.range((self.log, from)..=(self.log, u64::MAX)).count();
        if own.is_empty() || own.len() != all || from < count(&self.base.checkpoint.frontier, &self.log) {
            return false;
        }
        let mut moved = BTreeMap::new();
        let mut prev = own[0].batch.prev;
        let mut made: Vec<Held> = Vec::new();
        let mut at = 0;
        while let Some(sealed) = there.get(&(from + made.len() as u64)) {
            let n = from + made.len() as u64;
            let Some(plain) = self.seal.open(&self.log, n, sealed) else { break };
            let Some(batch) = Batch::decode(&plain) else { break };
            let mut ops = 0;
            let mut found = None;
            for (i, h) in own[at..].iter().enumerate() {
                ops += self.ops(&self.log, h.batch.n, h).len();
                if ops > batch.ops.len() {
                    break;
                }
                let mut trial = moved.clone();
                if ops == batch.ops.len() && self.join(&own[at..=at + i], n, prev, &mut trial).is_some_and(|b| b.encode() == plain) {
                    found = Some((at + i + 1, trial));
                    break;
                }
            }
            let Some((to, trial)) = found else { break };
            (at, moved, prev) = (to, trial, hash(&plain));
            made.push(Held { shed: false, own: true, hash: prev, sealed: sealed.clone(), batch });
        }
        if made.is_empty() {
            return false;
        }
        for h in &own[at..] {
            let n = from + made.len() as u64;
            let Some(batch) = self.join(&[*h], n, prev, &mut moved) else { return false };
            let plain = batch.encode();
            if plain.len() > MOST_BATCH {
                return false;
            }
            prev = hash(&plain);
            made.push(Held { shed: false, own: true, hash: prev, sealed: self.seal.seal(&self.log, n, &plain), batch });
        }
        self.held.retain(|(log, n), _| *log != self.log || *n < from);
        for held in made {
            self.held.insert((self.log, held.batch.n), vec![held]);
        }
        self.refold();
        // as they were or as they are there, whenever it stops
        self.rewrite_journal();
        true
    }

    /// Joins this log's batches from `from` on into as few as can be, so that
    /// many changes go up as one. `from` is past every batch that has left this
    /// device in any form: a number sent twice with two contents is a fork.
    ///
    /// A run is joined only if its writer had seen the same through all of it,
    /// so that nothing is said to be seen by a change made before it was. The
    /// batch is one any reader takes: it has the run's changes in order, under
    /// the run's first order number. False where nothing was joined.
    pub fn gather(&mut self, from: u64) -> bool {
        let under = |c: &Checkpoint| count(&c.frontier, &self.log);
        // nor under what another's batch applied here, or the list of writers,
        // says is to be seen: with
        // fewer, that one would wait for changes that wait for it
        let claimed = self.fold.seen.iter().filter(|(log, _)| **log != self.log).flat_map(|(_, seen)| seen).filter(|(log, _)| *log == self.log).map(|(_, c)| *c).max().unwrap_or(0);
        let from = from.max(under(&self.base.checkpoint)).max(self.candidate.as_ref().map_or(0, |c| under(&c.1))).max(claimed).max(self.access.named(&self.log));
        let applied = count(&self.fold.applied, &self.log);
        if self.broken() || self.stuck() || applied <= from.saturating_add(1) || self.access.upto(&self.log) != u64::MAX {
            return false;
        }
        let tail: Vec<&Held> = (from..applied).map_while(|n| self.held.get(&(self.log, n)).filter(|v| v.len() == 1 && v[0].own).map(|v| &v[0])).collect();
        if tail.len() as u64 != applied - from {
            return false;
        }
        // where each run starts
        let mut starts = vec![0];
        let mut bytes = tail[0].sealed.len();
        for i in 1..tail.len() {
            let (before, b) = (&tail[i - 1].batch, &tail[i].batch);
            bytes += tail[i].sealed.len();
            // an agreement ends its run: what follows it was not agreed with
            if before.seen != b.seen || before.ack.is_some() || bytes > GATHERED {
                starts.push(i);
                bytes = tail[i].sealed.len();
            }
        }
        if starts.len() == tail.len() {
            return false;
        }
        let mut moved: BTreeMap<(u64, u32), (u64, u32)> = BTreeMap::new();
        let mut prev = tail[0].batch.prev;
        let mut made = Vec::new();
        for (k, &start) in starts.iter().enumerate() {
            let run = &tail[start..starts.get(k + 1).copied().unwrap_or(tail.len())];
            let n = from + k as u64;
            let Some(batch) = self.join(run, n, prev, &mut moved) else { return false };
            let mut batch = batch;
            let plain = batch.encode();
            if plain.len() > MOST_BATCH || batch.num > self.most_num(&batch) {
                return false;
            }
            prev = hash(&plain);
            // sealed, and its changes let go, run by run: all of them
            // decoded at once are many times their size
            let shed = batch.ops.len() > SHED_OVER;
            if shed {
                batch.ops = Vec::new();
            }
            made.push(Held { shed, own: true, hash: prev, sealed: self.seal.seal(&self.log, n, &plain), batch });
        }
        let log = self.log;
        self.held.retain(|(l, n), _| *l != log || *n < from);
        for held in made {
            self.held.insert((log, held.batch.n), vec![held]);
        }
        self.refold();
        // as one: the old batches or the new, whenever it stops
        self.rewrite_journal();
        true
    }

    /// What brings a deleted record back. Where its deletion is settled, or
    /// may be by now, another device may forget the record before it hears of
    /// this: then all of it is written again. Not what another log has counted:
    /// that is its own to write
    pub fn put_back(&self, table: &str, record: &crate::RecordId) -> Vec<Op> {
        let mut out = vec![set(table, *record, DELETED, Kind::Latest, b"", Some(&[0]))];
        let under = |at: &OpRef| [Some(&self.base.checkpoint), self.candidate.as_ref().map(|c| &c.1)].into_iter().flatten().any(|c| at.n < count(&c.frontier, &at.log));
        let cells = self.fold.cells.record(table, record);
        if !cells.iter().any(|(k, v)| &*k.field == DELETED && k.kind == Kind::Latest && v.last().is_some_and(|v| v.bytes == [1] && under(&v.at))) {
            return out;
        }
        for (key, values) in cells.iter().filter(|(k, _)| &*k.field != DELETED) {
            out.extend(self.repeated(key, values));
        }
        out
    }

    /// What of a cell is written once more as its record is brought back: not a
    /// new write, but one that stands where the old one stood, so what another
    /// wrote since, not seen here, is not lost to it. A count is this log's own,
    /// which nobody else writes
    fn repeated(&self, key: &Key, values: &[crate::state::Value]) -> Vec<Op> {
        let kept: Vec<&crate::state::Value> = match key.kind {
            Kind::Counter if !key.member.starts_with(&self.log) => Vec::new(),
            Kind::Both => values.iter().collect(),
            kind => crate::state::shown(kind, values).into_iter().collect(),
        };
        let again = |v: &crate::state::Value| {
            let mut op = set(&key.table, key.record, &key.field, key.kind, &key.member, Some(&v.bytes));
            if key.kind != Kind::Counter {
                let unknown = v.extra.as_ref().map_or_else(Vec::new, |e| e.unknown.clone());
                (op.time, op.extra) = (v.time, Some(Box::new(crate::batch::Extra { first: Some(v.first()), unknown })));
            }
            op
        };
        kept.into_iter().map(again).collect()
    }

    /// What this log brought back and the checkpoint it is to agree to forgets
    /// with the deletion: others' changes to it that came since. Written once
    /// more before the agreement, they stay
    fn kept_back(&self) -> Vec<Op> {
        let Some((id, cp)) = &self.candidate else { return Vec::new() };
        if self.ack != Some(*id) || cp.floor.is_empty() {
            return Vec::new();
        }
        let under = |at: &OpRef| at.n < count(&cp.frontier, &at.log);
        let there = checkpoint::cells_of(&cp.root, &self.seal.list_keys(), &self.pages, &self.failed);
        let mut out = Vec::new();
        for ((table, record), cells) in self.fold.cells.marked() {
            let mine = |(k, v): &(Key, Vec<crate::state::Value>)| &*k.field == DELETED && k.kind == Kind::Latest && v.last().is_some_and(|v| v.bytes != [1] && v.at.log == self.log && !under(&v.at));
            if !cells.iter().any(mine) || !there.record(&table, &record).is_empty() {
                continue;
            }
            for (key, values) in cells.iter().filter(|(k, _)| &*k.field != DELETED) {
                let lost: Vec<_> = values.iter().filter(|v| under(&v.at)).cloned().collect();
                out.extend(self.repeated(key, &lost));
            }
        }
        out
    }

    /// The batch these changes make here and now. `again`: they were written here
    /// before, and replace nothing they did not replace then
    fn next(&mut self, mut ops: Vec<Op>, again: bool) -> Result<(u64, Vec<u8>, Batch), Refused> {
        let head = self.fold.applied.get(&self.log).copied().unwrap_or_default();
        let n = head.count;
        if n >= self.access.upto(&self.log) && !self.keeps_own {
            return Err(Refused::NotAWriter);
        }
        if self.held.contains_key(&(self.log, n)) {
            return Err(Refused::Forked);
        }
        for op in ops.iter_mut() {
            op.creates = self.fold.cells.record(&op.table, &op.record).is_empty();
            if op.kind.replaces() {
                // what this writer sees: the cell now
                let key = self.fold.cells.key(op);
                let place = |r: &OpRef| rules::Place { log: u128::from_le_bytes(r.log), n: r.n, index: r.index };
                let before: Vec<rules::Place> = op.replaces.iter().map(place).collect();
                let own = u128::from_le_bytes(self.log);
                // one that takes out goes on naming what it took out, though that
                // counts no more: who wrote it may be about to write it again
                let unseen = |r: &OpRef| r.log != self.log && r.n >= count(&self.fold.applied, &r.log).max(self.base.checkpoint.floor.get(&r.log).copied().unwrap_or(0));
                let named: Vec<OpRef> = if op.value.is_none() && !again { op.replaces.iter().filter(|r| unseen(r)).copied().collect() } else { Vec::new() };
                op.replaces = self.fold.cells.get(&key).map_or_else(Vec::new, |v| v.iter().map(|v| v.at).filter(|at| !again || rules::replaces_again(own, place(at), &before)).collect());
                for r in named {
                    if !op.replaces.contains(&r) {
                        op.replaces.push(r);
                    }
                }
            }
        }
        let mut seen: Vec<(LogId, u64)> = self.fold.applied.iter().filter(|(l, _)| **l != self.log).map(|(l, h)| (*l, h.count)).collect();
        // never less than a floor under a cut log, which is complete at its cut,
        // nor than this log's last batch says, though a log it saw has forked, or
        // the list lacks that one's writer for now. Past a cut nothing ever counts
        let floor = self.base.checkpoint.floor.iter().map(|(log, c)| (*log, *c));
        let last = self.fold.seen.get(&self.log).into_iter().flatten().map(|(log, c)| (*log, (*c).min(self.access.cut(log).map_or(u64::MAX, |cut| cut.0))));
        for (log, c) in floor.chain(last).filter(|(log, c)| *log != self.log && *c > 0) {
            match seen.binary_search_by_key(&log, |s| s.0) {
                Ok(i) => seen[i].1 = seen[i].1.max(c),
                Err(i) => seen.insert(i, (log, c)),
            }
        }
        let num = self.fold.applied.values().map(|h| h.num).max().unwrap_or(0).max(self.after).saturating_add(1);
        let mut batch = Batch { log: self.log, n, num, prev: head.last, seen, ack: self.ack, ops };
        // others that saw this number already saw a later self of this folder,
        // before it was put back from a copy: this one stands after them
        let of_another = self.held.values().flatten().filter(|h| h.batch.log != self.log && h.batch.saw(&self.log) > n).map(|h| h.batch.num).max();
        if let Some(past) = of_another {
            batch.num = num.max(past.saturating_add(1)).min(self.most_num(&batch).max(num));
        }
        // what it is to agree to may have been undone by a fork since
        if self.candidate.as_ref().is_some_and(|(id, cp)| batch.ack == Some(*id) && !self.saw_under(&batch, cp)) {
            batch.ack = None;
        }
        let plain = batch.encode();
        let long = |o: &Op| o.table.len() > MOST_NAME || o.field.len() > MOST_NAME || o.member.len() > MOST_MEMBER;
        if plain.len() > MOST_BATCH || batch.ops.iter().any(long) {
            return Err(Refused::TooBig);
        }
        Ok((n, plain, batch))
    }

    fn take_own(&mut self, n: u64, plain: &[u8], sealed: Vec<u8>, batch: Batch) {
        self.ack = None;
        self.held.insert((self.log, n), vec![Held { shed: false, own: true, hash: hash(plain), sealed, batch }]);
        let log = self.log;
        self.note_shut(&log, n);
        let mut fold = std::mem::take(&mut self.fold);
        self.advance(&mut fold, None);
        self.fold = fold;
        self.settle();
        self.shed();
    }

    fn ahead_of_base(&self, f: &Frontier) -> bool {
        self.base.checkpoint.frontier.iter().all(|(log, h)| count(f, log) >= h.count)
    }

    /// Whether what was deleted under the base may be forgotten: every open
    /// writer's agreement to it lies under `frontier`, and so does all that
    /// counts of every removed log (it was written without seeing the base)
    fn may_forget(&self, frontier: &Frontier) -> bool {
        if self.base.id.is_none() || self.base.acks.is_empty() {
            return false;
        }
        let removed: Vec<Cut> = self.access.removed().map(|(log, counted)| Cut { covered: count(frontier, log), counted }).collect();
        let open: Vec<rules::Agreed> = self.access.open().map(|log| rules::Agreed { covered: count(frontier, log), ack: self.base.acks.get(log).map_or(u64::MAX, |a| a.n) }).collect();
        rules::may_forget(&removed, &open)
    }

    /// None where a cell is past what a list takes, which no batch that
    /// decodes can make, and where something is lacking under what is here
    fn checkpoint_of(&self, fold: &Fold) -> Option<Checkpoint> {
        // nor where this log's own is shown that counts for no one
        if !self.lacking.is_empty() || self.shut.contains_key(&self.log) {
            return None;
        }
        let under = &self.base.checkpoint.frontier;
        let gone = |at: &OpRef| at.n < count(under, &at.log);
        // copied only if there is something to forget
        let mut cells = std::borrow::Cow::Borrowed(&fold.cells);
        let forgot = self.may_forget(&fold.applied) && !fold.cells.deleted_under(gone).is_empty() && cells.to_mut().forget(gone);
        let mut floor = self.base.checkpoint.floor.clone();
        if forgot {
            floor = under.iter().map(|(log, h)| (*log, h.count)).collect();
        }
        let root = checkpoint::tree(&cells, &self.seal.list_keys(), &*self.pages)?;
        Some(Checkpoint { access: self.access.version, after: self.base.id, frontier: fold.applied.clone(), floor, root })
    }

    /// A checkpoint of everything applied, to be agreed by every writer
    pub fn make_checkpoint(&mut self) -> Option<Checkpoint> {
        let cp = self.next_checkpoint()?;
        self.offered(cp.clone());
        Some(cp)
    }

    /// The same, not agreed to yet: it is once a box took it
    /// ([`Replica::offered`]), for another writer's may be there first
    pub fn next_checkpoint(&self) -> Option<Checkpoint> {
        match self.voted() {
            // agreed to already: a box may have lost it
            Some((_, cp)) => Some(cp.clone()),
            None => self.checkpoint_of(&self.fold),
        }
    }

    /// The checkpoint this log has agreed to after the settled one, in a batch
    fn voted(&self) -> Option<&(Hash, Checkpoint)> {
        let mut own = self.held.range((self.log, 0)..=(self.log, u64::MAX)).flat_map(|(_, v)| v);
        self.candidate.as_ref().filter(|(id, cp)| cp.access == self.access.version && cp.after == self.base.id && own.any(|h| h.batch.ack == Some(*id)))
    }

    /// Whether this log may agree to the checkpoint `id`: to one after each
    /// settled one, or two could be settled that no later one follows
    fn may_agree(&self, id: &Hash) -> bool {
        let Some((held, _)) = self.voted() else { return true };
        let none = BTreeMap::new();
        let (to_held, to_other) = (self.fold.acks.get(held).unwrap_or(&none), self.fold.acks.get(id).unwrap_or(&none));
        let votes: Vec<Vote> = self.access.open().map(|log| Vote { held: to_held.contains_key(log) || *log == self.log, other: to_other.contains_key(log) }).collect();
        held == id || rules::may_switch(id < held, &votes)
    }

    /// Whether an open writer agreed to another checkpoint than this log did:
    /// what the boxes offer is to be looked at again
    pub fn contested(&self) -> bool {
        let Some((held, _)) = self.voted() else { return false };
        let to_held = self.fold.acks.get(held);
        self.fold.acks.iter().filter(|(id, _)| *id != held && Some(**id) != self.base.id).flat_map(|(_, by)| by.keys()).any(|log| self.access.upto(log) == u64::MAX && to_held.is_none_or(|by| !by.contains_key(log)))
    }

    /// Whether the checkpoint this log agreed to belongs in the place of the
    /// one offered: of two, all go over to the lower
    pub fn stands_before(&self, manifest: &[u8]) -> bool {
        let same_place = Checkpoint::decode_manifest(manifest).is_some_and(|cp| cp.access == self.access.version && cp.after == self.base.id);
        same_place && self.voted().is_some_and(|(held, _)| *held < hash(manifest))
    }

    /// From where on `log` can never count, here or anywhere: a batch of it had
    /// not seen what was first to be seen, and some of that is forgotten. So of a
    /// device that joined while the boxes had lost the store
    pub fn shut_out(&self, log: &LogId) -> Option<u64> {
        self.shut.get(log).copied()
    }

    /// Agrees to one of [`Replica::next_checkpoint`], unless what it stands on
    /// changed meanwhile
    pub fn offered(&mut self, cp: Checkpoint) {
        if cp.access == self.access.version && cp.after == self.base.id && self.may_agree(&cp.id()) {
            self.take_candidate(cp);
        }
    }

    fn take_candidate(&mut self, cp: Checkpoint) {
        // said once is enough
        if self.voted().is_some_and(|(id, _)| *id == cp.id()) {
            return;
        }
        // the pages it names, on disk before it
        if self.pages.sync().is_err() {
            self.broken = true;
        }
        let entry = frame(E_CANDIDATE, &self.seal.seal_local(&cp.manifest()));
        self.append(&entry);
        let id = cp.id();
        self.ack = Some(id);
        self.candidate = Some((id, cp));
    }

    /// Folds the same batches and compares; agrees, in the next batch, only
    /// to what it finds equal
    pub fn verify(&mut self, cp: &Checkpoint) -> bool {
        self.verify_manifest(&cp.manifest())
    }

    /// The same from the manifest alone, which names every page by its hash
    pub fn verify_manifest(&mut self, manifest: &[u8]) -> bool {
        let Some(cp) = Checkpoint::decode_manifest(manifest) else { return false };
        if cp.access != self.access.version || cp.after != self.base.id || !self.ahead_of_base(&cp.frontier) || !self.may_agree(&hash(manifest)) {
            return false;
        }
        if self.voted().is_some_and(|(id, _)| *id == hash(manifest)) {
            return true;
        }
        // what is applied here is what it names: no second fold is needed
        let own = if self.fold.applied == cp.frontier {
            self.checkpoint_of(&self.fold)
        } else {
            let mut fold = self.base_fold();
            self.advance(&mut fold, Some(&cp.frontier));
            if fold.applied != cp.frontier {
                return false;
            }
            self.checkpoint_of(&fold)
        };
        let Some(own) = own else { return false };
        if own.manifest() != manifest {
            return false;
        }
        self.take_candidate(own);
        true
    }

    /// Whether an agreement waits to be sent in a batch
    pub fn owes_ack(&self) -> bool {
        self.ack.is_some()
    }

    /// Notes which of these records, as they were before a new base, it changed:
    /// it may have forgotten their deletion, or fields under that
    fn note_again(&mut self, marked: crate::state::Marked) {
        let cells = &self.fold.cells;
        let other = marked.into_iter().filter(|((table, id), was)| cells.record(table, id).into_iter().map(|(k, v)| (k, v.into_owned())).ne(was.iter().cloned()));
        self.again.extend(other.map(|((table, id), _)| (table.to_string(), id)));
    }

    /// Once every open writer agreed to the candidate, it becomes the base and
    /// the batches under it go
    fn settle(&mut self) {
        let Some((id, cp)) = &self.candidate else { return };
        let id = *id;
        let Some(acks) = self.fold.acks.get(&id) else { return };
        if cp.access != self.access.version || cp.after != self.base.id || !self.access.open().all(|log| acks.contains_key(log)) {
            return;
        }
        // the batch that said so, of the ones this log may have under that number
        let said = |log: &LogId, n: u64| {
            let held = self.held.get(&(*log, n))?.iter().find(|h| h.batch.ack == Some(id) && self.saw_under(&h.batch, cp))?;
            Some((*log, Agreed { n, sealed: held.sealed.clone() }))
        };
        let acks: BTreeMap<LogId, Agreed> = acks.iter().filter_map(|(log, n)| said(log, *n)).collect();
        if !self.access.open().all(|log| acks.contains_key(log)) {
            return;
        }
        let Some((_, checkpoint)) = self.candidate.take() else { return };
        let marked = self.fold.cells.marked();
        self.base = Base { id: Some(id), checkpoint, acks };
        self.rewrite_journal();
        self.refold();
        self.note_again(marked);
    }

    fn rewrite_journal(&mut self) {
        // the pages it names, on disk before it; it stays as it was otherwise
        if self.pages.sync().is_err() {
            self.broken = true;
            return;
        }
        // none where nothing has settled: written, it would read as one that had
        let mut journal = match self.base.id {
            Some(_) => frame(E_BASE, &self.seal.seal_local(&write_base(&self.base))),
            None => Vec::new(),
        };
        let under = self.base.checkpoint.frontier.clone();
        for (log, end) in &under {
            // those that count, by the last: each names the one before
            let mut last = end.last;
            for ((_, n), v) in self.held.range((*log, 0)..(*log, end.count)).rev() {
                let Some(h) = v.iter().find(|h| h.hash == last) else { break };
                self.let_go.insert((*log, *n, hash(&h.sealed)));
                last = h.batch.prev;
            }
        }
        self.held.retain(|(log, n), _| *n >= count(&under, log));
        self.find_forks();
        for ((log, n), variants) in &self.held {
            for h in variants {
                journal.extend_from_slice(&Self::entry(log, *n, &h.sealed, h.own));
            }
        }
        if let Some((_, c)) = &self.candidate {
            journal.extend_from_slice(&frame(E_CANDIDATE, &self.seal.seal_local(&c.manifest())));
        }
        // a failure leaves the old journal, which says the same with more
        if self.disk.replace(&journal).is_err() {
            self.broken = true;
        }
        self.loose = false;
    }

    /// How far what counts of this log as `now` holds it is what was written
    /// here from batch `from` on: some of it may have been sent, joined into
    /// fewer batches, before this folder was put back from a copy
    pub fn along(&self, from: u64, now: &Self) -> Along {
        let own: Vec<(u64, &Held)> = (from..).map_while(|n| self.held.get(&(self.log, n)).and_then(|v| v.iter().find(|h| h.own)).map(|h| (n, h))).collect();
        let mut along = Along { from, skip: 0, to: (from, 0), known: false };
        if count(&now.base.checkpoint.frontier, &self.log) > from {
            // its batches are gone: only what still stands of the first shows
            let mut there: BTreeMap<u32, (Key, crate::state::Value)> = BTreeMap::new();
            checkpoint::cells_of(&now.base.checkpoint.root, &now.seal.list_keys(), &now.pages, &now.failed).each(|key, values| {
                there.extend(values.iter().filter(|v| v.at.log == self.log && v.at.n == from).map(|v| (v.at.index, (key.clone(), v.clone()))));
            });
            let mut end = 0;
            for (n, h) in own {
                let ops = self.ops(&self.log, n, h);
                let start = end;
                end += ops.len() as u32;
                let mut last = there.range(start..end).next_back().map_or(end, |(i, _)| i + 1);
                // a count is in the later one of this log that shows in its place
                let cells = now.cells();
                let within = |o: &Op| {
                    let key = Key { table: o.table.as_str().into(), record: o.record, field: o.field.as_str().into(), member: o.member.clone(), kind: o.kind };
                    o.kind == Kind::Counter && cells.get(&key).is_some_and(|v| v.iter().any(|v| v.at.log == self.log && v.time >= o.time))
                };
                while last < end && within(&ops[(last - start) as usize]) {
                    last += 1;
                }
                let mut shown = there.range(start..end).map(|(i, (key, v))| {
                    let o = &ops[(i - start) as usize];
                    o.table == *key.table && o.record == key.record && o.field == *key.field && o.member == key.member && o.kind == key.kind && o.time == v.time && o.value.as_ref() == Some(&v.bytes)
                });
                match shown.next() {
                    None => {}
                    // what comes after the last that shows may have been joined
                    // to it here alone
                    Some(first) if first && shown.all(|same| same) => {
                        (along.from, along.skip) = if last == end { (n + 1, 0) } else { (n, (last - start) as usize) };
                        along.to = (from, last);
                    }
                    Some(_) => break,
                }
            }
            // a checkpoint shows the last count of each log under it: how far that
            // goes is told by its time ([`Replica::unsent`])
            along.known = true;
            return along;
        }
        let counted = count(&now.fold.applied, &self.log);
        // change by change: either side may have joined what the other has in
        // several batches, or gone on from the other midway in one
        let mut own = own.into_iter().flat_map(|(n, h)| {
            let ops = self.ops(&self.log, n, h).into_owned();
            let len = ops.len();
            ops.into_iter().enumerate().map(move |(i, op)| (n, i, i + 1 == len, op))
        });
        'all: for at in from..counted {
            let Some(there) = now.chosen(&self.log, at) else { return along };
            for (i, t) in now.ops(&self.log, at, there).iter().enumerate() {
                let Some((n, k, last, o)) = own.next() else { break 'all };
                // what each replaced may differ: written again on top of what
                // others did, before any of it went up
                let same = o.table == t.table && o.record == t.record && o.field == t.field && o.member == t.member && o.kind == t.kind && o.time == t.time && o.value == t.value;
                if !same {
                    break 'all;
                }
                (along.from, along.skip) = if last { (n + 1, 0) } else { (n, k + 1) };
                along.to = (at, i as u32 + 1);
            }
        }
        along.known = counted > from;
        along
    }

    /// What of this log its writer has undone since without knowing, to be made
    /// again. What this log took out and its writer has made again: it stood in a
    /// batch that counts nowhere, which this device had read without knowing.
    /// To be taken out once more, as the person did. It is the same where its
    /// writer, its time and what it says are; `same` tells whether two logs are
    /// one writer's
    pub fn taken_again(&self, same: impl Fn(&LogId, &LogId) -> bool) -> Vec<Op> {
        let mut out: Vec<Op> = Vec::new();
        // what it wrote stands under an older one of its writer's: another
        // self of the folder, put back from a copy, made that again beside it.
        // One clock wrote both times
        let another = self.held.keys().any(|(log, _)| *log != self.log && same(log, &self.log));
        let mut last: BTreeMap<Key, (&Held, Op)> = BTreeMap::new();
        for ((_, n), v) in self.held.range((self.log, 0)..(self.log, self.upto(&self.log))).filter(|_| another) {
            for h in v.iter().filter(|h| h.own) {
                for o in self.ops(&self.log, *n, h).iter().filter(|o| o.kind == Kind::Latest && o.field != DELETED) {
                    last.insert(Key { table: o.table.as_str().into(), record: o.record, field: o.field.as_str().into(), member: o.member.clone(), kind: o.kind }, (h, o.clone()));
                }
            }
        }
        for (key, (h, o)) in last {
            let Some(there) = self.fold.cells.get(&key).and_then(|v| v.last().cloned()) else { continue };
            let older = there.at.log != self.log && same(&there.at.log, &self.log) && there.at.n >= h.batch.saw(&there.at.log) && there.time < o.time;
            let deleted = || self.fold.cells.record(&o.table, &o.record).iter().any(|(k, v)| &*k.field == DELETED && v.last().is_some_and(|v| v.bytes == [1]));
            if older && o.value.is_some() && o.value.as_ref() != Some(&there.bytes) && !deleted() {
                out.push(Op { replaces: Vec::new(), ..o });
            }
        }
        // what it took out
        if !self.held.keys().any(|(log, n)| *log != self.log && *n >= self.upto(log)) {
            return out;
        }
        for ((_, n), v) in self.held.range((self.log, 0)..=(self.log, u64::MAX)) {
            for h in v.iter().filter(|h| h.own) {
                for o in self.ops(&self.log, *n, h).iter().filter(|o| o.value.is_none()) {
                    let key = Key { table: o.table.as_str().into(), record: o.record, field: o.field.as_str().into(), member: o.member.clone(), kind: o.kind };
                    let Some(there) = self.fold.cells.get(&key) else { continue };
                    let was = |r: &OpRef| -> Vec<Op> {
                        let held = self.held.get(&(r.log, r.n)).filter(|_| r.log != self.log && r.n >= self.upto(&r.log));
                        held.into_iter().flatten().filter_map(|h| self.ops(&r.log, r.n, h).get(r.index as usize).cloned()).filter(|was| in_cell(was, &key)).collect()
                    };
                    let again = o.replaces.iter().any(|r| was(r).iter().any(|w| there.iter().any(|v| v.at.log != r.log && same(&v.at.log, &r.log) && v.at.n >= h.batch.saw(&v.at.log) && v.time == w.time && w.value.as_ref() == Some(&v.bytes))));
                    if again && !out.iter().any(|x| in_cell(x, &key)) {
                        out.push(Op { replaces: Vec::new(), ..o.clone() });
                    }
                }
            }
        }
        out
    }

    /// Own writes that do not count, for a device that must join again with a
    /// new log: from batch `from` on, those that may be written again as they
    /// are (`safe`), and the rest, for the person to choose (`unsure`).
    /// `now` is the new log's store. None where one of them cannot be read:
    /// nothing may be taken for made again then.
    ///
    /// Safe: nobody changed the cell since it was written over, and its record
    /// still exists, or these writes are what creates it. A record that is
    /// gone may have been deleted and forgotten: so these writes create it
    /// only if they were made having seen all that has been forgotten since
    /// (another device may have made the same id, and deleted it).
    pub fn unsent(&self, from: u64, now: &Self) -> Option<(Vec<Op>, Vec<Op>)> {
        // closed below what had settled, and the others stand on that same
        // checkpoint: all it counts stands there still
        let stands = now.base.checkpoint.frontier.get(&self.log).filter(|h| {
            let here = self.base.checkpoint.frontier.get(&self.log);
            here.is_some_and(|mine| mine == *h) || h.count.checked_sub(1).and_then(|last| self.held.get(&(self.log, last))).is_some_and(|v| v.iter().any(|x| x.own && x.hash == h.last))
        });
        // or on one made over it
        let over = self.base.id.is_some() && now.base.checkpoint.after == self.base.id;
        let over = if over { count(&self.base.checkpoint.frontier, &self.log) } else { 0 };
        let from = from.max(stands.map_or(0, |h| h.count)).max(over);
        let along = self.along(from, now);
        let folded = from < count(&self.base.checkpoint.frontier, &self.log);
        // what counts there already is not made again
        let (first, skip) = if folded { (from, 0) } else { (along.from, along.skip) };
        // the changes of a batch still to be made again
        let left = |n: u64, h: &Held| {
            let mut ops = self.ops(&self.log, n, h).into_owned();
            ops.drain(..if n == first { skip.min(ops.len()) } else { 0 });
            ops
        };
        // of a count whose batches are gone, what shows is the last of a later
        // self's. By the device's clock, what was counted here since is not in
        // it. What was counted until then is, if that one went on from this very
        // copy, and is not if it went on from an older one: the person says
        // By what is there: joined into fewer, it has other numbers than here
        let gone = !folded && count(&now.base.checkpoint.frontier, &self.log) > from;
        let until = |key: &Key| {
            let cells = now.cells();
            let shown = cells.get(key).filter(|_| gone)?.last().filter(|v| v.at.log == self.log && (v.at.n, v.at.index) >= along.to)?.time;
            Some((shown, self.held.range((self.log, first)..=(self.log, u64::MAX)).rev().find_map(|((_, n), v)| {
                let h = v.iter().find(|h| h.own)?;
                let ops = self.ops(&self.log, *n, h);
                ops.iter().rev().find(|o| o.time <= shown && o.kind == key.kind && o.table == *key.table && o.record == key.record && o.field == *key.field && o.member == key.member)?.value.clone()?.try_into().ok().map(u64::from_le_bytes)
            })))
        };
        let floor = &now.base.checkpoint.floor;
        let seen_floor = |b: &Batch| floor.iter().all(|(log, n)| if *log == b.log { b.n >= *n } else { *n == 0 || b.seen.iter().any(|s| s.0 == *log && s.1 >= *n) });
        // what another took out having seen it is not put back: a removal names
        // what it removes. Whether that one counted or not, here or in the new log
        // The cell too: another copy may have written another thing at that place
        let mut taken: BTreeMap<crate::batch::OpRef, Vec<Op>> = BTreeMap::new();
        for from in [self, now] {
            for ((log, n), v) in from.held.iter().filter(|x| x.0 .0 != self.log) {
                for h in v {
                    for o in from.ops(log, *n, h).iter().filter(|o| o.value.is_none()) {
                        for at in o.replaces.iter().filter(|r| r.log == self.log) {
                            taken.entry(*at).or_default().push(o.clone());
                        }
                    }
                }
            }
        }
        // unless another copy of this device wrote under the same number
        let alone = |n: u64, h: &Held| now.held.get(&(self.log, n)).is_none_or(|v| v.iter().all(|x| x.hash == h.hash));
        let whole = now;
        let now = now.cells();
        let own = || self.held.range((self.log, first)..=(self.log, u64::MAX)).flat_map(|((_, n), v)| v.iter().filter(|h| h.own).map(move |h| (*n, h)));
        let mut created = std::collections::BTreeSet::new();
        for (n, h) in own().filter(|(_, h)| seen_floor(&h.batch)) {
            created.extend(left(n, h).iter().filter(|o| o.creates).map(|o| (o.table.clone(), o.record)));
        }
        let (mut safe, mut unsure) = (Vec::new(), Vec::new());
        let under = &self.base.checkpoint;
        let left_by = folded.then(|| checkpoint::cells_of(&under.root, &self.seal.list_keys(), &self.pages, &self.failed));
        // what of its own part of a counter counts already, and whether that is
        // sure. The others may stand on an earlier checkpoint than this device,
        // past where the log was closed: what that counted is there still. One
        // that is not in this device's own may be of before it, or another
        // copy's: the person is asked
        let counts = |key: &Key| {
            let there = now.get(key).and_then(|v| v.last().filter(|v| v.at.log == self.log).cloned());
            let same = |v: &crate::state::Value| left_by.as_ref().and_then(|left| left.get(key)).is_some_and(|mine| mine.contains(v));
            let sure = there.as_ref().is_none_or(|v| v.at.n < from || same(v));
            (there.and_then(|v| v.bytes.try_into().ok()).map_or(0, u64::from_le_bytes), sure)
        };
        if let Some(left) = &left_by {
            // closed below what had settled here: those batches are gone, and
            // what they left is in the checkpoint
            let covers = |v: &crate::state::Value| if v.at.log == self.log { v.at.n < from } else { v.at.n < count(&under.frontier, &v.at.log) };
            let saw_floor = floor.iter().all(|(log, n)| *n <= count(&under.frontier, log));
            left.each(|key, values| {
                let same = |v: &crate::state::Value| now.get(key).is_some_and(|there| there.contains(v));
                for v in values.iter().filter(|v| v.at.log == self.log && v.at.n >= from && !same(v)) {
                    let mut value = v.bytes.clone();
                    let mut sure = true;
                    if key.kind == Kind::Counter && key.member == self.log {
                        let total = value.as_slice().try_into().map_or(0, u64::from_le_bytes);
                        let counted = counts(key);
                        sure = counted.1;
                        value = total.saturating_sub(counted.0).to_le_bytes().to_vec();
                    }
                    let op = Op { table: key.table.to_string(), record: key.record, field: key.field.to_string(), member: key.member.clone(), kind: key.kind, time: v.time, creates: false, value: Some(value), replaces: Vec::new(), extra: v.extra.clone() };
                    let record = now.record(&op.table, &op.record);
                    let exists = !record.is_empty() || saw_floor;
                    let deleted_unseen = record.iter().any(|(k, v)| &*k.field == DELETED && !v.iter().all(covers));
                    match sure && exists && !deleted_unseen && now.get(key).is_none_or(|v| v.iter().all(covers)) {
                        true => safe.push(op),
                        false => unsure.push(op),
                    }
                }
            });
            // and what they took away stands again: whose doing that was is no
            // longer told, so the person is
            // of its own too, all this device had settled, wherever its log ends
            let had = |v: &crate::state::Value| v.at.n < count(&under.frontier, &v.at.log);
            now.each(|key, values| {
                if values.iter().all(|v| covers(v) || had(v)) && left.get(key).is_none() {
                    unsure.push(Op { table: key.table.to_string(), record: key.record, field: key.field.to_string(), member: key.member.clone(), kind: key.kind, time: 0, creates: false, value: None, replaces: Vec::new(), extra: None });
                }
            });
        }
        let mut untils: BTreeMap<Key, Option<(u64, u64)>> = BTreeMap::new();
        let mut doubtful: BTreeMap<Key, Op> = BTreeMap::new();
        // under the number its writer had read another batch may count than the
        // one read, where a folder was put back. Where both are here now, what
        // these changes replaced tells which it was
        let named: BTreeMap<crate::batch::OpRef, u64> = own().flat_map(|(n, h)| self.ops(&self.log, n, h).iter().flat_map(|o| o.replaces.clone()).map(|r| (r, n)).collect::<Vec<_>>()).fold(BTreeMap::new(), |mut all, (r, n)| { all.entry(r).or_insert(n); all });
        let read = |n: u64, k: &Key, v: &crate::state::Value| {
            let Some(there) = self.held.get(&(v.at.log, v.at.n)) else { return true };
            let holds = |x: &Held| x.batch.num == v.num && self.ops(&v.at.log, v.at.n, x).get(v.at.index as usize).is_some_and(|o| in_cell(o, k) && o.value.as_ref() == Some(&v.bytes));
            there.iter().any(holds) && (there.len() == 1 || named.get(&v.at).is_some_and(|first| *first <= n))
        };
        // what stands on another batch than the one that counts below it is of
        // another copy: it need not have seen what counts under its own log's
        // earlier numbers
        // What it goes on from is told by its name
        let (mut aside, mut line) = (false, std::collections::BTreeSet::new());
        let first_own = self.held.range((self.log, first)..=(self.log, u64::MAX)).find_map(|((_, n), v)| Some((*n, v.iter().find(|h| h.own)?)));
        if let Some((n, h)) = first_own.filter(|x| x.0 > 0) {
            let head = |at: &Frontier| at.get(&self.log).filter(|x| x.count == n).map(|x| x.last);
            let counts = head(&whole.base.checkpoint.frontier).or_else(|| head(&whole.fold.applied)).or_else(|| whole.chosen(&self.log, n - 1).filter(|_| n <= count(&whole.fold.applied, &self.log)).map(|x| x.hash));
            aside = counts.is_some_and(|last| last != h.batch.prev);
            let mut prev = h.batch.prev;
            for at in (0..n).rev() {
                let Some(x) = self.held.get(&(self.log, at)).and_then(|v| v.iter().find(|x| x.hash == prev)) else { break };
                line.insert(at);
                prev = x.batch.prev;
            }
        }
        // but where its own were joined into what counts, it saw those
        let to = if aside && along.to == (from, 0) { (0, 0) } else { along.to };
        // a folder put back takes over from its later self what that had seen, also
        // where the batch itself is no longer to be had. What is not here was seen
        // only if one of these changes names it
        let knew = |n: u64, k: &Key, v: &crate::state::Value| !k.kind.replaces() || v.at.log == self.log || self.held.contains_key(&(v.at.log, v.at.n)) || v.at.n < count(&under.frontier, &v.at.log) || named.get(&v.at).is_some_and(|first| *first <= n);
        for (n, h) in own() {
            // everything there now was seen when this was written
            // its own counts only before `from`, or as these changes made it:
            // past there a copy of this device may have written
            // its own there is the same cell: another copy may have written another
            // thing at that place
            let seen = |k: &Key, v: &[crate::state::Value]| v.iter().all(|v| (v.at.log != self.log && v.at.n < h.batch.saw(&v.at.log) && read(n, k, v)) || (v.at.log == self.log && ((v.at.n < from && !aside) || (v.at.n, v.at.index) < to || (v.at.n <= n && (!aside || v.at.n >= first || line.contains(&v.at.n)) && self.held.get(&(self.log, v.at.n)).is_some_and(|mine| mine.iter().any(|m| m.own && m.batch.num == v.num && self.ops(&self.log, v.at.n, m).get(v.at.index as usize).is_some_and(|o| in_cell(o, k) && (o.kind == Kind::Counter || o.value.as_ref() == Some(&v.bytes)))))))));
            let before = if n == first { skip as u32 } else { 0 };
            for (index, mut op) in (before..).zip(left(n, h)) {
                let key = Key { table: op.table.as_str().into(), record: op.record, field: op.field.as_str().into(), member: op.member.clone(), kind: op.kind };
                let out = taken.get(&crate::batch::OpRef { log: self.log, n, index }).is_some_and(|by| by.iter().any(|o| in_cell(o, &key)));
                if op.value.is_some() && out {
                    // a member of a set is the same whoever wrote it; of
                    // another value it is not told whether that one was seen
                    if !alone(n, h) || op.kind != Kind::Member {
                        unsure.push(op);
                    }
                    continue;
                }
                // another part of the counter is written whole each time
                if op.kind == Kind::Counter && op.member == self.log {
                    let total = op.value.as_deref().and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes);
                    let until = *untils.entry(key.clone()).or_insert_with(|| until(&key).map(|(shown, last)| (shown, last.unwrap_or_else(|| self.own_total(&op, first, skip)))));
                    if until.is_some_and(|(shown, _)| op.time <= shown) {
                        op.value = Some(total.saturating_sub(self.own_total(&op, first, skip)).to_le_bytes().to_vec());
                        doubtful.insert(key, op);
                        continue;
                    }
                    let (counted, sure) = match until {
                        Some((_, counted)) => (counted, true),
                        None if folded => counts(&key),
                        None => (self.own_total(&op, first, skip), true),
                    };
                    op.value = Some(total.saturating_sub(counted).to_le_bytes().to_vec());
                    if !sure {
                        unsure.push(op);
                        continue;
                    }
                }
                let record = now.record(&op.table, &op.record);
                let exists = !record.is_empty() || created.contains(&(op.table.clone(), op.record));
                let deleted_unseen = record.iter().any(|(k, v)| &*k.field == DELETED && !seen(k, v));
                // its own count, where what of it counts is known, adds to any
                let adds = along.known && op.kind == Kind::Counter && op.member == self.log;
                if exists && !deleted_unseen && (adds || now.get(&key).is_none_or(|v| seen(&key, &v) && v.iter().all(|v| knew(n, &key, v)))) {
                    safe.push(op);
                } else if !(exists && !deleted_unseen && op.kind != Kind::Counter && now.get(&key).is_some_and(|v| v.last().is_some_and(|v| Some(&v.bytes) == op.value.as_ref()))) {
                    // what is shown there already is no question
                    unsure.push(op);
                }
            }
        }
        // one question for each count: what was added since, where that is asked
        // about too, is asked about with it
        let amount = |o: &Op| o.value.as_deref().and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes);
        for op in doubtful.into_values().filter(|o| amount(o) > 0) {
            let same = |o: &&mut Op| o.kind == op.kind && o.table == op.table && o.record == op.record && o.field == op.field && o.member == op.member;
            match unsure.iter_mut().rev().find(same) {
                Some(last) => last.value = Some(amount(last).saturating_add(amount(&op)).to_le_bytes().to_vec()),
                None => unsure.push(op),
            }
        }
        (!self.failed.load(Ordering::Relaxed)).then_some((safe, unsure))
    }
}

/// Whether a change is one to this cell
fn in_cell(o: &Op, k: &Key) -> bool {
    o.kind == k.kind && o.table == *k.table && o.record == k.record && o.field == *k.field && o.member == k.member
}

/// How far what counts of a log goes along with what its writer holds of it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Along {
    /// the first batch held that does not count
    pub from: u64,
    /// how many of its changes do all the same
    pub skip: usize,
    /// up to where in what counts, by batch and change, it is the same
    pub to: (u64, u32),
    /// whether that is all that counts of it: otherwise more may
    pub known: bool,
}

/// A damaged journal made whole from what in it proves itself
pub struct Cleaned {
    pub journal: Vec<u8>,
    /// the stretches no entry could be read from, as (from, length)
    pub passed: Vec<(usize, usize)>,
    /// whole entries whose batch does not open: each with its sealed bytes
    pub unopened: Vec<(LogId, u64, Vec<u8>)>,
    /// the settled checkpoint's entry was whole and did not open
    pub base_unopened: Option<Vec<u8>>,
    /// no settled checkpoint could be kept
    pub no_base: bool,
}

pub fn clean<S: Seal>(journal: &[u8], seal: &S, pages: &Arc<dyn PageStore>) -> Cleaned {
    let (found, passed) = salvage(journal);
    let mut out = Cleaned { journal: Vec::new(), passed, unopened: Vec::new(), base_unopened: None, no_base: true };
    let (mut base, mut batches) = (Vec::new(), Vec::new());
    for (kind, body) in found {
        match kind {
            // one whose pages are lacking is as good as one that does not open
            E_BASE => match seal.open_local(body).as_deref().and_then(read_base).filter(|b| b.checkpoint.cells(&seal.list_keys(), pages).is_some()) {
                Some(_) => {
                    out.no_base = false;
                    base = frame(E_BASE, body);
                }
                None => out.base_unopened = Some(body.to_vec()),
            },
            E_BATCH | E_OWN => {
                let mut r = Reader(body);
                let (Some(log), Some(n)) = (r.array::<16>(), r.varint()) else { continue };
                if seal.open(&log, n, r.0).as_deref().and_then(Batch::decode).is_some_and(|b| b.log == log && b.n == n) {
                    batches.extend_from_slice(&frame(kind, body));
                } else {
                    out.unopened.push((log, n, r.0.to_vec()));
                }
            }
            // a checkpoint being agreed is on the boxes
            _ => {}
        }
    }
    out.journal = [base, batches].concat();
    out
}

/// Gives changes their writer's time; one that repeats another keeps that one's
pub fn stamp_time(ops: &mut [Op], time: u64) {
    ops.iter_mut().filter(|o| o.first().is_none()).for_each(|o| o.time = time);
}

/// About what a change takes in a batch
fn size_of_op(o: &Op) -> usize {
    256 + o.member.len() + o.value.as_ref().map_or(0, Vec::len) + o.replaces.len() * 32
}

/// A plain write of one field
pub fn set(table: &str, record: [u8; 16], field: &str, kind: Kind, member: &[u8], value: Option<&[u8]>) -> Op {
    Op { table: table.into(), record, field: field.into(), member: member.to_vec(), kind, time: 0, creates: false, value: value.map(<[u8]>::to_vec), replaces: Vec::new(), extra: None }
}

fn write_acks(base: &Base) -> Writer {
    let mut w = Writer::default();
    w.varint(base.acks.len() as u64);
    for (log, a) in &base.acks {
        w.raw(log);
        w.varint(a.n);
        w.bytes(&a.sealed);
    }
    w
}

/// The agreements, and what follows them
fn read_acks(body: &[u8]) -> Option<(BTreeMap<LogId, Agreed>, &[u8])> {
    let mut r = Reader(body);
    let mut acks = BTreeMap::new();
    for _ in 0..r.count(18)? {
        let log = r.array()?;
        acks.insert(log, Agreed { n: r.varint()?, sealed: r.bytes()?.to_vec() });
    }
    Some((acks, r.0))
}

/// Which checkpoint a [`Replica::settled_head`] is of
pub fn head_id(head: &[u8]) -> Option<Hash> {
    Checkpoint::decode_manifest(read_acks(head)?.1).map(|c| c.id())
}

fn write_base(base: &Base) -> Vec<u8> {
    let mut w = write_acks(base);
    w.raw(&base.checkpoint.manifest());
    w.0
}

fn read_base(body: &[u8]) -> Option<Base> {
    let (acks, rest) = read_acks(body)?;
    let checkpoint = Checkpoint::decode_manifest(rest)?;
    Some(Base { id: Some(checkpoint.id()), checkpoint, acks })
}
