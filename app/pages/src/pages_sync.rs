// Pages over storage: what goes out and what comes in, and what is kept on
// this device so no edit is lost (docs/design/pages.md, Storage and sync).
//
// - Every edit is in core's saves (app/device/src/saves.rs, `grow`) before
//   the window's call returns: one object holds everything typed in a
//   document until core sends it, two idle seconds after the last edit or
//   ten while typing, and the next edit begins the next one. A save that
//   fails leaves everything as it was, and the next one saves the same range.
// - Beside it, at the same time, it is written to this device's own journal:
//   a second copy, to open from with no box to be had after core has let go
//   of what it sent.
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
    /// The devices it listed once and does not now
    pub fn removed(&self) -> HashSet<DeviceKey> {
        let last = self.links.last().map_or(&[][..], |l| l);
        self.links.iter().flatten().filter(|d| !last.contains(d)).copied().collect()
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
    /// An object still growing given to core's saves, typed on its last text:
    /// how it ends is told when it is on this device's disk. Refused with
    /// `Sent` once storage has it, as others read each once
    fn grow(&mut self, path: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved>;
    /// Which of `paths` storage does not have yet
    fn waiting(&mut self, paths: Vec<String>) -> HashSet<String>;
    fn delete(&mut self, _path: &str) -> Result<(), String> {
        Err("not supported".into())
    }
    /// this device's signature, made where its key is kept; all zeros once
    /// it is locked: what would carry that is not written
    fn sign(&self, message: &[u8]) -> [u8; 64];
    fn device(&self) -> DeviceKey;
    /// the account's device lists, link by link
    fn chain(&self) -> Chain;
    /// A file of this device's own, sealed to its key and on disk before this
    /// returns; what is kept so an edit survives a failed save, a lock and a crash
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
}

// an object as it is said: its document, the end of its device's key, its number
fn short(path: &str) -> String {
    let mut parts = path.rsplit('/');
    let (seq, dev, _, doc) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next(), parts.next().unwrap_or(""));
    format!("{doc}/{}/{seq}", &dev[dev.len().saturating_sub(8)..])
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

// the last number a name has room for
pub(super) const LAST: u64 = 9_999_999_999_999_999;

// How far ahead of what this device has of its own a name can be one it wrote:
// an object of a document begins two seconds after the one before it at the
// soonest, so this many are most of a year without a pause. A name further on
// is damaged or senseless: no number follows it and no edit waits for it
pub(super) const AHEAD: u64 = 1 << 24;

const LOCKED: &str = "locked";
const NO_SIGNATURE: [u8; 64] = [0; 64];

/// An object sealed after the lock, whose key signs no more: never written,
/// as no device would take it and what it covers would go
pub fn signed_now(bytes: &[u8]) -> Result<(), String> {
    if update::unpack(bytes).is_ok_and(|(s, _)| s.sig == NO_SIGNATURE) { Err(LOCKED.into()) } else { Ok(()) }
}

fn not_kept(e: impl std::fmt::Display) -> String {
    format!("its disk does not take it ({e}). Free some space before you lock or close the app: until then what you typed is only in this window")
}

// not an object that `dev` signed for this document under this number
fn not_signed(bytes: &[u8], id: &DocId, dev: &DeviceKey, seq: u64) -> bool {
    update::unpack(bytes).map_or(true, |(s, _)| s.header.device != *dev || s.header.seq != seq || update::signed_by_its_device(&s, id).is_err())
}

// The object a document's edits go into now: this device's changes from
// `from` on, which it holds up to `Syncing::pushed`
struct Growing {
    seq: u64,
    from: i32,
    stamp: Option<Stamp>,
    bytes: u64,
}

// an object on its way to the disk, with the changes in it up to `to`
struct Saving {
    id: DocId,
    path: String,
    seq: u64,
    from: i32,
    to: i32,
    bytes: u64,
    // whether it held some already
    more: bool,
    told: Result<(Stamp, Outcome), NotSaved>,
}

/// Everything about syncing that Pages remembers
#[derive(Default)]
pub struct Syncing {
    // this device's changes in each document that are in core's saves or in
    // storage, and journaled
    pushed: HashMap<DocId, i32>,
    growing: HashMap<DocId, Growing>,
    // documents with an edit whose save failed
    unsaved: Vec<DocId>,
    journaled: HashMap<DocId, i32>,
    // what the documents have been given since they were last kept whole, this
    // device's edits and the others' changes: an edit is kept with what it
    // builds on
    journal: Vec<(DocId, Vec<u8>)>,
    // objects the engine has no place for yet (one before them is not here),
    // with how far their document stood: asked for again once that changes
    waits: HashMap<String, Vec<u8>>,
    // how much of the journal only waits, and the documents with something
    // waiting that is not in it
    waiting: usize,
    loose: HashSet<DocId>,
    // snapshots that were listed and not to be read, so that a later one of
    // the same device may have been taken before them
    missed: HashSet<String>,
    // refused objects that this device did not sign, also under its name:
    // any device of the account can put one there. They hold no edit back
    foreign: HashSet<String>,
    // the highest listed name of this device's that cannot be read now
    named: HashMap<(DocId, bool), u64>,
    // whether storage's list was looked at for this device's own names since
    // the start and since a save that failed
    numbered: bool,
    // others' changes too many for the journal: no edit is kept before the
    // documents are whole
    base_unkept: bool,
    // the journal on the disk lacks something
    unkept: bool,
    // see `read_own_first`
    behind: bool,
    pub(super) said: Option<String>,
    // what has been taken from the boxes' objects, and refused
    ledgers: HashMap<DocId, Ledger>,
    snap_ledgers: HashMap<DocId, Ledger>,
    pub(super) seen: HashSet<String>,
    refused: usize,
    own_seq: HashMap<DocId, u64>,
    // the same as it was kept here, before this start read anything
    kept_seq: HashMap<DocId, u64>,
    // devices whose updates were taken in each document
    writers: HashMap<DocId, HashSet<DeviceKey>>,
    snap_writers: HashMap<DocId, HashSet<DeviceKey>>,
    // compaction: objects and bytes written since this device's last snapshot
    since: HashMap<DocId, (usize, u64)>,
    snap_seq: HashMap<DocId, u64>,
    // (snapshot number, own updates it covers) and how far deletion has got
    snaps: HashMap<DocId, Vec<(u64, u64)>>,
    deleted_upto: HashMap<DocId, u64>,
    pub(super) snapshot_due: HashSet<DocId>,
    // this device's snapshots that are nowhere any more (`number_on`)
    lost: HashMap<DocId, Vec<String>>,
    // how many changes of a removed device's this device's snapshots hold
    snapped_to: HashMap<(DocId, DeviceKey), i32>,
    // refused as too late, with what it brings: nothing to say once that has come another way
    late: HashMap<String, (DocId, Vec<u8>)>,
    // the account's position at which every document was looked at for those
    snapped_for: u64,
    // what could not be read or was refused, newest last, to be said
    problems: Vec<String>,
    // objects refused, with where the list of pages and the account stood: tried again
    // once either has changed, never marked seen
    refused_at: HashMap<String, (u64, Vec<u8>)>,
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
    #[serde(default)]
    missed: Vec<String>,
    #[serde(default)]
    snapped_to: Vec<(String, String, i32)>,
    resume: Option<bool>,
    shortcuts: Option<bool>,
    last: Option<String>,
    refused: usize,
    // the kind of state this is: 0 before the first pull took a restored list for one read from storage
    #[serde(default)]
    repair: u8,
    // written only once something was typed while edits waited
    #[serde(default, skip_serializing_if = "is_none_yet")]
    typed_to: u64,
}

fn is_none_yet(n: &u64) -> bool {
    *n == 0
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}
fn unb64(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD.decode(s).map_err(err)
}

pub(crate) const STATE: &str = "state";
pub(crate) const JOURNAL: &str = "journal";
// a journal this large is folded into the state instead of rewritten again
const JOURNAL_MOST: usize = 1 << 20;
// The most it holds while the disk has no room for those: it is written anew
// with every edit
const JOURNAL_FULL: usize = 8 << 20;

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

    /// The pages with text that has no place yet, then what pull could not
    /// read or refused, newest last (at most 50): which object and why, for
    /// the window to show and the log to hold
    pub fn problems(&self) -> Vec<String> {
        let mut docs: Vec<DocId> = self.sync.waits.keys().filter_map(|p| parse_path(p)).map(|f| f.0).collect();
        docs.sort();
        docs.dedup();
        docs.iter().map(|id| format!("{}: some of what was written builds on an earlier change that is not here, and is not shown until it is. It stays in your boxes", self.called(id)))
            .chain(self.sync.problems.iter().cloned()).collect()
    }

    // a document as the person knows it
    fn called(&self, id: &DocId) -> String {
        if *id == sidebar_id(PRIVATE) { return "The list of pages".into(); }
        let page = hex(id);
        match self.all_nodes().into_iter().find(|(_, n, _)| n.page == page) {
            Some((_, n, _)) if !n.title.is_empty() => format!("“{}”", n.title),
            _ => "A page without a title".into(),
        }
    }

    /// Why no edit is taken while `behind`
    pub fn why_behind(&self) -> String {
        let mine = |p: &String| parse_path(p).filter(|f| f.2 == self.device).map(|f| f.0);
        match self.sync.waits.keys().chain(self.sync.refused_at.keys()).filter(|p| !self.sync.foreign.contains(*p)).find_map(mine) {
            Some(id) => format!("{}: this device wrote something there that builds on a change which is not here. Until that is here, this device can show your pages but not change them. Your other devices can", self.called(&id)),
            None => "Pages reads your pages from your boxes first. Try again once they are connected".into(),
        }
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
        self.sync.unkept |= !self.touched.is_empty();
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

    /// After the window's edit: in core's saves, and in the journal, before
    /// the call returns
    pub fn after_edit(&mut self, o: &mut dyn Objects) -> Result<(), String> {
        let mut ids = std::mem::take(&mut self.sync.unsaved);
        ids.append(&mut self.touched.clone());
        self.journal_touched();
        // its own objects are read first (`read_own_first`)
        if self.sync.behind { return Ok(()); }
        if !self.sync.numbered { self.number_on(o); }
        self.sync.numbered = true;
        let begun = self.begin(o, ids);
        let kept = self.keep_edits(o);
        let next = self.end(o, begun)?.1;
        kept?;
        // an object is finished: the documents whole, and a short journal again
        if next {
            if let Err(e) = self.save(o, true) { eprintln!("pages: its copy of the documents is written later: {e}"); }
        }
        Ok(())
    }

    // Each document's edits that are not saved, given to core as this
    // device's object of it. None of a document that has none
    fn begin(&mut self, o: &mut dyn Objects, mut ids: Vec<DocId>) -> Vec<Saving> {
        ids.sort();
        ids.dedup();
        ids.into_iter().filter_map(|id| self.begin_one(o, id)).collect()
    }

    fn begin_one(&mut self, o: &mut dyn Objects, id: DocId) -> Option<Saving> {
        let saved = self.sync.pushed.get(&id).copied().unwrap_or(0);
        let doc = self.doc_ref(&id)?;
        if doc.own_counter() <= saved { return None; }
        // all of it again with what is new, while that is one object still
        let whole = self.sync.growing.get(&id).and_then(|g| doc.peek_since(g.from).ok().flatten()).filter(|w| w.1.len() <= MAX_UPDATE);
        let more = whole.is_some();
        let (to, body) = match whole.map_or_else(|| doc.peek_some(saved), |w| Ok(Some(w))) {
            Ok(x) => x?,
            Err(e) => { self.problem(format!("{} is not sent: {e}", hex(&id))); return None }
        };
        let me = o.device();
        let (seq, from, stamp) = match self.sync.growing.get(&id).filter(|_| more) {
            Some(g) => (g.seq, g.from, g.stamp),
            None => match self.next(&id, &me, Put::Update) {
                Some(n) => (n, saved, None),
                None => { self.problem(format!("{} is not sent: no number is left for it", hex(&id))); return None }
            },
        };
        let signed = update::seal_with(id, self.kind_of(&id), seq, o.chain().position(), &body, me, &|m| o.sign(m));
        let (path, packed) = (object_path(&id, &me, seq), update::pack(&signed, &body));
        let bytes = packed.len() as u64;
        let told = if signed.sig == NO_SIGNATURE { Err(NotSaved::Refused(LOCKED.into())) } else { o.grow(&path, packed, stamp) };
        Some(Saving { id, path, seq, from, to, bytes, more, told })
    }

    // Waits until each is on the disk; what did not fit, or came after its
    // object was sent, goes into the next. How many were saved, and whether
    // one had been sent
    fn end(&mut self, o: &mut dyn Objects, mut begun: Vec<Saving>) -> Result<(usize, bool), String> {
        let (mut n, mut next, mut failed) = (0, false, Ok(()));
        while let Some(s) = begun.pop() {
            let how = s.told.and_then(|(stamp, told)| told.recv().unwrap_or_else(|_| Err(NotSaved::Refused("not written".into()))).map(|_| stamp));
            match how {
                Ok(stamp) => {
                    let had = self.sync.growing.insert(s.id, Growing { seq: s.seq, from: s.from, stamp: Some(stamp), bytes: s.bytes }).filter(|g| g.seq == s.seq).map_or(0, |g| g.bytes);
                    self.sync.pushed.insert(s.id, s.to);
                    self.sync.own_seq.insert(s.id, s.seq);
                    self.sync.seen.insert(s.path);
                    let c = self.sync.since.entry(s.id).or_default();
                    c.0 += usize::from(!s.more);
                    c.1 += s.bytes.saturating_sub(had);
                    n += 1;
                }
                // storage has it, or another start of the app wrote that name
                Err(NotSaved::Sent | NotSaved::Changed) => {
                    next = true;
                    self.sync.growing.remove(&s.id);
                    if !s.more {
                        let last = self.sync.own_seq.entry(s.id).or_insert(0);
                        *last = (*last).max(s.seq);
                    }
                }
                Err(e) => {
                    self.sync.numbered = false;
                    self.sync.unsaved.push(s.id);
                    failed = Err(if e == NotSaved::Refused(LOCKED.into()) { LOCKED.into() } else { not_kept(e) });
                    continue;
                }
            }
            begun.extend(self.begin_one(o, s.id));
        }
        failed.map(|_| (n, next))
    }

    // The edits on this device's disk: in the journal, and with the whole
    // documents once it has grown. No room for those: in the journal all the
    // same, until it is full too
    fn keep_edits(&mut self, o: &mut dyn Objects) -> Result<(), String> {
        let size = self.journal_size();
        let whole = if size > JOURNAL_MOST || self.sync.base_unkept { self.save(o, true) } else { Err(String::new()) };
        let kept = match whole {
            Ok(()) => return Ok(()),
            Err(e) if size > JOURNAL_FULL || self.sync.base_unkept => Err(e),
            Err(_) => self.save(o, false),
        };
        kept.map_err(not_kept)
    }

    fn journal_size(&self) -> usize {
        self.sync.journal.iter().map(|(_, b)| b.len()).sum::<usize>().saturating_sub(self.sync.waiting)
    }

    /// This device's changes that are not saved yet, in an object for each
    /// document that has any, more where one would be too large. A failure
    /// leaves every range as it was. What goes out is in the journal or the
    /// documents here too and stays there: its next edits are numbered on
    /// from these, whether a box can be asked or not
    pub fn push(&mut self, o: &mut dyn Objects) -> Result<usize, String> {
        // its own objects are read first (`read_own_first`)
        if !self.caught_up(o) { return Ok(0); }
        self.give_all_back()?;
        self.free_pages()?;
        // a name listed is taken, also by a save that said no and by one the app
        // ended after: what follows goes under the next
        if !self.sync.numbered { self.number_on(o); }
        self.sync.numbered = false;
        // whatever is to be sent, also of a batch refused halfway
        self.touched = self.all_ids().into_iter().filter(|id| self.doc_ref(id).is_some_and(|d| d.own_counter() > self.sync.journaled.get(id).copied().unwrap_or(0))).collect();
        if !self.touched.is_empty() || self.sync.unkept {
            self.journal_touched();
            self.keep_edits(o)?;
        }
        let left = self.all_ids().into_iter().filter(|id| self.doc_ref(id).is_some_and(|d| d.own_counter() > self.sync.pushed.get(id).copied().unwrap_or(0))).collect();
        self.sync.unsaved.clear();
        let begun = self.begin(o, left);
        let (n, _) = self.end(o, begun)?;
        // the journal goes once the whole documents are on the disk (`save`)
        let compacted = self.compact(o);
        let me = o.device();
        let paths = self.sync.growing.iter().map(|(id, g)| object_path(id, &me, g.seq)).collect();
        let waiting = o.waiting(paths);
        self.sync.growing.retain(|id, g| waiting.contains(&object_path(id, &me, g.seq)));
        self.save(o, true)?;
        compacted?;
        self.sync.numbered = true;
        Ok(n)
    }

    /// Snapshots where a document has grown past the design's limits or a
    /// device that wrote in it has been removed; covered update objects of
    /// this device's that are thirty days old go
    fn compact(&mut self, o: &mut dyn Objects) -> Result<(), String> {
        let me = o.device();
        let removed: Vec<DeviceKey> = o.chain().removed().into_iter().collect();
        for id in self.all_ids() {
            let (count, bytes) = self.sync.since.get(&id).copied().unwrap_or((0, 0));
            // one of several lost: all of them again
            let lost = self.sync.lost.contains_key(&id);
            if lost { self.sync.snapped_to.retain(|(of, _), _| *of != id); }
            let grown = lost || layout::should_compact(count, bytes);
            if !(grown || self.sync.snapshot_due.contains(&id)) { continue; }
            let Some(d) = self.doc_ref(&id) else { continue };
            let mut of = removed.clone();
            if grown { of.push(me); }
            // its first history is not here: others write it
            let body = if d.shortened() { None } else { Some(d.snapshot().map_err(err)?) };
            let mut last = None;
            match body {
                None => {}
                Some(b) if b.len() <= MAX_UPDATE => {
                    if !of.contains(&me) { of.push(me); }
                    last = self.put_snapshot(o, &id, &b)?;
                    if last.is_none() { continue; }
                    for w in &of {
                        if let Some(c) = self.doc_ref(&id).map(|d| d.counter_of(w)).filter(|c| *c > 0) { self.sync.snapped_to.insert((id, *w), c); }
                    }
                }
                // too large for one object: what these devices have written since the
                // last time, in as many as it takes
                Some(_) => for w in &of {
                    while let Some((to, b)) = self.doc_ref(&id).map(|d| d.some_of(w, self.sync.snapped_to.get(&(id, *w)).copied().unwrap_or(0))).transpose().map_err(err)?.flatten() {
                        let Some(n) = self.put_snapshot(o, &id, &b)? else { break };
                        self.sync.snapped_to.insert((id, *w), to);
                        last = Some(n);
                    }
                },
            }
            if let Some(n) = last.filter(|_| of.contains(&me)) { self.sync.snaps.entry(id).or_default().push((n, self.sync.own_seq.get(&id).copied().unwrap_or(0))); }
            self.sync.since.insert(id, (0, 0));
            self.sync.snapshot_due.remove(&id);
            // noted as lost until then, whatever ends the app
            if last.is_some() { for p in self.sync.lost.remove(&id).unwrap_or_default() { self.sync.seen.remove(&p); } }
        }
        // the update objects of this device's that an old enough snapshot covers
        for (id, list) in self.sync.snaps.clone() {
            for (n, covered) in list {
                let old = o.age_secs(&snapshot_path(&id, &me, n)).is_some_and(|a| layout::may_delete_covered(0, a.saturating_mul(1000)));
                if !old { continue; }
                let from = self.sync.deleted_upto.get(&id).copied().unwrap_or(0);
                // the last one stays: a device that lost what it kept counts on from it
                if from + 1 >= covered { continue; }
                let mut names: Vec<_> = o.list(&format!("{ROOT}{}/u/{}/", hex(&id), dev_hex(&me))).into_iter().filter_map(|p| parse_path(&p).map(|f| (f.3, p))).filter(|f| f.0 > from && f.0 < covered).collect();
                names.sort();
                if names.iter().all(|(_, p)| o.delete(p).is_ok()) { self.sync.deleted_upto.insert(id, covered - 1); }
            }
        }
        Ok(())
    }

    // one object of a snapshot, under the next number
    fn put_snapshot(&mut self, o: &mut dyn Objects, id: &DocId, body: &[u8]) -> Result<Option<u64>, String> {
        let me = o.device();
        let Some(n) = self.next(id, &me, Put::Snapshot) else { return Ok(None) };
        let signed = update::seal_with(*id, self.kind_of(id), n, o.chain().position(), body, me, &|m| o.sign(m));
        let path = snapshot_path(id, &me, n);
        o.put(&path, &update::pack(&signed, body))?;
        self.sync.seen.insert(path);
        self.sync.snap_seq.insert(*id, n);
        Ok(Some(n))
    }

    /// What this device kept could not be read, and is told once: until its
    /// own objects are read from the boxes again nothing is written, as an
    /// edit made now would carry the number of one made before
    pub fn read_own_first(&mut self, said: Option<String>) {
        self.sync.behind = true;
        self.sync.said = said;
    }

    /// Told once, with the next drawing of the list
    pub fn say(&mut self, what: &str) {
        let before = self.sync.said.take().map_or(String::new(), |s| s + "\n");
        self.sync.said = Some(before + what);
    }

    /// Whether edits wait for `read_own_first`
    pub fn behind(&self) -> bool {
        self.sync.behind
    }

    /// Asked of the storage itself, which lists every object: whether all of
    /// this device's own are read
    pub fn caught_up(&mut self, o: &dyn Objects) -> bool {
        self.sync.behind = self.sync.behind && !self.own_unread(&o.list(ROOT)).is_empty();
        !self.sync.behind
    }

    /// The end of that wait, after a pull that could not read them: this
    /// device's own objects that cannot be had count as read, and are never
    /// read later, as edits may carry their numbers from here on. Not one that
    /// was read and waits for another device's change. Whether edits go on
    pub fn give_up(&mut self, o: &dyn Objects) -> bool {
        for ((id, update), names) in self.own_unread(&o.list(ROOT)) {
            for (seq, path) in names {
                if self.sync.waits.contains_key(&path) { continue; }
                let last = if update { self.sync.own_seq.entry(id) } else { self.sync.snap_seq.entry(id) }.or_insert(0);
                *last = (*last).max(seq);
                self.done_with(&path, if update { Put::Update } else { Put::Snapshot });
            }
        }
        self.caught_up(o)
    }

    // This device's own names in the list that are not read, by document and
    // whether they are updates, in order. None that is too far on (`AHEAD`),
    // and none it did not sign
    fn own_unread(&self, all: &[String]) -> HashMap<(DocId, bool), Vec<(u64, String)>> {
        let mut mine: HashMap<(DocId, bool), Vec<(u64, String)>> = HashMap::new();
        for path in all {
            if self.sync.seen.contains(path) || self.sync.foreign.contains(path) { continue; }
            if let Some((id, what, _, seq)) = parse_path(path).filter(|f| f.2 == self.device) { mine.entry((id, what == Put::Update)).or_default().push((seq, path.clone())); }
        }
        for ((id, update), names) in &mut mine {
            names.sort();
            let mut last = if *update { self.sync.own_seq.get(id) } else { self.sync.snap_seq.get(id) }.copied().unwrap_or(0);
            let far = names.iter().position(|(seq, _)| { let far = *seq > last.saturating_add(AHEAD); last = last.max(*seq); far });
            names.truncate(far.unwrap_or(names.len()));
        }
        mine.retain(|_, names| !names.is_empty());
        mine
    }

    // what a pull asks for, in its order
    fn not_taken(&self, o: &dyn Objects) -> Vec<(DocId, Put, DeviceKey, u64, String)> {
        let side = sidebar_id(PRIVATE);
        let now = self.context(&o.chain());
        let mut found: Vec<(DocId, Put, DeviceKey, u64, String)> = o.list(ROOT).into_iter()
            .filter(|p| !self.sync.seen.contains(p))
            // refused before and nothing it could wait on has changed: not asked again
            .filter(|p| self.sync.refused_at.get(p).is_none_or(|c| *c != now))
            .filter_map(|p| parse_path(&p).map(|(d, w, v, s)| (d, w, v, s, p)))
            .filter(|f| self.sync.waits.get(&f.4).is_none_or(|v| self.doc_ref(&f.0).is_none_or(|d| d.version() != *v)))
            .collect();
        // the sidebar first (it says what each other document is), snapshots
        // before the updates after them
        found.sort_by(|a, b| ((a.0 != side), &a.0, (a.1 == Put::Update), &a.2, a.3).cmp(&((b.0 != side), &b.0, (b.1 == Put::Update), &b.2, b.3)));
        found
    }

    /// The objects the next pull asks for, in its order: read beforehand,
    /// the pull itself waits on no box (`pages_boxes::Read`)
    pub fn unread(&self, o: &dyn Objects) -> Vec<String> {
        self.not_taken(o).into_iter().map(|f| f.4).collect()
    }

    // The number of an object of this device's is never used twice, whether
    // the object can be read now or not: the others read each name once. A
    // name with something in it that this device did not sign does not count
    fn number_on(&mut self, o: &dyn Objects) {
        let (me, all) = (o.device(), o.list(ROOT));
        // a snapshot noted as written that is in neither storage nor core's
        // saves was lost with those: it is written again
        if !all.is_empty() {
            let there: HashSet<&String> = all.iter().collect();
            let mut gone: Vec<(DocId, String)> = self.sync.seen.iter().filter(|p| !there.contains(p)).filter_map(|p| parse_path(p).filter(|f| f.2 == me && f.1 == Put::Snapshot).map(|f| (f.0, p.clone()))).collect();
            gone.sort();
            self.sync.lost.clear();
            for (id, path) in gone { self.sync.lost.entry(id).or_default().push(path); }
        }
        self.sync.named.clear();
        for (of, mut names) in self.own_unread(&all) {
            while let Some((seq, path)) = names.pop() {
                match o.get(&path) {
                    Ok(b) if not_signed(&b, &of.0, &me, seq) => { self.sync.foreign.insert(path); continue }
                    Ok(_) => {
                        let last = if of.1 { self.sync.own_seq.entry(of.0) } else { self.sync.snap_seq.entry(of.0) }.or_insert(0);
                        *last = (*last).max(seq);
                    }
                    Err(_) => { self.sync.named.insert(of, seq); }
                }
                break;
            }
        }
    }

    // whether more of this device's edits are here than its objects say
    fn unread_edits(&self, id: &DocId) -> bool {
        self.doc_ref(id).is_some_and(|d| d.own_counter() > self.sync.pushed.get(id).copied().unwrap_or(0))
    }

    // an object of its own is read: what is in it is saved
    fn own_read(&mut self, id: &DocId, seq: u64, bytes: &[u8]) {
        let last = self.sync.own_seq.entry(*id).or_insert(0);
        *last = (*last).max(seq);
        let peer = update::peer_id(&self.device, id);
        let Some((from, to)) = update::unpack(bytes).ok().and_then(|(_, body)| commonty_pages_engine::range_of(body, peer)) else { return };
        let saved = self.sync.pushed.entry(*id).or_insert(0);
        if from <= *saved { *saved = (*saved).max(to); }
    }

    /// After the first pull of a start: an object of its own that is newer
    /// than what was kept here, with edits that are not here at all. An edit
    /// made now would carry the number of one of those (`read_own_first`)
    pub fn own_missing(&self, o: &dyn Objects) -> bool {
        self.own_unread(&o.list(ROOT)).iter()
            .any(|((id, update), names)| *update && names.iter().any(|(seq, _)| *seq > self.sync.kept_seq.get(id).copied().unwrap_or(0)) && !self.unread_edits(id))
    }

    // the number for this device's next object of a document, None when there is none
    fn next(&self, id: &DocId, me: &DeviceKey, what: Put) -> Option<u64> {
        let update = what == Put::Update;
        let last = if update { self.sync.own_seq.get(id) } else { self.sync.snap_seq.get(id) }.max(self.sync.named.get(&(*id, update))).copied().unwrap_or(0);
        let path = |n| if update { object_path(id, me, n) } else { snapshot_path(id, me, n) };
        (last + 1..=LAST).find(|n| !self.sync.foreign.contains(&path(*n)))
    }

    // an object is done with: not asked for again, and what was said of it goes
    fn done_with(&mut self, path: &str, what: Put) {
        let said = format!("{} ({})", short(path), what_is(what));
        self.sync.problems.retain(|p| !p.contains(&said));
        self.sync.waits.remove(path);
        self.sync.missed.remove(path);
        self.sync.refused_at.remove(path);
        self.sync.seen.insert(path.to_string());
    }

    /// Other devices' updates and snapshots (and this device's own, on a
    /// fresh start), each checked before it is taken; one that fails is left
    /// out, counted in `refused`, and never read again. Returns how many
    /// were taken
    pub fn pull(&mut self, o: &dyn Objects) -> Result<usize, String> {
        let chain = o.chain();
        let side = sidebar_id(PRIVATE);
        let me = o.device();
        self.number_on(o);
        let mut found = self.not_taken(o);
        let mut fresh: Vec<DocId> = vec![];
        // the sidebar read back from storage, not one this device already holds (with edits of its own to send)
        let side_is_new = !self.sidebars.contains_key(PRIVATE);
        let mut taken = 0;
        let mut given = HashSet::new();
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
                    // its own, of which more is here than was read: it is in what this device kept
                    Err(_) if dev == me && what == Put::Update && self.unread_edits(&id) => continue,
                    Err(e) => {
                        self.sync.seen.remove(&path);
                        if what == Put::Snapshot { self.sync.missed.insert(path.clone()); }
                        self.problem(format!("could not read {} ({}): {e}", short(&path), what_is(what)));
                        // too far on to be its own (`AHEAD`), and for good: the numbers may come near it
                        if dev == me && !self.own_unread(&o.list(ROOT)).values().flatten().any(|n| n.1 == path) { self.sync.seen.insert(path); }
                        continue;
                    }
                };
                let kind = self.kind_of(&id);
                let mut old = None;
                let checked = (|| -> Result<(update::Signed, Vec<u8>), String> {
                    let (signed, body) = update::unpack(&bytes).map_err(|_| "not a Pages object (its header is missing or wrong)".to_string())?;
                    if signed.header.device != dev || signed.header.seq != seq { return Err("its header does not match its name".into()); }
                    let peers = if what == Put::Update { commonty_pages_engine::inspect(body).map_err(|e| format!("unreadable update ({e})"))?.peers } else { vec![] };
                    let ledger = if what == Put::Update { self.sync.ledgers.entry(id).or_default() } else { self.sync.snap_ledgers.entry(id).or_default() };
                    let missed = Ledger::default();
                    let ledger = if self.sync.missed.contains(&path) { &missed } else { &*ledger };
                    update::check(&signed, &id, kind, body, &Read { peers: &peers, creates_pages: false }, &chain, ledger).map_err(|r| {
                        if what == Put::Update && matches!(r, update::Refusal::Backdated | update::Refusal::AfterRevoke) { old = Some(body.to_vec()); }
                        format!("refused ({r:?})")
                    })?;
                    Ok((signed, body.to_vec()))
                })();
                // signed by its device, late, and nothing in it that is not here
                // (a snapshot or a later object brought it): read, not refused
                let late = old.map(|b| commonty_pages_engine::ends(&b).unwrap_or_default());
                if late.as_ref().is_some_and(|b| self.doc_ref(&id).is_some_and(|d| d.reaches(b))) {
                    self.done_with(&path, what);
                    if dev == me { self.own_read(&id, seq, &bytes); }
                    continue;
                }
                let (signed, body) = match checked {
                    Ok(x) => x,
                    Err(why) => {
                        self.sync.refused += 1;
                        if let Some(b) = late { self.sync.late.insert(path.clone(), (id, b)); }
                        let at = self.context(&chain);
                        self.sync.waits.remove(&path);
                        if not_signed(&bytes, &id, &dev, seq) { self.sync.foreign.insert(path.clone()); } else { self.sync.foreign.remove(&path); }
                        self.sync.refused_at.insert(path.clone(), at);
                        self.problem(format!("{} ({}) {why}", short(&path), what_is(what)));
                        continue;
                    }
                };
                self.part(&id)?;
                let created = !self.pages.contains_key(&id) && kind != DocKind::Sidebar;
                self.looked.insert(id, false);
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
                given.insert(id);
                let (waiting, at) = (doc.waiting(), doc.version());
                if !self.sync.waits.contains_key(&path) {
                    let (entry, size) = ((id, body), signed.header.body_len as usize);
                    if self.sync.journal.contains(&entry) {
                    } else if waiting && self.sync.waiting + size > JOURNAL_MOST {
                        self.sync.loose.insert(id);
                    } else if waiting || self.journal_size() <= JOURNAL_MOST {
                        if waiting { self.sync.waiting += size; }
                        self.sync.journal.push(entry);
                    } else { self.sync.base_unkept = true; }
                }
                // it may have made a place for one the journal has not
                if !waiting && self.sync.loose.contains(&id) { self.sync.base_unkept = true; }
                // changes before these are not here: not counted as read, and
                // checked anew once the document has moved on
                if waiting {
                    self.sync.waits.insert(path, at);
                    continue;
                }
                self.done_with(&path, what);
                if what == Put::Update {
                    self.sync.ledgers.entry(id).or_default().took(&signed.header);
                    self.sync.writers.entry(id).or_default().insert(dev);
                    if dev == me { self.own_read(&id, seq, &bytes); }
                } else {
                    self.sync.snap_ledgers.entry(id).or_default().took(&signed.header);
                    self.sync.snap_writers.entry(id).or_default().insert(dev);
                    if dev == me { let s = self.sync.snap_seq.entry(id).or_insert(0); *s = (*s).max(seq); }
                }
                taken += 1;
            }
        }
        let here: Vec<String> = self.sync.late.iter().filter(|(_, (id, b))| self.doc_ref(id).is_some_and(|d| d.reaches(b))).map(|(p, _)| p.clone()).collect();
        for p in here { self.sync.late.remove(&p); self.done_with(&p, Put::Update); }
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
        let removed = chain.removed();
        if self.sync.snapped_for != chain.position() { given.extend(self.all_ids()); }
        self.sync.snapped_for = chain.position();
        for id in given {
            let Some(d) = self.doc_ref(&id) else { continue };
            if removed.iter().any(|w| d.counter_of(w) > self.sync.snapped_to.get(&(id, *w)).copied().unwrap_or(0)) {
                self.sync.snapshot_due.insert(id);
            }
        }
        Ok(taken)
    }

    // ---- what is kept on this device ----

    /// The journal and, when `full`, every document whole, written to this device
    pub fn save(&mut self, o: &mut dyn Objects, full: bool) -> Result<(), String> {
        // nothing here that storage has not
        if self.sync.behind { return Ok(()); }
        if full {
            let s = self.saved()?;
            o.keep(STATE, &serde_json::to_vec(&s).map_err(err)?)?;
            self.sync.base_unkept = false;
            // changes that wait for others are in no document yet
            let mut journal = std::mem::take(&mut self.sync.journal);
            journal.retain(|(id, b)| self.doc_ref(id).is_some_and(|d| !d.holds(b).unwrap_or(true)));
            self.sync.journal = journal;
            self.sync.waiting = self.sync.journal.iter().map(|(_, b)| b.len()).sum();
            self.sync.loose.retain(|id| self.sync.waits.keys().any(|p| p.contains(&hex(id))));
        }
        let j: Vec<(String, String)> = self.sync.journal.iter().map(|(i, b)| (hex(i), b64(b))).collect();
        o.keep(JOURNAL, &serde_json::to_vec(&j).map_err(err)?)?;
        self.sync.unkept = false;
        Ok(())
    }

    fn saved(&self) -> Result<Saved, String> {
        let mut s = Saved::default();
        for (k, d) in &self.sidebars { s.sidebars.push((k.clone(), b64(&d.snapshot().map_err(err)?))); }
        for (i, d) in &self.pages { s.pages.push((hex(i), b64(&d.snapshot().map_err(err)?))); }
        // an object that core still has is not counted: it is read again, and a
        // build that knows no saves of core's sends what is in it itself
        s.pushed = self.sync.pushed.iter().map(|(i, c)| (hex(i), self.sync.growing.get(i).map_or(*c, |g| g.from))).collect();
        s.own_seq = self.sync.own_seq.iter().map(|(i, c)| (hex(i), *c)).collect();
        let growing: HashSet<String> = self.sync.growing.iter().map(|(i, g)| object_path(i, &self.device, g.seq)).collect();
        s.seen = self.sync.seen.iter().filter(|p| !growing.contains(*p)).cloned().collect();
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
        s.missed = self.sync.missed.iter().cloned().collect();
        s.snapped_to = self.sync.snapped_to.iter().map(|((i, d), c)| (hex(i), dev_hex(d), *c)).collect();
        s.resume = self.prefs.resume;
        s.shortcuts = self.prefs.shortcuts;
        s.last = self.last.clone();
        s.refused = self.sync.refused;
        s.repair = 3;
        s.typed_to = self.typed_to;
        Ok(s)
    }

    /// Reads back what `save` kept: the documents, what has been taken and
    /// what was written, then the journal's edits on top. False when
    /// nothing was kept
    pub fn restore(&mut self, o: &dyn Objects) -> Result<bool, String> {
        self.restore_from(o.kept(STATE)?, o.kept(JOURNAL)?)
    }

    /// The same, of files read already
    pub fn restore_from(&mut self, state: Option<Vec<u8>>, journal: Option<Vec<u8>>) -> Result<bool, String> {
        if state.is_none() && journal.is_none() { return Ok(false); }
        if let Some(bytes) = state {
            let s: Saved = serde_json::from_slice(&bytes).map_err(err)?;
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
            self.sync.kept_seq = self.sync.own_seq.clone();
            self.sync.seen = s.seen.into_iter().collect();
            let header = |doc: DocId, device: DeviceKey, at: u64, seq: u64| update::Header { doc, kind: DocKind::Page, device, seq, at, body_len: 0, body_hash: [0; 32] };
            for (i, d, at, seq) in &s.ledgers { if let Some(d) = unhex32(d) { let id = id(i)?; self.sync.ledgers.entry(id).or_default().took(&header(id, d, *at, *seq)); } }
            for (i, d, at, seq) in &s.snap_ledgers { if let Some(d) = unhex32(d) { let id = id(i)?; self.sync.snap_ledgers.entry(id).or_default().took(&header(id, d, *at, *seq)); self.sync.snap_writers.entry(id).or_default().insert(d); } }
            for (i, ws) in &s.writers { self.sync.writers.insert(id(i)?, ws.iter().filter_map(|w| unhex32(w)).collect()); }
            for (i, c) in &s.since { self.sync.since.insert(id(i)?, *c); }
            for (i, c) in &s.snap_seq { self.sync.snap_seq.insert(id(i)?, *c); }
            for (i, c) in s.snaps { self.sync.snaps.insert(id(&i)?, c); }
            for (i, c) in &s.deleted_upto { self.sync.deleted_upto.insert(id(i)?, *c); }
            self.sync.missed = s.missed.into_iter().collect();
            // Before 3 a page too large for one object was written without its history: again, in several
            let large: HashSet<&String> = s.pages.iter().filter(|(_, b)| s.repair < 3 && b.len() / 4 * 3 > MAX_UPDATE).map(|(i, _)| i).collect();
            for (i, d, c) in s.snapped_to.iter().filter(|x| !large.contains(&x.0)) { if let Some(d) = unhex32(d) { self.sync.snapped_to.insert((id(i)?, d), *c); } }
            self.prefs = Prefs { resume: s.resume, shortcuts: s.shortcuts };
            self.last = s.last;
            self.typed_to = s.typed_to;
            self.sync.refused = s.refused;
            // A state written before the first pull stopped guessing may say that edits were sent
            // which never left this device (the page list, read back from the disk, taken for one
            // read from storage). Nothing in it is believed to be sent: all of this device's changes go
            // again (what is there already is taken again without harm), and every object is read again
            if s.repair < 1 { self.sync.pushed.clear(); }
            // Before 2 an object was counted as taken while one before it was not here: every object
            // is read again, in order, as on a new device
            if s.repair < 2 {
                self.sync.seen.clear();
                self.sync.ledgers.clear();
                self.sync.snap_ledgers.clear();
            }
        }
        if let Some(bytes) = journal {
            let j: Vec<(String, String)> = serde_json::from_slice(&bytes).map_err(err)?;
            for (i, b) in j {
                let (id, body) = (unhex(&i).ok_or("a kept id")?, unb64(&b)?);
                // a journaled edit of a document the state does not hold yet: the document begins here
                if id != sidebar_id(PRIVATE) && !self.pages.contains_key(&id) { self.pages.insert(id, Doc::new(id, &self.device).map_err(err)?); }
                if let Some(d) = if id == sidebar_id(PRIVATE) { self.sidebar(PRIVATE).ok() } else { self.pages.get_mut(&id) } {
                    d.import_own(&body).map_err(err)?;
                }
                self.sync.journal.push((id, body));
            }
            for id in self.all_ids() {
                if let Some(c) = self.doc_ref(&id).map(|d| d.own_counter()) { self.sync.journaled.insert(id, c); }
            }
            self.sync.waiting = self.sync.journal.iter().filter(|(id, b)| self.doc_ref(id).is_some_and(|d| !d.holds(b).unwrap_or(true))).map(|(_, b)| b.len()).sum();
        }
        Ok(true)
    }
}
