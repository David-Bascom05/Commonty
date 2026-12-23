// Pages over storage: what goes out and what comes in, and what is kept on
// this device so no edit is lost (docs/design/pages.md, Storage and sync).
//
// - Every edit is journaled on this device at once (a sealed local file the
//   app writes before the window's call returns), so a failed save, a lock
//   or a crash loses none.
// - Edits go to storage in batches: one object holds everything typed since
//   the last flush, flushed after two idle seconds, at most ten seconds
//   apart while typing, and when asked (a sync, a lock). A flush that fails
//   leaves everything as it was, and the next one sends the same range.
// - A document with more than 200 of this device's objects (or 1 MB of them)
//   is compacted: a snapshot object, whose covered update objects this
//   device deletes thirty days later.
// - Objects are taken only after their check, which asks the account's own
//   chain: a device is listed at a position, or was removed after it. What
//   a device wrote while it was listed stays (this device holds it, and a
//   snapshot by a device that is listed carries it to devices that start
//   later); what it writes after removal is refused
use super::*;
use commonty_pages_core::access::{Kind, Level};
use commonty_pages_core::layout::{self, Flusher};
use commonty_pages_core::update::{self, Ledger, Read, Record, MAX_UPDATE};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet};

/// Where Pages keeps its documents: update objects and snapshots, each
/// device writing under its own name so no two devices write one path
pub const ROOT: &str = ".commonty/pages/";

/// The account's chain of device lists, as the update check needs it: the
/// devices each link lists, and where the chain starts (a checkpoint hides
/// the links before it)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    pub start: u64,
    pub links: Vec<Vec<DeviceKey>>,
}

impl Chain {
    /// The newest position: what a device writing now claims
    pub fn position(&self) -> u64 {
        self.start + self.links.len() as u64
    }
    fn index(&self, at: u64) -> Option<usize> {
        let last = self.links.len().checked_sub(1)?;
        Some((at.saturating_sub(self.start) as usize).min(last))
    }
    /// Whether the link at position `at` lists the device
    pub fn listed_at(&self, d: &DeviceKey, at: u64) -> bool {
        self.index(at).is_some_and(|i| self.links[i].contains(d))
    }
    /// The position of the link that no longer lists a device it once did
    pub fn revoked_at(&self, d: &DeviceKey) -> Option<u64> {
        if self.links.last().is_none_or(|l| l.contains(d)) { return None; }
        let last = self.links.iter().rposition(|l| l.contains(d))?;
        Some(self.start + last as u64 + 1)
    }
}

impl Record for Chain {
    fn level_at(&self, device: &DeviceKey, at: u64) -> Option<(Level, Kind)> {
        self.listed_at(device, at).then_some((Level::Full, Kind::Person))
    }
    fn revoked_at(&self, device: &DeviceKey) -> Option<u64> {
        Chain::revoked_at(self, device)
    }
    fn now_at(&self) -> u64 {
        self.position()
    }
}

/// Why a kept file could not be read
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptError {
    /// The read itself failed (too many open files, a scanner holding the file, a disk that answers late):
    /// it may pass, and the file is left exactly where it is
    Passing(String),
    /// Its bytes were read and do not open with this device's key: damaged, and set aside
    Damaged(String),
}

/// One write (or deletion) of a sync, made ready while the pages are held and run without them
pub struct Step {
    path: String,
    // the object's bytes; none for a deletion
    bytes: Option<Vec<u8>>,
    after: After,
}

enum After {
    Pushed { id: DocId, to: i32, seq: u64, len: u64 },
    Snapshot { id: DocId, n: u64, covered: u64, revoked: Vec<DeviceKey> },
    Deleted { id: DocId, seq: u64 },
}

/// What runs a closure on the pages, holding them while it does (and not at all when there are none)
pub type Holder<'a> = dyn Fn(&mut dyn FnMut(&mut Pages)) + 'a;

