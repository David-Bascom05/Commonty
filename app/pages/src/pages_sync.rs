// Pages over storage: what goes out and what comes in, and what is kept on
// this device so no edit is lost (docs/design/pages.md, Storage and sync).
//
// - Every edit is saved through core before the window's call returns
//   (app/device/src/saves.rs, `grow`): one object holds everything typed in a
//   document until core sends it, a moment after the typing pauses, and the
//   next edit begins the next object. A save that fails leaves everything as
//   it was, and the next one saves the same range.
// - This device keeps a copy of every document to open from (`state`), and
//   with it how far its own edits are saved for certain. An object newer than
//   the copy is read again, so a crash loses none.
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
use commonty_app_device::saves::{NotSaved, Outcome, Stamp};
use commonty_pages_core::layout;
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
    /// An object that may grow until it is sent (core's saves, `grow`): on
    /// this device's disk once the outcome is told
    fn grow(&mut self, path: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved>;
    fn delete(&mut self, _path: &str) -> Result<(), String> {
        Err("not supported".into())
    }
    /// this device's signature, made where its key is kept
    fn sign(&self, message: &[u8]) -> [u8; 64];
    fn device(&self) -> DeviceKey;
    /// the account's device lists, link by link
    fn chain(&self) -> Chain;
    /// A file of this device's own, sealed to its key and on disk before this
    /// returns: its copy of the documents
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// What `keep` kept: None when nothing was; an error when something is there that cannot be read,
    /// which says whether that may pass or the file is damaged
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, KeptError>;
    /// A kept file this device cannot read, moved to a name of its own so nothing is written over
    /// it; the name it now has
    fn set_aside(&mut self, _name: &str) -> Result<String, String> {
        Err("not supported".into())
    }
    /// A kept file that is not needed any more
    fn drop_kept(&mut self, name: &str);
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

// An object of this device's not known to be sent: it holds a document's
// changes from `from` on
struct Growing {
    seq: u64,
    from: i32,
    stamp: Option<Stamp>,
    bytes: u64,
}

/// One save under way: what `Pages::ended` is told with how it ended
pub struct Saving {
    doc: DocId,
    seq: u64,
    to: i32,
    outcome: Outcome,
}

impl Saving {
    /// Waits for the disk
    pub fn wait(&self) -> Result<(), NotSaved> {
        self.outcome.recv().unwrap_or_else(|_| Err(NotSaved::Refused("the save was not finished".into())))
    }
}

/// Everything about syncing that Pages remembers
#[derive(Default)]
pub struct Syncing {
    // this device's changes in each document that are saved, on this
    // device's disk or in storage
    pushed: HashMap<DocId, i32>,
    // the object each document's edits go into now
    growing: HashMap<DocId, Growing>,
    // the copy of the documents kept here lacks something
    stale: bool,
    // edits a build before core's saves kept in a file of its own, read back
    // from it and to be saved
    old_journal: bool,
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
// what a build before core's saves kept its edits in: read, never written
const JOURNAL: &str = "journal";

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

    /// Whether there is no page at all
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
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

    /// After the window's edit: what changed is given to core's saves. Each
    /// is on this device's disk when it says so (`Saving::wait`, with the
    /// documents free for other calls), and `ended` hears it
    pub fn after_edit(&mut self, o: &mut dyn Objects) -> Result<Vec<Saving>, String> {
        let mut ids = std::mem::take(&mut self.touched);
        ids.sort();
        ids.dedup();
        let mut out = vec![];
        let mut failed = Ok(());
        for id in ids {
            match self.save_edits(o, id) {
                Ok(s) => out.extend(s),
                // still to be saved: with the next edit, or the next sync
                Err(e) => { self.touched.push(id); failed = Err(e); }
            }
        }
        failed.map(|_| out)
    }

    // a document's edits since what is saved, as this device's object of it
    fn save_edits(&mut self, o: &mut dyn Objects, id: DocId) -> Result<Option<Saving>, String> {
        let saved = self.sync.pushed.get(&id).copied().unwrap_or(0);
        let Some(d) = self.doc_ref(&id) else { return Ok(None) };
        let Some(mut new) = d.peek_since(saved).map_err(err)? else { return Ok(None) };
        let mut grows = self.sync.growing.contains_key(&id);
        if let Some(whole) = self.sync.growing.get(&id).and_then(|g| d.peek_since(g.from).transpose()).transpose().map_err(err)? {
            // too large for one object together: a new one from what is saved
            grows = whole.1.len() <= MAX_UPDATE;
            if grows { new = whole; }
        }
        let ((to, body), me) = (new, o.device());
        let mut g = self.sync.growing.remove(&id).filter(|_| grows)
            .unwrap_or_else(|| Growing { seq: self.sync.own_seq.get(&id).copied().unwrap_or(0) + 1, from: saved, stamp: None, bytes: 0 });
        let signed = update::seal_with(id, self.kind_of(&id), g.seq, o.chain().position(), &body, me, &|m| o.sign(m));
        let packed = update::pack(&signed, &body);
        let path = object_path(&id, &me, g.seq);
        let size = packed.len() as u64;
        let (stamp, outcome) = o.grow(&path, packed, g.stamp).map_err(|e| e.to_string())?;
        let c = self.sync.since.entry(id).or_default();
        c.0 += g.stamp.is_none() as usize;
        c.1 += size.saturating_sub(g.bytes);
        let seq = g.seq;
        (g.stamp, g.bytes) = (Some(stamp), size);
        self.sync.own_seq.insert(id, seq);
        self.sync.seen.insert(path);
        self.sync.growing.insert(id, g);
        self.sync.stale = true;
        Ok(Some(Saving { doc: id, seq, to, outcome }))
    }

    /// How a save ended. True when its edits are still to be saved: the
    /// object had been sent and grows no more, so they go into the next one,
    /// with the `after_edit` the caller now does
    pub fn ended(&mut self, s: &Saving, how: &Result<(), NotSaved>) -> bool {
        match how {
            Ok(()) => {
                let p = self.sync.pushed.entry(s.doc).or_insert(0);
                *p = (*p).max(s.to);
                return false;
            }
            Err(e) if Pages::goes_on(e) => {
                if self.sync.growing.get(&s.doc).is_some_and(|g| g.seq == s.seq) { self.sync.growing.remove(&s.doc); }
            }
            Err(_) => {}
        }
        self.touched.push(s.doc);
        how.as_ref().is_err_and(Pages::goes_on)
    }

    /// Whether an object refused with `e` is followed by the next one, rather
    /// than the save having failed
    pub fn goes_on(e: &NotSaved) -> bool {
        matches!(e, NotSaved::Sent | NotSaved::Changed)
    }

    /// Everything of this device's that is not saved yet, saved: what an
    /// edit's own save left. A failure leaves every range as it was
    pub fn left(&mut self, o: &mut dyn Objects) -> Result<Vec<Saving>, String> {
        self.touched = self.all_ids();
        self.after_edit(o)
    }

    /// `left`, waited for here; how many objects it took
    pub fn push(&mut self, o: &mut dyn Objects) -> Result<usize, String> {
        let mut n = 0;
        let mut saving = self.left(o)?;
        while !saving.is_empty() {
            let mut again = false;
            for s in std::mem::take(&mut saving) {
                let how = s.wait();
                if self.ended(&s, &how) { again = true } else { how.map_err(|e| e.to_string())?; n += 1; }
            }
            if again { saving = self.after_edit(o)?; }
        }
        self.tidy(o)?;
        Ok(n)
    }

    /// Snapshots that are due, what they cover deleted, and this device's
    /// copy of the documents written if it lacks something
    pub fn tidy(&mut self, o: &mut dyn Objects) -> Result<(), String> {
        let compacted = self.compact(o);
        if self.sync.stale { self.save(o)?; }
        compacted
    }

    /// The objects `pull` will read, to be read before it with the documents
    /// free for other calls
    pub fn wanted(&self, o: &dyn Objects) -> Vec<String> {
        let now = self.context(&o.chain());
        o.list(ROOT).into_iter().filter(|p| self.wants(p, &now)).collect()
    }

    // not taken yet, and not refused before with nothing changed that it could wait on
    fn wants(&self, path: &String, now: &(u64, Vec<u8>)) -> bool {
        !self.sync.seen.contains(path) && self.sync.refused_at.get(path).is_none_or(|c| c != now)
    }

    /// Snapshots where a document has grown past the design's limits or a
    /// device that wrote in it has been removed; covered update objects of
    /// this device's that are thirty days old go
    fn compact(&mut self, o: &mut dyn Objects) -> Result<(), String> {
        let me = o.device();
        let at = o.chain().position();
        for id in self.all_ids() {
            let (count, bytes) = self.sync.since.get(&id).copied().unwrap_or((0, 0));
            if !(self.sync.snapshot_due.contains(&id) || layout::should_compact(count, bytes)) { continue; }
            let Some(d) = self.doc_ref(&id) else { continue };
            let mut body = d.snapshot().map_err(err)?;
            if body.len() > MAX_UPDATE { body = d.shallow().map_err(err)?; }
            if body.len() > MAX_UPDATE { continue; }
            let n = self.sync.snap_seq.get(&id).copied().unwrap_or(0) + 1;
            let signed = update::seal_with(id, self.kind_of(&id), n, at, &body, me, &|m| o.sign(m));
            let path = snapshot_path(&id, &me, n);
            o.put(&path, &update::pack(&signed, &body))?;
            self.sync.seen.insert(path);
            self.sync.snap_seq.insert(id, n);
            // what is typed from here on is not in it: a new object's
            self.sync.growing.remove(&id);
            self.sync.stale = true;
            self.sync.snaps.entry(id).or_default().push((n, self.sync.own_seq.get(&id).copied().unwrap_or(0)));
            self.sync.since.insert(id, (0, 0));
            self.sync.snapshot_due.remove(&id);
            let chain = o.chain();
            for w in self.sync.writers.get(&id).cloned().unwrap_or_default() {
                if chain.revoked_at(&w).is_some() { self.sync.snapped.insert((id, w)); }
            }
        }
        // the update objects of this device's that an old enough snapshot covers
        for (id, list) in self.sync.snaps.clone() {
            for (n, covered) in list {
                let old = o.age_secs(&snapshot_path(&id, &me, n)).is_some_and(|a| layout::may_delete_covered(0, a.saturating_mul(1000)));
                if !old { continue; }
                let from = self.sync.deleted_upto.get(&id).copied().unwrap_or(0);
                for seq in from + 1..=covered {
                    if o.delete(&object_path(&id, &me, seq)).is_err() { break; }
                    self.sync.deleted_upto.insert(id, seq);
                    self.sync.stale = true;
                }
            }
        }
        Ok(())
    }

    /// Other devices' updates and snapshots (and this device's own, on a
    /// fresh start), each checked before it is taken; one that fails is left
    /// out, counted in `refused`, and never read again. Returns how many
    /// were taken
    pub fn pull(&mut self, o: &dyn Objects) -> Result<usize, String> {
        let chain = o.chain();
        let side = sidebar_id(PRIVATE);
        let me = o.device();
        let ctx_start = self.context(&chain);
        // an account whose device list is not made yet: what this device wrote itself is its own
        let alone = Chain { start: chain.start, links: vec![vec![me]] };
        let listed = o.list(ROOT);
        // a number of this device's is never used twice, whether the object can be read or not
        for (d, w, v, s) in listed.iter().filter(|p| !self.sync.seen.contains(*p)).filter_map(|p| parse_path(p)) {
            if v == me {
                let last = if w == Put::Update { self.sync.own_seq.entry(d) } else { self.sync.snap_seq.entry(d) }.or_insert(0);
                *last = (*last).max(s);
            }
        }
        let mut found: Vec<(DocId, Put, DeviceKey, u64, String)> = listed.into_iter()
            .filter(|p| self.wants(p, &ctx_start))
            .filter_map(|p| parse_path(&p).map(|(d, w, v, s)| (d, w, v, s, p)))
            .collect();
        // the sidebar first (it says what each other document is), snapshots
        // before the updates after them
        found.sort_by(|a, b| ((a.0 != side), &a.0, (a.1 == Put::Update), &a.2, a.3).cmp(&((b.0 != side), &b.0, (b.1 == Put::Update), &b.2, b.3)));
        let mut fresh: Vec<DocId> = vec![];
        // the sidebar read back from storage, not one this device already holds (with edits of its own to send)
        let side_is_new = !self.sidebars.contains_key(PRIVATE);
        let mut taken = 0;
        // a second pass: what was refused for want of the page list or the account, which this
        // pull itself may have brought, is tried again once
        for pass in 0..2 {
            if pass == 1 {
                let now = self.context(&chain);
                found = o.list(ROOT).into_iter()
                    .filter(|p| !self.sync.seen.contains(p) && self.sync.refused_at.get(p).is_some_and(|c| *c != now))
                    .filter_map(|p| parse_path(&p).map(|(d, w, v, s)| (d, w, v, s, p)))
                    .collect();
                found.sort_by(|a, b| ((a.0 != side), &a.0, (a.1 == Put::Update), &a.2, a.3).cmp(&((b.0 != side), &b.0, (b.1 == Put::Update), &b.2, b.3)));
                if found.is_empty() { break; }
            }
            for (id, what, dev, seq, path) in std::mem::take(&mut found) {
                // an object that cannot be read now is asked for again next time, and said
                let bytes = match o.get(&path) {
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
                    update::check(&signed, &id, kind, body, &Read { peers: &peers, creates_pages: false }, if dev == me && chain.links.is_empty() { &alone } else { &chain }, ledger).map_err(|r| format!("refused ({r:?})"))?;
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
                // this device's own, from before a crash or a lock: saved up to there
                if let Some((from, to)) = commonty_pages_engine::range_of(&body, doc.peer()) {
                    let p = self.sync.pushed.entry(id).or_insert(0);
                    if from <= *p && dev == me { *p = (*p).max(to); }
                }
                self.sync.stale = true;
                self.sync.seen.insert(path.clone());
                self.sync.refused_at.remove(&path);
                if what == Put::Update {
                    self.sync.ledgers.entry(id).or_default().took(&signed.header);
                    self.sync.writers.entry(id).or_default().insert(dev);
                } else {
                    self.sync.snap_ledgers.entry(id).or_default().took(&signed.header);
                    self.sync.snap_writers.entry(id).or_default().insert(dev);
                }
                taken += 1;
            }
        }
        // a document read back from this device's own objects has nothing of
        // its own to send: what it holds was already written
        let mut back = fresh;
        if side_is_new && self.sidebars.contains_key(PRIVATE) { back.push(side); }
        for id in back {
            if let Some(c) = self.doc_ref(&id).map(|d| d.own_counter()) {
                let p = self.sync.pushed.entry(id).or_insert(0);
                *p = (*p).max(c);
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

    /// Every document whole, written to this device: what Pages opens from
    pub fn save(&mut self, o: &mut dyn Objects) -> Result<(), String> {
        let s = self.saved(&o.device())?;
        o.keep(STATE, &serde_json::to_vec(&s).map_err(err)?)?;
        self.sync.stale = false;
        // its edits are in the documents just written, which say what is saved of them
        if std::mem::take(&mut self.sync.old_journal) { o.drop_kept(JOURNAL); }
        Ok(())
    }

    fn saved(&self, me: &DeviceKey) -> Result<Saved, String> {
        let mut s = Saved::default();
        for (k, d) in &self.sidebars { s.sidebars.push((k.clone(), b64(&d.snapshot().map_err(err)?))); }
        for (i, d) in &self.pages { s.pages.push((hex(i), b64(&d.snapshot().map_err(err)?))); }
        // an object that may still wait on this device is not said to be sent: whoever opens this
        // reads it again, and a build that does not know core's saves sends its edits itself
        let open = &self.sync.growing;
        s.pushed = self.sync.pushed.iter().map(|(i, c)| (hex(i), open.get(i).map_or(*c, |g| g.from))).collect();
        s.own_seq = self.sync.own_seq.iter().map(|(i, c)| (hex(i), open.get(i).map_or(*c, |g| g.seq - 1))).collect();
        let waiting: HashSet<String> = open.iter().map(|(i, g)| object_path(i, me, g.seq)).collect();
        s.seen = self.sync.seen.iter().filter(|p| !waiting.contains(*p)).cloned().collect();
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
    /// what was written, then the edits of a journal from before core's saves.
    /// `pull` brings what is newer. False when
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
        for (i, c) in &s.pushed { self.sync.pushed.insert(id(i)?, *c); }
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
            // an edit of a document the state does not hold yet: the document begins here
            if id != sidebar_id(PRIVATE) && !self.pages.contains_key(&id) { self.pages.insert(id, Doc::new(id, &self.device).map_err(err)?); }
            if let Some(d) = if id == sidebar_id(PRIVATE) { self.sidebar(PRIVATE).ok() } else { self.pages.get_mut(&id) } {
                d.import(&body).map_err(err)?;
            }
        }
        (self.sync.old_journal, self.sync.stale) = (true, true);
        Ok(())
    }
}