/// A sync that holds the pages only while it works on them, never while it waits for storage: `with` runs a
/// closure on the pages (the app's lock, a test's cell) and does not call it when there are no pages (locked).
/// What this device wrote goes out, what the others wrote comes in, what this device wrote since goes out
pub fn sync_unlocked(with: &Holder<'_>, o: &mut dyn Objects) -> Result<(), String> {
    fn held<R>(with: &Holder<'_>, f: impl FnOnce(&mut Pages) -> R) -> Result<R, String> {
        let (mut f, mut out) = (Some(f), None);
        with(&mut |p| { if let Some(f) = f.take() { out = Some(f(p)); } });
        out.ok_or_else(|| "locked".to_string())
    }
    fn push_all(with: &Holder<'_>, o: &mut dyn Objects) -> Result<(), String> {
        let steps = held(with, |p| p.plan_push(&*o))?;
        for step in &steps {
            run_step(step, o)?;
            held(with, |p| p.done(step))?;
        }
        let mut failed: Result<(), String> = Ok(());
        let mut stuck: HashSet<DocId> = HashSet::new();
        for step in held(with, |p| p.plan_compact(&*o))? {
            if let After::Deleted { id, .. } = &step.after {
                if stuck.contains(id) { continue; }
            }
            match run_step(&step, o) {
                Ok(()) => held(with, |p| p.done(&step))?,
                Err(e) => match &step.after {
                    After::Deleted { id, .. } => { stuck.insert(*id); }
                    _ => { failed = Err(e); break; }
                },
            }
        }
        held(with, |p| p.finish_push(o, failed))?
    }
    push_all(with, o)?;
    held(with, |p| p.pull_begin(&*o))?;
    for pass in 0..2 {
        let wanted = held(with, |p| p.pull_wanted(&*o, pass))?;
        if wanted.is_empty() && pass == 1 { break; }
        let got = wanted.into_iter().map(|p| { let b = o.get(&p); (p, b) }).collect();
        held(with, |p| p.pull_apply(&*o, got))??;
    }
    held(with, |p| p.pull_end(&*o))??;
    push_all(with, o)
}

/// A step written to storage (or deleted): the only part of a sync that waits for the network, and it holds
/// no pages
pub fn run_step(step: &Step, o: &mut dyn Objects) -> Result<(), String> {
    match &step.bytes {
        Some(b) => o.put(&step.path, b),
        None => o.delete(&step.path),
    }
}

/// What Pages needs of storage and of this device (the app's client and key
/// store; a map in the tests)
pub trait Objects {
    /// every object path under `prefix`
    fn list(&self, prefix: &str) -> Vec<String>;
    /// seconds since the object was stored, when known
    fn age_secs(&self, _path: &str) -> Option<u64> {
        None
    }
    fn get(&self, path: &str) -> Result<Vec<u8>, String>;
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete(&mut self, _path: &str) -> Result<(), String> {
        Err("not supported".into())
    }
    /// this device's signature, made where its key is kept
    fn sign(&self, message: &[u8]) -> [u8; 64];
    fn device(&self) -> DeviceKey;
    /// the account's device lists, link by link
    fn chain(&self) -> Chain;
    /// A file of this device's own, sealed to its key and on disk before this
    /// returns; what is kept so an edit survives a failed save, a lock and a crash
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// What `keep` kept: None when nothing was; an error when something is there that cannot be read,
    /// which says whether that may pass or the file is damaged
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, KeptError>;
    /// A kept file this device cannot read, moved to a name of its own so nothing is written over
    /// it; the name it now has
    fn set_aside(&mut self, _name: &str) -> Result<String, String> {
        Err("not supported".into())
    }
}

// the end of an object's path, enough to find it
fn short(path: &str) -> String {
    let n = path.len().saturating_sub(60);
    path[n..].to_string()
}

fn what_is(w: Put) -> &'static str {
    match w { Put::Update => "an update", Put::Snapshot => "a snapshot" }
}

fn dev_hex(d: &DeviceKey) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex32(s: &str) -> Option<DeviceKey> {
    if s.len() != 64 || !s.is_ascii() { return None; }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub(super) fn object_path(doc: &DocId, device: &DeviceKey, seq: u64) -> String {
    format!("{ROOT}{}/u/{}/{seq:016}", hex(doc), dev_hex(device))
}

pub(super) fn snapshot_path(doc: &DocId, device: &DeviceKey, n: u64) -> String {
    format!("{ROOT}{}/s/{}/{n:016}", hex(doc), dev_hex(device))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Put {
    Update,
    Snapshot,
}

// ".commonty/pages/<doc>/u/<device>/<seq>" (or `/s/`) taken apart
pub(super) fn parse_path(path: &str) -> Option<(DocId, Put, DeviceKey, u64)> {
    let rest = path.strip_prefix(ROOT)?;
    let mut it = rest.split('/');
    let doc = unhex(it.next()?)?;
    let what = match it.next()? {
        "u" => Put::Update,
        "s" => Put::Snapshot,
        _ => return None,
    };
    let device = unhex32(it.next()?)?;
    let seq = it.next()?;
    if it.next().is_some() || seq.len() != 16 {
        return None;
    }
    Some((doc, what, device, seq.parse().ok()?))
}

/// Everything about syncing that Pages remembers
struct Pulling {
    ctx_start: (u64, Vec<u8>),
    fresh: Vec<DocId>,
    side_is_new: bool,
    taken: usize,
}

#[derive(Default)]
pub struct Syncing {
    // this device's changes in each document that are in storage, and journaled
    pushed: HashMap<DocId, i32>,
    journaled: HashMap<DocId, i32>,
    // edits kept on this device and not yet in storage
    journal: Vec<(DocId, Vec<u8>)>,
    flusher: Flusher,
    // what has been taken from the boxes' objects, and refused
    ledgers: HashMap<DocId, Ledger>,
    snap_ledgers: HashMap<DocId, Ledger>,
    pub(super) seen: HashSet<String>,
    refused: usize,
    own_seq: HashMap<DocId, u64>,
    // devices whose updates were taken in each document
    writers: HashMap<DocId, HashSet<DeviceKey>>,
    snap_writers: HashMap<DocId, HashSet<DeviceKey>>,
    // compaction: objects and bytes written since this device's last snapshot
    since: HashMap<DocId, (usize, u64)>,
    snap_seq: HashMap<DocId, u64>,
    // (snapshot number, own updates it covers) and how far deletion has got
    snaps: HashMap<DocId, Vec<(u64, u64)>>,
    deleted_upto: HashMap<DocId, u64>,
    snapshot_due: HashSet<DocId>,
    snapped: HashSet<(DocId, DeviceKey)>,
    // what could not be read or was refused, newest last, to be said
    problems: Vec<String>,
    // how many objects from other devices the pulls have taken in: the window asks this (and only this) to know
    // whether the open page may have changed
    remote: u64,
    // a pull in steps, between its first and its last
    pulling: Option<Pulling>,
    // objects refused, with where the list of pages and the account stood: tried again
    // once either has changed, never marked seen
    refused_at: HashMap<String, (u64, Vec<u8>)>,
    // kept files this build could not read, set aside: said to the person, newest last
    unreadable: Vec<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    sidebars: Vec<(String, String)>,
    pages: Vec<(String, String)>,
    pushed: Vec<(String, i32)>,
    own_seq: Vec<(String, u64)>,
    seen: Vec<String>,
    // (document, device, last position, last number) for updates and for snapshots
    ledgers: Vec<(String, String, u64, u64)>,
    snap_ledgers: Vec<(String, String, u64, u64)>,
    writers: Vec<(String, Vec<String>)>,
    since: Vec<(String, (usize, u64))>,
    snap_seq: Vec<(String, u64)>,
    snaps: Vec<(String, Vec<(u64, u64)>)>,
    deleted_upto: Vec<(String, u64)>,
    snapped: Vec<(String, String)>,
    resume: Option<bool>,
    shortcuts: Option<bool>,
    last: Option<String>,
    refused: usize,
    // the kind of state this is: 0 before the first pull took a restored list for one read from storage
    #[serde(default)]
    repair: u8,
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}
fn unb64(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD.decode(s).map_err(err)
}

const STATE: &str = "state";
const JOURNAL: &str = "journal";
// a journal this large is folded into the state instead of rewritten again
const JOURNAL_MOST: usize = 1 << 20;

impl Pages {
    pub(super) fn doc_ref(&self, id: &DocId) -> Option<&Doc> {
        self.sidebars.values().find(|d| d.id() == *id).or_else(|| self.pages.get(id))
    }


    pub(super) fn all_ids(&self) -> Vec<DocId> {
        let mut v: Vec<DocId> = self.sidebars.values().map(|d| d.id()).chain(self.pages.keys().copied()).collect();
        v.sort();
        v
    }

    // where the list of pages and the account stand: what a refusal for want of either waits on
    fn context(&self, chain: &Chain) -> (u64, Vec<u8>) {
        (chain.position(), self.sidebars.get(PRIVATE).map(|d| d.version()).unwrap_or_default())
    }

    pub fn refused(&self) -> usize {
        self.sync.refused
    }

    /// What pull could not read or refused, newest last (at most 50): which
    /// object and why, for the window to show and the log to hold
    pub fn problems(&self) -> &[String] {
        &self.sync.problems
    }

    fn problem(&mut self, what: String) {
        eprintln!("pages: {what}");
        if !self.sync.problems.contains(&what) {
            self.sync.problems.push(what);
            let over = self.sync.problems.len().saturating_sub(50);
            self.sync.problems.drain(..over);
        }
    }

    /// Edits made since they were last journaled, kept as updates in the
    /// journal (memory): the next `after_edit` or `push` makes them durable
    fn journal_touched(&mut self) {
        let mut ids = std::mem::take(&mut self.touched);
        ids.sort();
        ids.dedup();
        for id in ids {
            let from = self.sync.journaled.get(&id).copied().unwrap_or(0);
            if let Some(Ok(Some((to, bytes)))) = self.doc_ref(&id).map(|d| d.peek_since(from)) {
                self.sync.journal.push((id, bytes));
                self.sync.journaled.insert(id, to);
            }
        }
    }

    /// After the window's edit: made durable on this device before the call returns
    pub fn after_edit(&mut self, o: &mut dyn Objects, now_ms: u64) -> Result<(), String> {
        self.journal_touched();
        self.sync.flusher.edited(now_ms);
        self.save(o, self.journal_size() > JOURNAL_MOST)
    }

    fn journal_size(&self) -> usize {
        self.sync.journal.iter().map(|(_, b)| b.len()).sum()
    }

    /// Writes to storage when a flush is due (two idle seconds, ten while
    /// typing) or `force`d (a sync, a lock, the page closing)
    pub fn flush_if_due(&mut self, o: &mut dyn Objects, now_ms: u64, force: bool) -> Result<usize, String> {
        self.journal_touched();
        let behind = self.all_ids().iter().any(|id| self.doc_ref(id).is_some_and(|d| d.own_counter() > self.sync.pushed.get(id).copied().unwrap_or(0)));
        if !behind { return Ok(0); }
        if force || self.sync.flusher.due(now_ms) { self.push(o) } else { Ok(0) }
    }

    /// This device's changes since the last flush, one object for each
    /// document that has any. A failure leaves every range as it was
    pub fn push(&mut self, o: &mut dyn Objects) -> Result<usize, String> {
        let steps = self.plan_push(o);
        let mut n = 0;
        for step in &steps {
            run_step(step, o)?;
            self.done(step);
            n += 1;
        }
        let compacted = self.compact_all(o);
        self.finish_push(o, compacted)?;
        Ok(n)
    }

    // the snapshots and deletions due, written and applied one by one; the first failure is kept for after the save
    fn compact_all(&mut self, o: &mut dyn Objects) -> Result<(), String> {
        let mut failed: Result<(), String> = Ok(());
        let mut stuck: HashSet<DocId> = HashSet::new();
        for step in self.plan_compact(o) {
            if let After::Deleted { id, .. } = &step.after {
                if stuck.contains(id) { continue; }
            }
            match run_step(&step, o) {
                Ok(()) => self.done(&step),
                Err(e) => match &step.after {
                    After::Deleted { id, .. } => { stuck.insert(*id); }
                    _ => { failed = Err(e); break; }
                },
            }
        }
        failed
    }

    /// What this device has to write for its changes since the last flush: an object for each document that has
    /// any, signed and packed, ready to be written without the pages held (`run_step`, then `done` for each that went)
    pub fn plan_push(&mut self, o: &dyn Objects) -> Vec<Step> {
        self.journal_touched();
        let me = o.device();
        let at = o.chain().position();
        let mut out = vec![];
        for id in self.all_ids() {
            let from = self.sync.pushed.get(&id).copied().unwrap_or(0);
            let Some(Ok(Some((to, body)))) = self.doc_ref(&id).map(|d| d.peek_since(from)) else { continue };
            let seq = self.sync.own_seq.get(&id).copied().unwrap_or(0) + 1;
            let signed = update::seal_with(id, self.kind_of(&id), seq, at, &body, me, &|m| o.sign(m));
            let packed = update::pack(&signed, &body);
            out.push(Step { path: object_path(&id, &me, seq), after: After::Pushed { id, to, seq, len: packed.len() as u64 }, bytes: Some(packed) });
        }
        out
    }

    /// A step that went (its object written, or deleted): what this device now knows
    pub fn done(&mut self, step: &Step) {
        match &step.after {
            After::Pushed { id, to, seq, len } => {
                self.sync.pushed.insert(*id, *to);
                self.sync.own_seq.insert(*id, *seq);
                self.sync.seen.insert(step.path.clone());
                let c = self.sync.since.entry(*id).or_default();
                c.0 += 1;
                c.1 += len;
            }
            After::Snapshot { id, n, covered, revoked } => {
                self.sync.seen.insert(step.path.clone());
                self.sync.snap_seq.insert(*id, *n);
                self.sync.snaps.entry(*id).or_default().push((*n, *covered));
                self.sync.since.insert(*id, (0, 0));
                self.sync.snapshot_due.remove(id);
                for w in revoked { self.sync.snapped.insert((*id, *w)); }
            }
            After::Deleted { id, seq } => { self.sync.deleted_upto.insert(*id, *seq); }
        }
    }

    /// After a push's objects were written: the flush is over, and every document is kept whole on this device
    /// (`compacted`: what the snapshots' writing said, returned once that is kept)
    pub fn finish_push(&mut self, o: &mut dyn Objects, compacted: Result<(), String>) -> Result<(), String> {
        self.sync.flusher.flushed();
        self.sync.journal.clear();
        self.save(o, true)?;
        compacted
    }

    /// Snapshots where a document has grown past the design's limits or a
    /// device that wrote in it has been removed; covered update objects of
    /// this device's that are thirty days old go
    pub fn plan_compact(&mut self, o: &dyn Objects) -> Vec<Step> {
        let me = o.device();
        let at = o.chain().position();
        let chain = o.chain();
        let mut out = vec![];
        for id in self.all_ids() {
            let (count, bytes) = self.sync.since.get(&id).copied().unwrap_or((0, 0));
            if !(self.sync.snapshot_due.contains(&id) || layout::should_compact(count, bytes)) { continue; }
            let Some(d) = self.doc_ref(&id) else { continue };
            let Ok(mut body) = d.snapshot() else { continue };
            if body.len() > MAX_UPDATE { let Ok(b) = d.shallow() else { continue }; body = b; }
            if body.len() > MAX_UPDATE { continue; }
            let n = self.sync.snap_seq.get(&id).copied().unwrap_or(0) + 1;
            let signed = update::seal_with(id, self.kind_of(&id), n, at, &body, me, &|m| o.sign(m));
            let revoked = self.sync.writers.get(&id).cloned().unwrap_or_default().into_iter().filter(|w| chain.revoked_at(w).is_some()).collect();
            let covered = self.sync.own_seq.get(&id).copied().unwrap_or(0);
            out.push(Step { path: snapshot_path(&id, &me, n), after: After::Snapshot { id, n, covered, revoked }, bytes: Some(update::pack(&signed, &body)) });
        }
        // the update objects of this device's that an old enough snapshot covers
        for (id, list) in self.sync.snaps.clone() {
            for (n, covered) in list {
                let old = o.age_secs(&snapshot_path(&id, &me, n)).is_some_and(|a| layout::may_delete_covered(0, a.saturating_mul(1000)));
                if !old { continue; }
                let from = self.sync.deleted_upto.get(&id).copied().unwrap_or(0);
                for seq in from + 1..=covered {
                    out.push(Step { path: object_path(&id, &me, seq), after: After::Deleted { id, seq }, bytes: None });
                }
            }
        }
        out
    }

    /// Other devices' updates and snapshots (and this device's own, on a
    /// fresh start), each checked before it is taken; one that fails is left
    /// out, counted in `refused`, and never read again. Returns how many
    /// were taken
    /// How many objects from other devices have been taken in since this opened: a counter, nothing is read
    pub fn remote(&self) -> u64 {
        self.sync.remote
    }

    /// Other devices' updates and snapshots (and this device's own, on a
    /// fresh start), each checked before it is taken; one that fails is left
    /// out, counted in `refused`, and never read again. Returns how many
    /// were taken. Done at once, for a caller that holds the pages while it
    /// does it; a sync that must not hold them over storage's answers does
    /// the same in steps (`pull_begin`, `pull_wanted`, `pull_apply`, `pull_end`)
    pub fn pull(&mut self, o: &dyn Objects) -> Result<usize, String> {
        self.pull_begin(o);
        for pass in 0..2 {
            let wanted = self.pull_wanted(o, pass);
            if wanted.is_empty() && pass == 1 { break; }
            let got = wanted.into_iter().map(|p| { let b = o.get(&p); (p, b) }).collect();
            self.pull_apply(o, got)?;
        }
        self.pull_end(o)
    }

    /// The first step of a pull in steps: what the pull starts from
    pub fn pull_begin(&mut self, o: &dyn Objects) {
        let ctx_start = self.context(&o.chain());
        // the sidebar read back from storage, not one this device already holds (with edits of its own to send)
        let side_is_new = !self.sidebars.contains_key(PRIVATE);
        self.sync.pulling = Some(Pulling { ctx_start, fresh: vec![], side_is_new, taken: 0 });
    }

    /// The objects to ask storage for in `pass` (0, then 1 for what was refused for want of the page list or
    /// the account, which the first pass may have brought): their paths, the sidebar first, snapshots before the
    /// updates after them. Reads this device's own memory and the catalog, never an object
    pub fn pull_wanted(&self, o: &dyn Objects, pass: usize) -> Vec<String> {
        let Some(st) = &self.sync.pulling else { return vec![] };
        let side = sidebar_id(PRIVATE);
        let chain = o.chain();
        let now = self.context(&chain);
        let mut found: Vec<(DocId, Put, DeviceKey, u64, String)> = o.list(ROOT).into_iter()
            .filter(|p| !self.sync.seen.contains(p))
            .filter(|p| match self.sync.refused_at.get(p) {
                // refused before and nothing it could wait on has changed: not asked again
                Some(c) => if pass == 0 { *c != st.ctx_start } else { *c != now },
                None => pass == 0,
            })
            .filter_map(|p| parse_path(&p).map(|(d, w, v, s)| (d, w, v, s, p)))
            .collect();
        found.sort_by(|a, b| ((a.0 != side), &a.0, (a.1 == Put::Update), &a.2, a.3).cmp(&((b.0 != side), &b.0, (b.1 == Put::Update), &b.2, b.3)));
        found.into_iter().map(|f| f.4).collect()
    }

    /// What storage answered for `pull_wanted`'s paths, each checked and taken or refused. CPU and memory only
    pub fn pull_apply(&mut self, o: &dyn Objects, got: Vec<(String, Result<Vec<u8>, String>)>) -> Result<(), String> {
        let chain = o.chain();
        let me = o.device();
        let mut taken = 0;
        let mut fresh: Vec<DocId> = vec![];
        for (path, got) in got {
            let Some((id, what, dev, seq)) = parse_path(&path) else { continue };
                // an object that cannot be read now is asked for again next time, and said
                let bytes = match got {
                    Ok(b) => b,
                    Err(e) => {
                        self.sync.seen.remove(&path);
                        self.problem(format!("could not read {} ({}): {e}", short(&path), what_is(what)));
                        continue;
                    }
                };
                let kind = self.kind_of(&id);
                let checked = (|| -> Result<(update::Signed, Vec<u8>), String> {
                    let (signed, body) = update::unpack(&bytes).map_err(|_| "not a Pages object (its header is missing or wrong)".to_string())?;
                    if signed.header.device != dev || signed.header.seq != seq { return Err("its header does not match its name".into()); }
                    let peers = if what == Put::Update { commonty_pages_engine::inspect(body).map_err(|e| format!("unreadable update ({e})"))?.peers } else { vec![] };
                    let ledger = if what == Put::Update { self.sync.ledgers.entry(id).or_default() } else { self.sync.snap_ledgers.entry(id).or_default() };
                    update::check(&signed, &id, kind, body, &Read { peers: &peers, creates_pages: false }, &chain, ledger).map_err(|r| format!("refused ({r:?})"))?;
                    Ok((signed, body.to_vec()))
                })();
                let (signed, body) = match checked {
                    Ok(x) => x,
                    Err(why) => {
                        self.sync.refused += 1;
                        let at = self.context(&chain);
                        self.sync.refused_at.insert(path.clone(), at);
                        self.problem(format!("{} ({}) {why}", short(&path), what_is(what)));
                        continue;
                    }
                };
                let created = !self.pages.contains_key(&id) && kind != DocKind::Sidebar;
                let doc = if kind == DocKind::Sidebar { self.sidebar(PRIVATE).ok() } else {
                    if created { self.pages.insert(id, Doc::new(id, &self.device).map_err(err)?); fresh.push(id); }
                    self.pages.get_mut(&id)
                };
                let Some(doc) = doc else { continue };
                if let Err(e) = doc.import(&body) {
                    self.sync.refused += 1;
                    let at = self.context(&chain);
                    self.sync.refused_at.insert(path.clone(), at);
                    self.problem(format!("{} ({}) the engine took none of it ({e})", short(&path), what_is(what)));
                    continue;
                }
                self.sync.seen.insert(path.clone());
                self.sync.remote += 1;
                self.sync.refused_at.remove(&path);
                if what == Put::Update {
                    self.sync.ledgers.entry(id).or_default().took(&signed.header);
                    self.sync.writers.entry(id).or_default().insert(dev);
                    if dev == me { let s = self.sync.own_seq.entry(id).or_insert(0); *s = (*s).max(seq); }
                } else {
                    self.sync.snap_ledgers.entry(id).or_default().took(&signed.header);
                    self.sync.snap_writers.entry(id).or_default().insert(dev);
                    if dev == me { let s = self.sync.snap_seq.entry(id).or_insert(0); *s = (*s).max(seq); }
                }
                taken += 1;
        }
        if let Some(st) = self.sync.pulling.as_mut() {
            st.taken += taken;
            st.fresh.extend(fresh);
        }
        Ok(())
    }

    /// The last step: what a document read back from this device's own objects settles, and the snapshots due
    pub fn pull_end(&mut self, o: &dyn Objects) -> Result<usize, String> {
        let chain = o.chain();
        let side = sidebar_id(PRIVATE);
        let Some(st) = self.sync.pulling.take() else { return Ok(0) };
        let (fresh, side_is_new, taken) = (st.fresh, st.side_is_new, st.taken);
        // a document read back from this device's own objects has nothing of
        // its own to send: what it holds was already written
        let mut back = fresh;
        if side_is_new && self.sidebars.contains_key(PRIVATE) { back.push(side); }
        for id in back {
            if let Some(c) = self.doc_ref(&id).map(|d| d.own_counter()) {
                let p = self.sync.pushed.entry(id).or_insert(0);
                *p = (*p).max(c);
                let j = self.sync.journaled.entry(id).or_insert(0);
                *j = (*j).max(c);
            }
        }
        // a device that wrote in a document and has been removed: this device
        // holds what it took, and writes it into a snapshot so a device that
        // starts later has it too
        for (id, ws) in self.sync.writers.clone() {
            if ws.iter().any(|w| chain.revoked_at(w).is_some() && !self.sync.snapped.contains(&(id, *w))) {
                self.sync.snapshot_due.insert(id);
            }
        }
        Ok(taken)
    }

    // ---- what is kept on this device ----

    /// The journal and, when `full`, every document whole, written to this device
    pub fn save(&mut self, o: &mut dyn Objects, full: bool) -> Result<(), String> {
        if full {
            let s = self.saved()?;
            o.keep(STATE, &serde_json::to_vec(&s).map_err(err)?)?;
            self.sync.journal.clear();
            o.keep(JOURNAL, b"[]")?;
        } else {
            let j: Vec<(String, String)> = self.sync.journal.iter().map(|(i, b)| (hex(i), b64(b))).collect();
            o.keep(JOURNAL, &serde_json::to_vec(&j).map_err(err)?)?;
        }
        Ok(())
    }

    fn saved(&self) -> Result<Saved, String> {
        let mut s = Saved::default();
        for (k, d) in &self.sidebars { s.sidebars.push((k.clone(), b64(&d.snapshot().map_err(err)?))); }
        for (i, d) in &self.pages { s.pages.push((hex(i), b64(&d.snapshot().map_err(err)?))); }
        s.pushed = self.sync.pushed.iter().map(|(i, c)| (hex(i), *c)).collect();
        s.own_seq = self.sync.own_seq.iter().map(|(i, c)| (hex(i), *c)).collect();
        s.seen = self.sync.seen.iter().cloned().collect();
        let rows = |l: &HashMap<DocId, Ledger>, w: &HashMap<DocId, HashSet<DeviceKey>>| -> Vec<(String, String, u64, u64)> {
            w.iter().flat_map(|(i, ds)| ds.iter().map(move |d| (i, d))).filter_map(|(i, d)| l.get(i).map(|l| (hex(i), dev_hex(d), l.last_at(d), l.last_seq(d)))).collect()
        };
        s.ledgers = rows(&self.sync.ledgers, &self.sync.writers);
        s.snap_ledgers = rows(&self.sync.snap_ledgers, &self.sync.snap_writers);
        s.writers = self.sync.writers.iter().map(|(i, w)| (hex(i), w.iter().map(dev_hex).collect())).collect();
        s.since = self.sync.since.iter().map(|(i, c)| (hex(i), *c)).collect();
        s.snap_seq = self.sync.snap_seq.iter().map(|(i, c)| (hex(i), *c)).collect();
        s.snaps = self.sync.snaps.iter().map(|(i, c)| (hex(i), c.clone())).collect();
        s.deleted_upto = self.sync.deleted_upto.iter().map(|(i, c)| (hex(i), *c)).collect();
        s.snapped = self.sync.snapped.iter().map(|(i, d)| (hex(i), dev_hex(d))).collect();
        s.resume = self.prefs.resume;
        s.shortcuts = self.prefs.shortcuts;
        s.last = self.last.clone();
        s.refused = self.sync.refused;
        s.repair = 1;
        Ok(s)
    }

    /// Reads back what `save` kept: the documents, what has been taken and
    /// what was written, then the journal's edits on top. False when
    /// nothing was kept
    pub fn restore(&mut self, o: &mut dyn Objects) -> Result<bool, String> {
        let state = self.read_kept(o, STATE)?;
        let journal = self.read_kept(o, JOURNAL)?;
        let mut found = false;
        if let Some(bytes) = state {
            // taken whole or not at all: a state that fails half way leaves nothing of itself behind
            let mut fresh = Pages::new(self.device);
            fresh.spaces = std::mem::take(&mut self.spaces);
            fresh.sync.unreadable = std::mem::take(&mut self.sync.unreadable);
            match fresh.apply_state(&bytes) {
                Ok(()) => { *self = fresh; found = true; }
                Err(e) => {
                    self.spaces = std::mem::take(&mut fresh.spaces);
                    self.sync.unreadable = std::mem::take(&mut fresh.sync.unreadable);
                    self.set_aside(o, STATE, &e)?;
                }
            }
        }
        if let Some(bytes) = journal {
            match self.apply_journal(&bytes) {
                Ok(()) => found = true,
                Err(e) => self.set_aside(o, JOURNAL, &e)?,
            }
        }
        Ok(found)
    }

    // a kept file read, or set aside when it is there and cannot be read
    fn read_kept(&mut self, o: &mut dyn Objects, name: &str) -> Result<Option<Vec<u8>>, String> {
        match o.kept(name) {
            Ok(b) => Ok(b),
            // an error that may pass is not a damaged file: nothing is moved, Pages stays closed and says why,
            // and the next try may read it
            Err(KeptError::Passing(e)) => Err(format!("what this device kept ({name}) cannot be read just now ({e}): Pages stays closed, the file is left where it is, try again in a moment")),
            Err(KeptError::Damaged(e)) => {
                self.set_aside(o, name, &e)?;
                Ok(None)
            }
        }
    }

    // What was kept and cannot be read is moved to a name of its own and never written over; said
    // to the person (`unreadable`). When it cannot even be moved, Pages is not opened at all: an
    // edit must not write over it
    fn set_aside(&mut self, o: &mut dyn Objects, name: &str, why: &str) -> Result<(), String> {
        let to = o.set_aside(name).map_err(|e| format!("what this device kept ({name}) cannot be read ({why}) and could not be set aside ({e}): Pages stays closed so nothing is written over it"))?;
        let said = format!("what this device kept ({name}) could not be read ({why}); it is kept aside as {to}");
        eprintln!("pages: {said}");
        self.sync.unreadable.push(said);
        Ok(())
    }

    /// What kept files could not be read and were set aside, for the window to say
    pub fn unreadable(&self) -> &[String] {
        &self.sync.unreadable
    }

    fn apply_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let s: Saved = serde_json::from_slice(bytes).map_err(err)?;
        for (k, b) in &s.sidebars {
            let d = Doc::load(sidebar_id(k), &self.device, &unb64(b)?).map_err(err)?;
            self.sidebars.insert(k.clone(), d);
        }
        for (i, b) in &s.pages {
            let id = unhex(i).ok_or("a kept page")?;
            self.pages.insert(id, Doc::load(id, &self.device, &unb64(b)?).map_err(err)?);
        }
        let id = |i: &String| unhex(i).ok_or_else(|| "a kept id".to_string());
        for (i, c) in &s.pushed { self.sync.pushed.insert(id(i)?, *c); self.sync.journaled.insert(id(i)?, *c); }
        for (i, c) in &s.own_seq { self.sync.own_seq.insert(id(i)?, *c); }
        self.sync.seen = s.seen.into_iter().collect();
        let header = |doc: DocId, device: DeviceKey, at: u64, seq: u64| update::Header { doc, kind: DocKind::Page, device, seq, at, body_len: 0, body_hash: [0; 32] };
        for (i, d, at, seq) in &s.ledgers { if let Some(d) = unhex32(d) { let id = id(i)?; self.sync.ledgers.entry(id).or_default().took(&header(id, d, *at, *seq)); } }
        for (i, d, at, seq) in &s.snap_ledgers { if let Some(d) = unhex32(d) { let id = id(i)?; self.sync.snap_ledgers.entry(id).or_default().took(&header(id, d, *at, *seq)); self.sync.snap_writers.entry(id).or_default().insert(d); } }
        for (i, ws) in &s.writers { self.sync.writers.insert(id(i)?, ws.iter().filter_map(|w| unhex32(w)).collect()); }
        for (i, c) in &s.since { self.sync.since.insert(id(i)?, *c); }
        for (i, c) in &s.snap_seq { self.sync.snap_seq.insert(id(i)?, *c); }
        for (i, c) in s.snaps { self.sync.snaps.insert(id(&i)?, c); }
        for (i, c) in &s.deleted_upto { self.sync.deleted_upto.insert(id(i)?, *c); }
        for (i, d) in &s.snapped { if let Some(d) = unhex32(d) { self.sync.snapped.insert((id(i)?, d)); } }
        self.prefs = Prefs { resume: s.resume, shortcuts: s.shortcuts };
        self.last = s.last;
        self.sync.refused = s.refused;
        // A state written before the first pull stopped guessing may say that edits were sent
        // which never left this device (the page list, read back from the disk, taken for one
        // read from storage). Nothing in it is believed to be sent: all of this device's changes go
        // again (what is there already is taken again without harm), and every object is read again
        if s.repair < 1 {
            self.sync.pushed.clear();
            self.sync.seen.clear();
        }
            Ok(())
    }

    fn apply_journal(&mut self, bytes: &[u8]) -> Result<(), String> {
        let j: Vec<(String, String)> = serde_json::from_slice(bytes).map_err(err)?;
        for (i, b) in j {
            let (id, body) = (unhex(&i).ok_or("a kept id")?, unb64(&b)?);
            // a journaled edit of a document the state does not hold yet: the document begins here
            if id != sidebar_id(PRIVATE) && !self.pages.contains_key(&id) { self.pages.insert(id, Doc::new(id, &self.device).map_err(err)?); }
            if let Some(d) = if id == sidebar_id(PRIVATE) { self.sidebar(PRIVATE).ok() } else { self.pages.get_mut(&id) } {
                d.import(&body).map_err(err)?;
            }
            self.sync.journal.push((id, body));
        }
        for id in self.all_ids() {
            if let Some(c) = self.doc_ref(&id).map(|d| d.own_counter()) { self.sync.journaled.insert(id, c); }
        }
        if !self.sync.journal.is_empty() { self.sync.flusher.edited(0); }
        Ok(())
    }
}
