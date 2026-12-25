//! The world a script runs in: devices with the real drive stage over their
//! own files and a shared space, three boxes their indexes meet on, and the
//! reference model that says what must hold.
//!
//! The model is each device's folder as its person sees it, and the set of
//! contents saved and not yet replaced or removed by someone who saw them.
use crate::content::Content;
use commonty_sim::{Fail, Model, Run};
use crate::remote::{Faulty, Files, Replica, Trouble};
use crate::real::Account;
use std::sync::atomic::Ordering;
use crate::script::{self, Config, Step, Trouble as T};
use crate::shared::{Call, SpaceFiles, RECORD, THING};
use commonty_accounts_core::access::Rung;
use commonty_drive::names::System;
use commonty_drive::space::{version_id, SpaceStore};
use commonty_drive::stage::{litter, Batch, Event, Op, Refused, Stage, Staged, Target};
use commonty_drive::store::{DriveStore, Root, Spot, StageId};
use commonty_drive::tree::{build, File, Id, Sources, Space, Tree};
use commonty_drive::VersionId;
use commonty_storage_core::history::{thin, Policy};
use commonty_storage_core::index::Index;
use std::cell::RefCell;
use std::rc::Rc;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const T0: u64 = 1_000_000;
const BOXES: usize = 3;
const PROGRAM: &str = "files";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// a saved content is nowhere, not even in history
    Lost,
    /// a saved content was replaced by someone who never saw it: in history
    /// only
    Unseen,
    /// the folder after a commit is not what the person did
    Differs,
    /// the drive refused what its own folder shows
    Refused,
    /// with faults stopped, changes still wait
    Stuck,
    /// devices synced and do not agree
    Disagree,
    /// thinning changed what is listed
    Retention,
    /// a deleted file is not in Trash, or comes back from it wrong
    Trash,
}

impl Kind {
    pub fn is_loss(self) -> bool {
        matches!(self, Kind::Lost | Kind::Unseen | Kind::Differs)
    }
}

/// The device, box and folder counts a run has
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub devices: u8,
    pub names: u32,
    pub dirs: u32,
}

/// The file-storage rules as a simulator of commonty-sim: scripts from
/// seeds under `cfg`, each device's own files in the index alone or, with
/// `real`, in the real client
#[derive(Clone, Copy, Debug, Default)]
pub struct Storage {
    pub cfg: Config,
    /// for a script written by hand: else the seed's own
    pub shape: Option<Shape>,
    pub real: bool,
    /// the real client given every byte of each file
    pub whole: bool,
    /// history never thinned: the real client here never thins it, so a
    /// comparison with it must not
    pub keep_all: bool,
    /// devices tell the boxes of their files only as they sync, when they
    /// take in the others' too: the client does no other
    pub together: bool,
    /// the real client's boxes are never wiped or rotted, though they are
    /// looked over and repaired as if they were about to be: what the harm
    /// changes is what differs from such a run
    pub sham: bool,
    /// the writes a box holds on the way include what names a device's files
    /// (its list and the mark beside it), which lands over newer ones. By hand
    /// (tests/gate.rs)
    pub late_lists: bool,
    /// no write is held on the way. A comparison of a harmed walk with its
    /// sham needs it: a wiped box no longer holds what was late or old
    pub on_time: bool,
}

impl Model for Storage {
    type Step = Step;
    type Kind = Kind;

    fn script(&self, seed: u64) -> Vec<Step> {
        script::generate(seed, &self.cfg).steps
    }

    fn run(&self, seed: u64, steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
        let shape = self.shape.unwrap_or_else(|| {
            let s = script::generate(seed, &Config { steps: 0, ..self.cfg });
            Shape { devices: s.devices, names: s.names, dirs: s.dirs }
        });
        let (real, whole, keep_all, together, sham, late_lists, on_time) = (self.real, self.whole, self.keep_all, self.together, self.sham, self.late_lists, self.on_time);
        // the client's ids and keys from the seed too: two files made at one
        // name in one second are told apart by them
        if real {
            commonty_storage::crypto::seeded::seed(seed);
        }
        let mut account = real.then(|| Account::holding(whole, late_lists));
        let make = |d| -> Box<dyn Files> {
            match &mut account {
                Some(a) if shape.devices > 1 => Box::new(a.device(d)),
                Some(a) => Box::new(a.lone()),
                None => Box::new(Replica::new(d)),
            }
        };
        let mut w = World::new(shape, make, run);
        w.account = account;
        w.keep_all = keep_all;
        w.together = together;
        w.sham = sham;
        w.on_time = on_time;
        let result = w.all(steps);
        let spanned = (w.now - T0) * 1000;
        w.run.spanned(spanned);
        match result {
            // looking for lost files only: the rest is passed over
            Err(f) if self.cfg.only_loss && !f.kind.is_loss() => Ok(()),
            r => r,
        }
    }
}

#[derive(Default)]
struct View {
    files: BTreeMap<Spot, (Content, Option<VersionId>)>,
    dirs: BTreeSet<Spot>,
}

struct Device {
    own: Box<dyn Files>,
    stage: Stage,
    tree: Tree,
    view: View,
    // the space as last read
    space: BTreeMap<String, Content>,
    space_seen: u64,
    trouble: Trouble,
    skew: i64,
    // every content this device has shown or saved
    known: HashSet<Content>,
    // the view is not exactly the store's: others' changes came in while
    // changes waited, or the program crashed
    mixed: bool,
    space_mixed: bool,
    open: Vec<Spot>,
    // what was deleted here, to know what "put them back" brings back, and
    // which own files Trash must hold
    gone: BTreeMap<Spot, Content>,
    gone_dirs: BTreeMap<Spot, Vec<Spot>>,
    binned: BTreeMap<Spot, Content>,
    // the answer to the next question about many deletions
    delete_them: bool,
    // the space rung the gate holds this device to, and the one it last
    // learned; None: not a member
    rung: Option<Rung>,
    known_rung: Option<Rung>,
    // changes the drive keeps, marked, because it was refused them
    refused: BTreeSet<Spot>,
    // put back after their deletion committed: shown once restored
    coming: BTreeMap<Spot, Content>,
    // the store (its generation and the space's) the tree was built from,
    // and the one the view was read from, if the folder is untouched since
    tree_of: Option<(u64, u64)>,
    looked: Option<(u64, u64)>,
    // per box: what was last sent to it and taken from it
    sent: [Option<(u64, u64)>; BOXES],
    taken: [Option<(u64, u64)>; BOXES],
}

// boxes told the same things hold one index between them, merged once
type Merged = Option<(Rc<Index>, Rc<Index>)>;

#[derive(Default)]
struct Boxed {
    index: Rc<Index>,
    deaf: u32,
    // raised when `index` grows, and when it is wiped
    gen: u64,
    wipes: u64,
}

impl Boxed {
    fn merge(&mut self, other: &Index, last: &mut Merged) {
        let merged = match last {
            Some((before, after)) if Rc::ptr_eq(before, &self.index) => after.clone(),
            _ => Rc::new(commonty_storage_core::index::merge(&self.index, other)),
        };
        if merged.versions.len() != self.index.versions.len() || merged.forgotten.len() != self.index.forgotten.len() {
            self.gen += 1;
        }
        *last = Some((std::mem::replace(&mut self.index, merged.clone()), merged));
    }
}

struct World<'r> {
    keep_all: bool,
    together: bool,
    sham: bool,
    on_time: bool,
    // the real client's account and boxes; none where devices merge indexes
    account: Option<Account>,
    // the box harmed or away since every device last found nothing to repair
    hurt: Option<usize>,
    // writes were held on the way since then
    late: bool,
    run: &'r mut Run,
    now: u64,
    devices: Vec<Device>,
    space: SpaceFiles,
    boxes: Vec<Boxed>,
    delayed: Vec<(usize, Index)>,
    staged: HashMap<StageId, Content>,
    stage_seq: u64,
    content_seq: u64,
    live: BTreeSet<Content>,
    names: u32,
    dirs: u32,
}

const FILE_NAMES: [&str; 8] = ["a.txt", "b.txt", "report.pdf", "d", "é ☂.md", "B2.txt", "notes.tar.gz", "x y.txt"];
const DIR_NAMES: [&str; 3] = ["D", "E", "F"];

fn file_name(n: u32) -> String {
    match FILE_NAMES.get(n as usize) {
        Some(s) => s.to_string(),
        None => format!("f{n}.dat"),
    }
}
fn dir_name(n: u32) -> String {
    match DIR_NAMES.get(n as usize) {
        Some(s) => s.to_string(),
        None => format!("G{n}"),
    }
}
fn spot(space: bool, path: &str) -> Spot {
    if space {
        Spot::space(RECORD, path)
    } else {
        Spot::own(path)
    }
}
fn show(s: &Spot) -> String {
    match s.root {
        Root::Own => s.path.clone(),
        Root::Space(_) => format!("space:{}", s.path),
    }
}
fn parent(s: &Spot) -> Option<Spot> {
    s.path.rsplit_once('/').map(|(d, _)| Spot { root: s.root.clone(), path: d.into() })
}
fn pick<T: Clone>(all: impl Iterator<Item = T> + Clone, n: u32) -> Option<T> {
    let len = all.clone().count();
    (len > 0).then(|| all.clone().nth(n as usize % len)).flatten()
}

impl<'r> World<'r> {
    fn new(shape: Shape, mut make: impl FnMut(u64) -> Box<dyn Files>, run: &'r mut Run) -> World<'r> {
        let devices = (0..shape.devices)
            .map(|i| Device { own: make(i as u64 + 1), stage: Stage::new(), tree: Tree::default(), view: View::default(), space: BTreeMap::new(), space_seen: 0, trouble: Trouble::None, skew: 0, known: HashSet::new(), mixed: false, space_mixed: false, open: Vec::new(), gone: BTreeMap::new(), gone_dirs: BTreeMap::new(), binned: BTreeMap::new(), delete_them: true, rung: Some(Rung::Write), known_rung: Some(Rung::Write), refused: BTreeSet::new(), coming: BTreeMap::new(), tree_of: None, looked: None, sent: [None; BOXES], taken: [None; BOXES] })
            .collect();
        let mut w = World { keep_all: false, together: false, sham: false, on_time: false, account: None, hurt: None, late: false,
            now: T0,
            devices,
            space: SpaceFiles::default(),
            boxes: (0..BOXES).map(|_| Boxed::default()).collect(),
            delayed: Vec::new(),
            staged: HashMap::new(),
            stage_seq: 0,
            content_seq: 0,
            live: BTreeSet::new(),
            run,
            names: shape.names,
            dirs: shape.dirs,
        };
        for d in 0..w.devices.len() {
            w.read(d);
        }
        w
    }

    // the tree rebuilt from what the device holds, when it is next needed
    // and the store has changed since
    fn retree(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        let key = (dev.own.generation(), dev.space_seen);
        if dev.tree_of == Some(key) {
            return;
        }
        dev.tree_of = Some(key);
        let own = dev.own.listing();
        let files = dev.space.iter().map(|(p, c)| File { path: p.clone().into_bytes(), version: Some(version_id(c.hash())), size: c.len, time: T0, conflict: p.contains(" (conflict") }).collect();
        let spaces = dev.known_rung.map(|rung| Space { record: RECORD.into(), name: "Home".into(), rung, files_hidden: false, files, folders: vec![] }).into_iter().collect();
        dev.tree = build(&Sources { files: own.files, folders: own.folders, spaces, ..Default::default() }, System::Linux);
    }

    // the folder as the store now holds it, becoming what the person sees
    fn look(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        dev.mixed = false;
        dev.space_mixed = false;
        // the folder untouched and the store unchanged: it is as it was
        let key = (dev.own.generation(), dev.space_seen);
        if dev.looked == Some(key) {
            return;
        }
        dev.looked = Some(key);
        let mut view = View::default();
        let own = dev.own.listing();
        let versions: HashMap<&[u8], Option<VersionId>> = own.files.iter().map(|f| (f.path.as_slice(), f.version)).collect();
        for (path, c, _) in dev.own.files() {
            view.files.insert(Spot::own(&path), (c, versions.get(path.as_bytes()).copied().flatten()));
        }
        view.dirs.extend(own.folders.iter().map(|p| Spot::own(&String::from_utf8_lossy(p))));
        for (p, c) in &dev.space {
            view.files.insert(spot(true, p), (*c, Some(version_id(c.hash()))));
        }
        // what was refused is still the person's, as they left it
        let marked = |s: &Spot| dev.refused.iter().any(|r| r == s || s.inside(r));
        view.files.retain(|s, _| !marked(s));
        view.files.extend(dev.view.files.iter().filter(|(s, _)| marked(s)).map(|(s, f)| (s.clone(), *f)));
        let parents: Vec<Spot> = view.files.keys().filter_map(parent).collect();
        view.dirs.extend(parents);
        dev.known.extend(view.files.values().map(|f| f.0));
        dev.view = view;
    }

    fn read_space(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        if dev.rung.is_some() && dev.known_rung.is_some() && dev.space_seen != self.space.changes {
            dev.space.clone_from(&self.space.files);
            dev.space_seen = self.space.changes;
        }
    }

    // at a sync the device learns its rung: not a member, it keeps nothing
    // of the space
    fn learn(&mut self, d: usize) -> bool {
        let dev = &mut self.devices[d];
        if dev.known_rung == dev.rung {
            return false;
        }
        dev.known_rung = dev.rung;
        dev.space_seen = 0;
        dev.space.clear();
        dev.tree_of = None;
        dev.looked = None;
        true
    }

    // the space as the folder shows it once the rung changed: all of it, or
    // none, save what waits on the device
    fn show_space(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        let waits = |s: &Spot| dev.stage.pending(s);
        dev.view.files.retain(|s, _| s.root == Root::Own || waits(s));
        for (p, c) in &dev.space {
            let s = spot(true, p);
            if !waits(&s) {
                dev.known.insert(*c);
                dev.view.files.insert(s, (*c, Some(version_id(c.hash()))));
            }
        }
        dev.view.dirs.retain(|s| s.root == Root::Own || waits(s));
        let parents: Vec<Spot> = dev.view.files.keys().filter_map(parent).collect();
        dev.view.dirs.extend(parents);
        dev.looked = None;
    }

    fn read(&mut self, d: usize) {
        self.read_space(d);
        self.look(d);
    }

    fn publish(&mut self, d: usize, fault: u64) {
        let dev = &mut self.devices[d];
        let gen = dev.own.generation();
        let Some(replica) = dev.own.replica() else {
            // a box that stopped listening hears again after a while
            let stores = self.account.iter().flat_map(|a| &a.boxes);
            for (b, store) in self.boxes.iter_mut().zip(stores) {
                b.deaf = b.deaf.saturating_sub(1);
                store.inner.offline.store(b.deaf > 0, Ordering::SeqCst);
            }
            return;
        };
        let mut last = None;
        for (i, b) in self.boxes.iter_mut().enumerate() {
            if b.deaf > 0 {
                b.deaf -= 1;
                // late, and more than once: merging must not care
                if fault % 2 == 0 {
                    self.delayed.push((i, replica.index.clone()));
                }
                continue;
            }
            // a box only grows until it is wiped: what was sent is there
            if dev.sent[i] != Some((gen, b.wipes)) {
                dev.sent[i] = Some((gen, b.wipes));
                b.merge(&replica.index, &mut last);
            }
        }
    }

    // Harm to one of the real client's boxes. Its pieces are two of three, so
    // one box may be harmed or away at a time: before another is, every
    // device brings the first back to order, or this harm is passed over
    fn harm(&mut self, on: usize, what: u8) {
        let at = self.run.at() % 64;
        // a write held on the way harms nothing yet, so any box's may be,
        // several at once
        if what == 3 && !self.on_time {
            let Some(account) = &self.account else { return };
            let all = at % 2 == 0;
            for (b, store) in account.boxes.iter().enumerate() {
                if all || b == on {
                    store.hold(1 + (at as u32 % 24));
                }
            }
            self.late = true;
            self.run.say(|| format!("writes to {} are held on the way", if all { "every box".to_string() } else { format!("box {on}") }));
            return;
        }
        if !self.before_harm(on) {
            self.run.count("harm_passed_over");
            return;
        }
        let Some(account) = &self.account else { return };
        match what {
            0 | 1 if self.sham => {}
            0 | 1 => {
                account.harm(on, what == 0, at);
                self.run.count(if what == 0 { "box_wipes" } else { "box_rots" });
                self.run.say(|| format!("box {on} {}", if what == 0 { "is wiped" } else { "rots" }));
            }
            _ => {
                self.boxes[on].deaf = what as u32 * 2 + 2;
                account.boxes[on].inner.offline.store(true, Ordering::SeqCst);
                self.run.say(|| format!("box {on} goes away for a while"));
            }
        }
    }

    fn land(&mut self) {
        let landed: u64 = self.account.iter().flat_map(|a| &a.boxes).map(|b| b.land()).sum();
        self.run.add("landed_late", landed);
    }

    fn before_harm(&mut self, on: usize) -> bool {
        if self.late || self.hurt.is_some_and(|h| h != on) {
            self.heal();
            if self.late || self.hurt.is_some() {
                return false;
            }
        }
        self.hurt = Some(on);
        true
    }

    fn heal(&mut self) {
        for b in &mut self.boxes {
            b.deaf = 0;
        }
        for store in self.account.iter().flat_map(|a| &a.boxes) {
            store.inner.offline.store(false, Ordering::SeqCst);
        }
        for d in 0..self.devices.len() {
            self.sync(d);
        }
        // what was held on the way lands before anything is put right
        self.land();
        let mut whole = true;
        for dev in &mut self.devices {
            whole &= dev.own.repair();
        }
        if whole {
            self.hurt = None;
            self.late = false;
            self.run.count("repairs");
        }
    }

    // what a device that joins now reads from the boxes, against what the
    // first one lists. Nothing is repaired first: one box may still be harmed
    fn newcomer(&mut self, listed: &[(Spot, u64)]) -> Result<(), Fail<Kind>> {
        let n = self.devices.len() as u64 + 1;
        let Some(account) = &mut self.account else { return Ok(()) };
        let new = account.device(n);
        let mut read: Vec<(Spot, u64)> = new.files().into_iter().map(|(path, c, _)| (Spot::own(&plain_conflict(&path)), c.id)).collect();
        read.sort();
        if read != listed {
            return Err(self.failure(Kind::Lost, format!("a new device reads {read:?} from the boxes, device 0 lists {listed:?}")));
        }
        Ok(())
    }

    // the boxes told away from a sync, which the client never does
    fn tell_unasked(&mut self, d: usize, fault: u64) {
        if !self.together && self.account.is_none() {
            self.publish(d, fault);
        }
    }

    fn sync(&mut self, d: usize) {
        self.run.count("syncs");
        let midway = !self.devices[d].stage.is_empty();
        let from = (self.run.at() + d) % BOXES;
        let dev = &mut self.devices[d];
        let held = (self.boxes[from].gen, self.boxes[from].wipes);
        // what the real client's boxes hold is not counted here: it asks
        if dev.own.replica().is_none() {
            dev.own.sync();
        } else if dev.taken[from] != Some(held) {
            dev.taken[from] = Some(held);
            if let Some(replica) = dev.own.replica() {
                replica.take_in(&self.boxes[from].index);
            }
        }
        let learned = self.learn(d);
        self.read_space(d);
        if learned {
            self.show_space(d);
        }
        if midway {
            self.run.count("midway_syncs");
            self.devices[d].mixed = true;
        } else {
            self.look(d);
        }
        self.publish(d, self.run.at() as u64);
    }

    fn next_content(&mut self, pick: u32) -> Content {
        self.content_seq += 1;
        // empty, small, a few chunks
        let len = match pick % 20 {
            0 => 0,
            1 => 3 << 20,
            _ => 8 + (pick % 4000) as u64,
        };
        Content { id: self.content_seq, len }
    }

    fn mixed(&self, d: usize) -> bool {
        self.devices[d].mixed || self.devices[d].space_mixed
    }

    // whether the file the person sees at `s` is the one the drive has
    // there: not so once another's change came in mid-session
    fn current(&self, d: usize, s: &Spot) -> bool {
        let dev = &self.devices[d];
        if !self.mixed(d) || dev.stage.pending(s) {
            return true;
        }
        let stored = match s.root {
            Root::Own => dev.own.read(&s.path),
            Root::Space(_) => dev.space.get(&s.path).copied(),
        };
        stored == dev.view.files.get(s).map(|f| f.0)
    }

    fn record(&mut self, d: usize, ev: Event) -> Result<bool, Fail<Kind>> {
        let now = self.now;
        self.retree(d);
        let dev = &mut self.devices[d];
        match dev.stage.record(&dev.tree, ev.clone(), PROGRAM, now) {
            Ok(_) => {
                dev.looked = None;
                for s in spots_of(&ev) {
                    dev.refused.retain(|r| *r != s && !s.inside(r));
                }
                Ok(true)
            }
            // another's change arriving mid-session may have taken it away
            Err(_) if dev.mixed || dev.space_mixed => Ok(false),
            // a space the person knows they may only read, or left
            Err(Refused::ReadOnly) if dev.known_rung != Some(Rung::Write) => Ok(false),
            Err(e) => Err(self.failure(Kind::Refused, format!("the folder shows it, the drive says {e:?}: {}", describe_event(&ev)))),
        }
    }

    fn failure(&self, kind: Kind, detail: String) -> Fail<Kind> {
        Fail { kind, detail }
    }

    fn stage_content(&mut self, c: Content) -> StageId {
        self.stage_seq += 1;
        self.staged.insert(StageId(self.stage_seq), c);
        StageId(self.stage_seq)
    }

    // the person's program writes `c` at `s`
    fn write(&mut self, d: usize, s: &Spot, c: Content) -> Result<bool, Fail<Kind>> {
        let stage = self.stage_content(c);
        let seen = self.devices[d].view.files.get(s).copied();
        let ok = if self.current(d, s) {
            self.record(d, Event::Wrote { at: Target::Store(s.clone()), stage })?
        } else {
            // the file was opened at what the person saw: the version goes with it
            let now = self.now;
            self.retree(d);
            let dev = &mut self.devices[d];
            dev.stage.wrote_on(&dev.tree, s.clone(), stage, seen.and_then(|f| f.1), PROGRAM, now).is_ok()
        };
        if ok {
            let dev = &mut self.devices[d];
            dev.looked = None;
            dev.refused.retain(|r| r != s && !s.inside(r));
            dev.coming.remove(s);
            dev.gone.remove(s);
            unbin(&mut dev.binned, s);
            if let Some((old, _)) = dev.view.files.insert(s.clone(), (c, seen.and_then(|f| f.1))) {
                self.live.remove(&old);
            }
            dev.known.insert(c);
            if !litter(s.name(), false) {
                self.live.insert(c);
            }
        }
        Ok(ok)
    }

    fn close(&mut self, d: usize) {
        for s in std::mem::take(&mut self.devices[d].open) {
            let now = self.now;
            self.devices[d].stage.unhold(&s, now);
            self.run.say(|| format!("device {d} closes {}", show(&s)));
        }
    }

    fn moved(&mut self, d: usize, from: &Spot, to: &Spot) {
        let dev = &mut self.devices[d];
        // a hold goes with the file, as the stage moves it
        for o in dev.open.iter_mut().filter(|o| *o == from) {
            *o = to.clone();
        }
        dev.gone.remove(to);
        dev.coming.remove(to);
        unbin(&mut dev.binned, to);
        // out of a space the person knows they may not change is a copy
        let copied = from.root != Root::Own && to.root == Root::Own && dev.known_rung != Some(Rung::Write);
        let taken = if copied { dev.view.files.get(from).copied() } else { dev.view.files.remove(from) };
        if let Some(f) = taken {
            if let Some((old, _)) = dev.view.files.insert(to.clone(), f) {
                self.live.remove(&old);
            }
        }
    }

    fn removed(&mut self, d: usize, s: &Spot) {
        let dev = &mut self.devices[d];
        // what the store holds under the name is what a put back brings: a
        // save not yet committed goes with its file
        let stored = match s.root {
            Root::Own => dev.own.read(&s.path),
            Root::Space(_) => dev.space.get(&s.path).copied(),
        };
        // Trash has one entry a name: with conflicting copies under it, which
        // deletion it offers is not the check's to say
        let base = |s: &Spot| unconflicted(s).unwrap_or_else(|| s.clone());
        let copies = unconflicted(s).is_some() || dev.view.files.keys().any(|k| k != s && base(k) == *s);
        if copies {
            unbin(&mut dev.binned, s);
        }
        if let Some((old, _)) = dev.view.files.remove(s) {
            self.live.remove(&old);
            match stored {
                Some(c) => dev.gone.insert(s.clone(), c),
                None => dev.gone.remove(s),
            };
            // one the store holds as the folder showed it goes to Trash
            if stored == Some(old) && !copies && s.root == Root::Own && !litter(s.name(), false) {
                dev.binned.insert(s.clone(), old);
            }
        }
    }

    // many files at once, as copying a folder in does
    fn bulk(&mut self, d: usize, dir: u32, count: u32) -> Result<(), Fail<Kind>> {
        let folder = spot(false, &dir_name(dir % self.dirs));
        if self.mixed(d) {
            return Ok(());
        }
        if !self.devices[d].view.dirs.contains(&folder) {
            if !self.record(d, Event::Made { at: Target::Store(folder.clone()) })? {
                return Ok(());
            }
            self.devices[d].view.dirs.insert(folder.clone());
        }
        for i in 0..count {
            let s = folder.child(&format!("m{i}.dat"));
            let c = self.next_content(2 + i % 18);
            if self.write(d, &s, c)? {
                self.run.op();
            }
        }
        self.run.add("bulk_files", count as u64);
        self.run.say(|| format!("device {d} copies {count} files into {}", show(&folder)));
        Ok(())
    }

    // a file taken out of Trash, with nothing waiting
    fn restore(&mut self, d: usize, which: u32) -> Result<(), Fail<Kind>> {
        if !self.devices[d].stage.is_empty() || self.mixed(d) {
            return Ok(());
        }
        let dev = &mut self.devices[d];
        let trash = dev.own.trash();
        let Some((path, version, c)) = pick(trash.iter(), which).cloned() else { return Ok(()) };
        let s = Spot::own(&path);
        let clash = dev.view.files.keys().any(|k| *k == s || s.inside(k) || k.inside(&s)) || dev.view.dirs.contains(&s);
        if clash {
            return Ok(());
        }
        dev.own.set_time((self.now as i64 + dev.skew).max(0) as u64);
        let (trouble, mut lost, mut done) = (&mut dev.trouble, 0, false);
        dev.own.with_store(&self.staged, &mut |store| {
            let mut faulty = Faulty { inner: store, trouble: &mut *trouble, lost: &mut lost };
            // refused before it was made only when offline
            done = !matches!(*faulty.trouble, Trouble::Down(0));
            let _ = faulty.restore(&s, version);
        });
        self.run.add("lost_answers", lost);
        if done {
            let dev = &mut self.devices[d];
            dev.looked = None;
            dev.view.files.insert(s.clone(), (c, None));
            dev.known.insert(c);
            dev.gone.remove(&s);
            dev.binned.remove(&s);
            self.live.insert(c);
            self.run.op();
            self.run.count("restores");
            self.run.say(|| format!("device {d} restores {path} from Trash (content {})", c.id));
        }
        self.check(d)
    }

    // every file deleted here, and not replaced since, is in Trash; with
    // several devices another's later version may be what Trash shows
    fn check_trash(&mut self, d: usize) -> Result<(), Fail<Kind>> {
        if self.devices.len() > 1 || self.devices[d].mixed || self.devices[d].binned.is_empty() {
            return Ok(());
        }
        let dev = &mut self.devices[d];
        let view = &dev.view.files;
        // Trash lists names that hold nothing: not one a conflict copy was
        // taken from while another file stays under it
        let stored = dev.own.files().into_iter().map(|f| Spot::own(&f.0));
        let held: BTreeSet<Spot> = view.keys().cloned().chain(stored).map(|v| unconflicted(&v).unwrap_or(v)).collect();
        dev.binned.retain(|s, _| !held.contains(s));
        if dev.binned.is_empty() {
            return Ok(());
        }
        let trash = dev.own.trash();
        let missing = dev.binned.iter().find(|(s, c)| !trash.iter().any(|t| t.0 == s.path && t.2 == **c)).map(|(s, c)| (s.clone(), *c));
        self.run.count("trash_checks");
        match missing {
            None => Ok(()),
            Some((s, c)) => Err(self.failure(Kind::Trash, format!("{} was deleted with content {}, and Trash does not offer it", show(&s), c.id))),
        }
    }

    fn file(&self, d: usize, n: u32) -> Option<Spot> {
        pick(self.devices[d].view.files.keys(), n).cloned()
    }

    // a folder the drive shows: stored, or its making still waits
    fn has_dir(&self, d: usize, s: &Spot) -> bool {
        let dev = &self.devices[d];
        let id = match &s.root {
            Root::Own => Id::own(s.path.as_bytes(), true),
            Root::Space(r) => Id::space(r, s.path.as_bytes(), true),
        };
        dev.stage.pending(s) || dev.tree.get(&id).is_some()
    }

    // folders with a file in them
    fn dir(&self, d: usize, n: u32) -> Option<Spot> {
        let dirs: BTreeSet<Spot> = self.devices[d].view.files.keys().filter_map(parent).filter(|s| self.has_dir(d, s)).collect();
        pick(dirs.iter(), n).cloned()
    }

    // a place for name number `n`: at the top, or in a folder that is there
    fn place(&self, d: usize, n: u32, space: bool) -> Spot {
        let name = file_name(n % self.names);
        let dirs = self.devices[d].view.dirs.iter().filter(|s| matches!(s.root, Root::Space(_)) == space);
        match pick(dirs, n >> 12) {
            Some(dir) if (n >> 8) % 2 == 0 => dir.child(&name),
            _ => spot(space, &name),
        }
    }

    fn step(&mut self, step: Step) -> Result<(), Fail<Kind>> {
        let n = self.devices.len();
        match step {
            Step::Save { dev, name, space } => {
                let d = dev as usize % n;
                let s = self.place(d, name, space);
                let c = self.next_content(name >> 4);
                if self.write(d, &s, c)? {
                    self.run.op();
                    self.run.say(|| format!("device {d} saves {} (content {})", show(&s), c.id));
                }
            }
            Step::EditorSave { dev, file } => {
                let d = dev as usize % n;
                let Some(s) = self.file(d, file) else { return Ok(()) };
                if !self.current(d, &s) {
                    return Ok(());
                }
                let tmp = parent(&s).map_or_else(|| spot(matches!(s.root, Root::Space(_)), "~save.tmp"), |p| p.child("~save.tmp"));
                let c = self.next_content(file >> 4);
                if self.write(d, &tmp, c)? && self.record(d, Event::Renamed { from: Target::Store(tmp.clone()), to: Target::Store(s.clone()) })? {
                    self.moved(d, &tmp, &s);
                    self.run.op();
                    self.run.count("editor_saves");
                    self.run.say(|| format!("device {d} saves {} through a temporary file (content {})", show(&s), c.id));
                }
            }
            Step::Rename { dev, file, name, space } => {
                let d = dev as usize % n;
                let Some(from) = self.file(d, file) else { return Ok(()) };
                let to = self.place(d, name, space);
                if from == to || !self.current(d, &from) || !self.current(d, &to) {
                    return Ok(());
                }
                if self.record(d, Event::Renamed { from: Target::Store(from.clone()), to: Target::Store(to.clone()) })? {
                    let over = self.devices[d].view.files.contains_key(&to);
                    self.moved(d, &from, &to);
                    self.run.op();
                    self.run.count("renames");
                    self.run.add("cross_root", (from.root != to.root) as u64);
                    self.run.say(|| format!("device {d} renames {} to {}{}", show(&from), show(&to), if over { ", over the file there" } else { "" }));
                }
            }
            Step::RenameDir { dev, dir, to } => {
                let d = dev as usize % n;
                self.retree(d);
                let Some(from) = self.dir(d, dir) else { return Ok(()) };
                let to = spot(matches!(from.root, Root::Space(_)), &dir_name(to % self.dirs));
                if from == to || self.mixed(d) || self.devices[d].view.dirs.contains(&to) {
                    return Ok(());
                }
                if self.record(d, Event::Renamed { from: Target::Store(from.clone()), to: Target::Store(to.clone()) })? {
                    let inside: Vec<Spot> = self.devices[d].view.files.keys().filter(|k| k.inside(&from)).cloned().collect();
                    for f in inside {
                        self.moved(d, &f, &f.moved(&from, &to));
                    }
                    let view = &mut self.devices[d].view;
                    view.dirs.remove(&from);
                    view.dirs.insert(to.clone());
                    self.run.op();
                    self.run.count("folder_renames");
                    self.run.say(|| format!("device {d} renames the folder {} to {}", show(&from), show(&to)));
                }
            }
            Step::Delete { dev, file } => {
                let d = dev as usize % n;
                let Some(s) = self.file(d, file) else { return Ok(()) };
                if !self.current(d, &s) {
                    return Ok(());
                }
                if self.record(d, Event::Deleted { at: Target::Store(s.clone()) })? {
                    self.removed(d, &s);
                    self.run.op();
                    self.run.say(|| format!("device {d} deletes {}", show(&s)));
                }
            }
            Step::DeleteDir { dev, dir } => {
                let d = dev as usize % n;
                self.retree(d);
                let Some(s) = self.dir(d, dir) else { return Ok(()) };
                if self.mixed(d) {
                    return Ok(());
                }
                if self.record(d, Event::Deleted { at: Target::Store(s.clone()) })? {
                    let inside: Vec<Spot> = self.devices[d].view.files.keys().filter(|k| k.inside(&s)).cloned().collect();
                    for f in &inside {
                        self.removed(d, f);
                    }
                    self.devices[d].gone_dirs.insert(s.clone(), inside);
                    self.devices[d].view.dirs.remove(&s);
                    self.run.op();
                    self.run.say(|| format!("device {d} deletes the folder {}", show(&s)));
                }
            }
            Step::MakeDir { dev, dir, space } => {
                let d = dev as usize % n;
                let s = spot(space, &dir_name(dir % self.dirs));
                if self.devices[d].view.dirs.contains(&s) {
                    return Ok(());
                }
                if self.record(d, Event::Made { at: Target::Store(s.clone()) })? {
                    self.devices[d].view.dirs.insert(s.clone());
                    self.run.op();
                    self.run.say(|| format!("device {d} makes the folder {}", show(&s)));
                }
            }
            Step::Settle { dev, secs } => {
                self.now += secs as u64;
                let d = dev as usize % n;
                self.commit(d)?;
                self.check(d)?;
            }
            Step::Sync { dev } => {
                let d = dev as usize % n;
                self.now += 1;
                self.run.say(|| format!("device {d} syncs"));
                self.sync(d);
            }
            Step::Trouble { dev, what } => {
                let d = dev as usize % n;
                self.devices[d].trouble = match what {
                    T::Down(c) => Trouble::Down(c as u32),
                    T::Lost(c) => Trouble::Lost(c as u32),
                };
                self.run.say(|| match what {
                    T::Down(c) => format!("device {d} loses the connection after {c} more calls"),
                    T::Lost(c) => format!("device {d} will lose the answer of a call that lands ({c} calls from now)"),
                });
            }
            Step::Crash { dev, calls } => {
                let d = dev as usize % n;
                self.crash(d, calls as u32)?;
            }
            Step::Box { which, what } if self.account.is_some() => self.harm(which as usize % BOXES, what),
            Step::Box { which, what } => {
                // held against the client, the mirror syncs where it would
                if self.together {
                    if what == 3 && !self.on_time {
                        self.late = true;
                    } else {
                        self.before_harm(which as usize % BOXES);
                    }
                }
                let b = &mut self.boxes[which as usize % BOXES];
                if what == 0 {
                    b.index = Rc::default();
                    b.wipes += 1;
                    self.run.count("box_wipes");
                } else {
                    b.deaf = what as u32 * 2;
                }
                for (i, index) in std::mem::take(&mut self.delayed).into_iter().rev() {
                    self.boxes[i].merge(&index, &mut None);
                }
                self.run.say(|| format!("box {which} {}", if what == 0 { "is wiped" } else { "stops listening for a while" }));
            }
            Step::Skew { dev, by } => {
                let d = dev as usize % n;
                self.devices[d].skew = by as i64 * 10;
                self.run.say(|| format!("device {d}'s clock is now off by {} seconds", by as i64 * 10));
            }
            Step::Open { dev, file } => {
                let d = dev as usize % n;
                let Some(s) = self.file(d, file) else { return Ok(()) };
                self.devices[d].stage.hold(&s);
                self.devices[d].open.push(s.clone());
                self.run.say(|| format!("device {d} opens {} for writing", show(&s)));
            }
            Step::Close { dev } => {
                let d = dev as usize % n;
                self.close(d);
            }
            Step::Share { dev, rung } => {
                let d = dev as usize % n;
                self.devices[d].rung = [None, Some(Rung::Read), Some(Rung::Write)][rung as usize % 3];
                self.run.count("rung_changes");
                self.run.say(|| format!("device {d}'s person {}", ["is removed from the space", "may now only read the space", "may write in the space"][rung as usize % 3]));
            }
            Step::Restore { dev, which } => self.restore(dev as usize % n, which)?,
            Step::Bulk { dev, dir, count } => self.bulk(dev as usize % n, dir, count)?,
            Step::Answer { dev, delete } => self.devices[dev as usize % n].delete_them = delete,
            Step::Thin { dev } => {
                let d = dev as usize % n;
                // the client's upkeep: its history thinned, its boxes looked over
                if self.account.is_some() {
                    if !self.keep_all {
                        self.devices[d].own.thin();
                        self.devices[d].looked = None;
                    }
                    self.devices[d].own.repair();
                    return Ok(());
                }
                if !self.keep_all {
                    self.thin(d)?;
                }
            }
        }
        Ok(())
    }

    // one turn of the drive's worker, as the app runs it (app/tauri
    // drive/linux.rs commit): the own files' calls, then the spaces'
    fn run_batch(&mut self, d: usize, batch: &mut Batch) {
        let World { devices, space, staged, run, now, .. } = self;
        let dev = &mut devices[d];
        dev.own.set_time((*now as i64 + dev.skew).max(0) as u64);
        let trouble = &mut dev.trouble;
        let mut lost_answers = 0;
        let lost = &mut lost_answers;
        dev.own.with_store(staged, &mut |s| {
            batch.run_where(&mut Faulty { inner: s, trouble, lost }, &own_only);
        });
        if batch.ops().all(own_only) {
            run.add("lost_answers", lost_answers);
            return;
        }
        let listing = [Space {
            record: RECORD.into(),
            name: "Home".into(),
            rung: dev.known_rung.unwrap_or(Rung::Read),
            files_hidden: false,
            files: vec![],
            folders: vec![],
        }];
        let things: HashMap<Spot, String> = dev.space.keys().map(|p| (spot(true, p), THING.into())).collect();
        let bytes: &HashMap<StageId, Content> = staged;
        let reader = |id: StageId| -> std::io::Result<Box<dyn std::io::Read>> {
            let c = bytes.get(&id).ok_or_else(|| std::io::Error::other("no staged bytes"))?;
            Ok(Box::new(std::io::Cursor::new(c.token())))
        };
        let others = space.changes;
        let call = Call {
            space: RefCell::new(space),
            own: RefCell::new(&mut *dev.own),
            trouble: RefCell::new(&mut dev.trouble),
            lost: RefCell::new(&mut lost_answers),
            removed: RefCell::new(Vec::new()),
            now: *now,
            rung: dev.rung,
        };
        batch.run_where(&mut SpaceStore { spaces: &call, listing: &listing, things: &things, staged: &reader }, &|op| !own_only(op));
        let removed = call.removed.into_inner();
        if others != dev.space_seen {
            dev.space_mixed = true;
        }
        for (_, c) in removed {
            if !dev.known.contains(&c) && !space.files.values().any(|x| *x == c) {
                run.count("deleted_unseen");
                self.live.remove(&c);
            }
        }
        run.add("lost_answers", lost_answers);
    }

    fn commit(&mut self, d: usize) -> Result<(), Fail<Kind>> {
        let now = self.now;
        self.retree(d);
        let dev = &mut self.devices[d];
        let mut batch = dev.stage.take(&dev.tree, now);
        if !batch.is_empty() {
            self.run.add("calls", batch.ops().count() as u64);
            self.run.count("commits");
            let saved = batch.ops().filter_map(|op| match op {
                Op::Put { stage, .. } => self.staged.get(stage),
                Op::Rename { then, .. } | Op::Copy { then, .. } => then.as_ref().and_then(|s| self.staged.get(s)),
                _ => None,
            });
            self.run.add("bytes", saved.map(|c| c.len).sum());
            if self.run.telling() {
                let calls: Vec<String> = batch.ops().map(describe).collect();
                self.run.say(|| format!("device {d} commits: {}", calls.join("; ")));
            }
            self.run_batch(d, &mut batch);
        }
        let dev = &mut self.devices[d];
        let report = dev.stage.finish(batch, now);
        let delete = dev.delete_them;
        let mut back = Vec::new();
        for q in &report.questions {
            back.extend(dev.stage.answer(&dev.tree, &q.program, delete, now));
        }
        if !report.questions.is_empty() {
            self.run.count(if delete { "mass_deletions" } else { "put_backs" });
            self.run.say(|| format!("device {d} is asked about many deletions: {}", if delete { "delete them" } else { "put them back" }));
        }
        // what was put back shows again, and its content is wanted again
        let files: BTreeSet<Spot> = back.into_iter().flat_map(|s| self.devices[d].gone_dirs.remove(&s).unwrap_or_else(|| vec![s])).collect();
        for s in files {
            let dev = &mut self.devices[d];
            if let Some(c) = dev.gone.remove(&s) {
                dev.binned.remove(&s);
                dev.coming.insert(s, c);
                self.live.insert(c);
            }
        }
        self.arrive(d);
        if let Some(why) = &report.later {
            self.run.say(|| format!("device {d}: put off ({why})"));
        }
        self.read_space(d);
        if !self.devices[d].view.dirs.is_empty() {
            self.retree(d);
        }
        // a space keeps no empty folder: it goes from the folder too
        let gone: Vec<Spot> = self.devices[d].view.dirs.iter().filter(|s| !self.has_dir(d, s)).cloned().collect();
        for s in gone {
            self.devices[d].looked = None;
            self.devices[d].view.dirs.remove(&s);
        }
        // the boxes are told now and then, as a device's flushes go
        if self.run.at() % 4 == 0 {
            self.tell_unasked(d, self.run.at() as u64);
        }
        let allowed = self.devices[d].rung == Some(Rung::Write) && self.devices[d].known_rung == Some(Rung::Write);
        if !allowed {
            self.run.add("refused_by_rung", report.refused.len() as u64);
            self.devices[d].refused.extend(report.refused.iter().map(|(s, _)| s.clone()));
            self.devices[d].looked = None;
        }
        if let Some((s, why)) = report.refused.first() {
            if allowed && !self.mixed(d) {
                return Err(self.failure(Kind::Refused, format!("a commit was refused at {}: {why}", show(s))));
            }
        }
        Ok(())
    }

    // whether anything waits that is not marked as refused
    fn waits(&self, d: usize) -> bool {
        let dev = &self.devices[d];
        !dev.stage.is_empty() && (dev.refused.is_empty() || dev.stage.spots().iter().any(|s| !dev.refused.iter().any(|r| r == s || s.inside(r))))
    }

    // files put back show in the folder as the store holds them again
    fn arrive(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        let here: Vec<Spot> = dev.coming.iter().filter(|(s, c)| dev.own.read(&s.path) == Some(**c)).map(|(s, _)| s.clone()).collect();
        for s in here {
            if let Some(c) = dev.coming.remove(&s) {
                dev.looked = None;
                if let Some(dir) = parent(&s) {
                    dev.view.dirs.insert(dir);
                }
                dev.view.files.entry(s).or_insert((c, None));
            }
        }
    }

    // with nothing waiting: the store against what the person did
    fn check(&mut self, d: usize) -> Result<(), Fail<Kind>> {
        if self.waits(d) {
            return Ok(());
        }
        let dev = &self.devices[d];
        // nothing done and nothing stored since the folder was last read. A
        // deletion may still be new to Trash's check: how often a store's count
        // moves is its own affair
        if dev.looked == Some((dev.own.generation(), dev.space_seen)) {
            self.run.add("exact_checks", (!self.mixed(d)) as u64);
            self.check_trash(d)?;
            self.look(d);
            return Ok(());
        }
        let mut rows: BTreeMap<Spot, Vec<(Content, bool)>> = BTreeMap::new();
        if !dev.mixed {
            for (path, c, conflict) in dev.own.files() {
                rows.entry(Spot::own(&path)).or_default().push((c, conflict));
            }
        }
        if !dev.space_mixed {
            for (p, c) in &dev.space {
                rows.entry(spot(true, p)).or_default().push((*c, p.contains(" (conflict")));
            }
        }
        // what was refused stays on the device, unlike the store until the
        // person changes it again
        let marked = |s: &Spot| dev.refused.iter().any(|r| r == s || s.inside(r));
        let covered = |s: &Spot| {
            !marked(s)
                && match s.root {
                    Root::Own => !dev.mixed,
                    Root::Space(_) => !dev.space_mixed && dev.rung == dev.known_rung && dev.known_rung.is_some(),
                }
        };
        let mut wrong = None;
        for (s, (c, _)) in dev.view.files.iter().filter(|(s, _)| covered(s) && !litter(s.name(), false)) {
            // a conflict copy takes the name itself once the other goes
            let holds = |s: &Spot| rows.get(s).is_some_and(|r| r.iter().any(|x| x.0 == *c));
            if !holds(s) && !unconflicted(s).is_some_and(|b| holds(&b)) {
                let held = rows.get(s).map(|r| r.iter().map(|x| x.0.id).collect::<Vec<_>>());
                wrong = Some(format!("{} should hold content {}, the store has {held:?}", show(s), c.id));
                break;
            }
        }
        if wrong.is_none() {
            let was_conflict = |s: &Spot, c: Content| dev.view.files.iter().any(|(v, f)| f.0 == c && unconflicted(v).as_ref() == Some(s));
            let extra = rows.iter().find(|(s, r)| covered(s) && !dev.view.files.contains_key(s) && r.iter().any(|x| !x.1 && !was_conflict(s, x.0)));
            wrong = extra.map(|(s, r)| format!("the store has {} (content {}), which the folder no longer showed", show(s), r[0].0.id));
        }
        self.run.add("exact_checks", (!self.mixed(d)) as u64);
        match wrong {
            // a space's file another member changed is not ours to compare
            Some(w) => Err(self.failure(Kind::Differs, w)),
            None => {
                self.check_trash(d)?;
                self.look(d);
                Ok(())
            }
        }
    }

    // the program ends partway through a commit; what it had sealed as
    // staged saves (the own files' only) is taken in at the next start
    fn crash(&mut self, d: usize, calls: u32) -> Result<(), Fail<Kind>> {
        let keep: Vec<(Spot, StageId, Option<VersionId>)> = self.devices[d].stage.staged_files().into_iter().filter(|(s, _, _)| !litter(s.name(), false)).collect();
        let now = self.now;
        self.retree(d);
        let dev = &mut self.devices[d];
        let mut batch = dev.stage.take(&dev.tree, now);
        self.run.add("crashes_mid_commit", (!batch.is_empty()) as u64);
        self.devices[d].trouble = Trouble::Down(calls);
        self.run_batch(d, &mut batch);
        self.run.say(|| format!("device {d} stops {calls} calls into a commit, and starts again"));
        self.devices[d].trouble = Trouble::None;
        self.devices[d].stage = Stage::new();
        // a put back not yet made is forgotten with the program: the files
        // stay in Trash
        for (_, c) in std::mem::take(&mut self.devices[d].coming) {
            self.live.remove(&c);
        }
        self.devices[d].refused.clear();
        self.devices[d].looked = None;
        self.devices[d].open.clear();
        for (s, id, base) in keep {
            let c = self.staged[&id];
            let World { devices, staged, .. } = self;
            match s.root {
                Root::Own => {
                    self.run.count("saves_taken_after_crash");
                    devices[d].own.with_store(staged, &mut |store| {
                        // a name the store takes no save under keeps its staged file
                        let _ = store.put_on(&s, id, base);
                    });
                }
                Root::Space(_) => {
                    if !self.space.files.values().any(|x| *x == c) {
                        self.run.count("space_saves_dropped_by_crash");
                        self.live.remove(&c);
                    }
                }
            }
        }
        self.tell_unasked(d, self.run.at() as u64);
        self.read(d);
        // a deletion the program ended before committing never happened: the
        // file shows again, and Trash owes it nothing
        let dev = &mut self.devices[d];
        dev.binned.retain(|s, c| dev.view.files.get(s).is_none_or(|f| f.0 != *c));
        Ok(())
    }

    fn thin(&mut self, d: usize) -> Result<(), Fail<Kind>> {
        let now = self.now;
        let Some(replica) = self.devices[d].own.replica() else { return Ok(()) };
        let listed = |r: &Replica| r.rows().map(|(n, v, _)| (n, v.id)).collect::<Vec<_>>();
        let before = listed(replica);
        let heads = commonty_storage_core::index::heads(&replica.index);
        let v = &replica.index.versions;
        let mut gone = Vec::new();
        let mut start = 0;
        while start < v.len() {
            let end = start + v[start..].partition_point(|x| x.path == v[start].path);
            let times: Vec<u64> = v[start..end].iter().map(|x| x.time).collect();
            let keep = thin(&times, &heads[start..end], now + 400 * 86_400, &Policy::Thin { all_for: 86_400, daily_for: 30 * 86_400 });
            gone.extend((start..end).filter(|i| !keep[i - start]).map(|i| v[i].id));
            start = end;
        }
        if gone.is_empty() {
            return Ok(());
        }
        self.run.add("forgotten", gone.len() as u64);
        replica.forget(&gone);
        let after = listed(replica);
        if before != after {
            return Err(self.failure(Kind::Retention, format!("listed before {before:?}, after {after:?}")));
        }
        Ok(())
    }

    fn all(&mut self, steps: &[Step]) -> Result<(), Fail<Kind>> {
        for (i, step) in steps.iter().enumerate() {
            self.run.step(i);
            self.step(*step)?;
        }
        self.run.step(steps.len());
        let files = self.finish()?;
        self.run.add("conflict_copies", files.iter().filter(|x| x.0.path.contains(" (conflict")).count() as u64);
        self.run.say(|| format!("at the end: {}", files.iter().map(|(s, c)| format!("{}={c}", show(s))).collect::<Vec<_>>().join(", ")));
        Ok(())
    }

    // faults stop: everything waiting commits, everyone syncs, and all must hold
    fn finish(&mut self) -> Result<Vec<(Spot, u64)>, Fail<Kind>> {
        for b in &mut self.boxes {
            b.deaf = 0;
        }
        for store in self.account.iter().flat_map(|a| &a.boxes) {
            store.inner.offline.store(false, Ordering::SeqCst);
            store.stop_holding();
        }
        self.run.say(|| "the faults stop".into());
        for d in 0..self.devices.len() {
            self.devices[d].trouble = Trouble::None;
            self.close(d);
            if self.learn(d) {
                self.read_space(d);
                self.show_space(d);
            }
            for _ in 0..6 {
                if !self.waits(d) {
                    break;
                }
                self.now += 61;
                self.commit(d)?;
            }
            if self.waits(d) {
                let waiting: Vec<String> = self.devices[d].stage.spots().iter().map(show).collect::<BTreeSet<_>>().into_iter().collect();
                return Err(self.failure(Kind::Stuck, format!("device {d} still waits on {waiting:?}")));
            }
            self.check(d)?;
        }
        for _ in 0..2 {
            for d in 0..self.devices.len() {
                self.tell_unasked(d, 1);
            }
            for d in 0..self.devices.len() {
                self.sync(d);
            }
        }
        let mut all: Vec<Vec<(Spot, u64)>> = Vec::new();
        let mut listed: HashSet<Content> = self.space.files.values().copied().collect();
        for dev in &self.devices {
            let mut rows = Vec::new();
            for (path, c, _) in dev.own.files() {
                listed.insert(c);
                rows.push((Spot::own(&plain_conflict(&path)), c.id));
            }
            rows.sort();
            all.push(rows);
        }
        if let Some(d) = (1..all.len()).find(|d| all[*d] != all[0]) {
            return Err(self.failure(Kind::Disagree, format!("device 0 lists {:?}, device {d} {:?}", all[0], all[d])));
        }
        self.land();
        self.newcomer(&all[0])?;
        for dev in &self.devices {
            for s in &dev.refused {
                if let Some(Staged::File { stage: Some(id), .. }) = dev.stage.staged(s) {
                    listed.extend(self.staged.get(&id));
                }
            }
        }
        if let Some(c) = self.live.iter().copied().find(|c| !listed.contains(c)) {
            let kept = self.devices.iter().any(|d| d.own.holds(c));
            return Err(if kept {
                self.failure(Kind::Unseen, format!("content {} is in history only: it was replaced by someone who never saw it", c.id))
            } else {
                self.failure(Kind::Lost, format!("content {} is nowhere, and nobody who saw it removed it", c.id))
            });
        }
        let mut files = all.swap_remove(0);
        files.extend(self.space.files.iter().map(|(p, c)| (spot(true, p), c.id)));
        Ok(files)
    }
}

// something new under a name: Trash owes nothing for what was deleted there
fn unbin(binned: &mut BTreeMap<Spot, Content>, s: &Spot) {
    let base = |s: &Spot| unconflicted(s).unwrap_or_else(|| s.clone());
    let name = base(s);
    binned.retain(|k, _| base(k) != name);
}

// "a (conflict from d2).txt" -> "a.txt"
fn unconflicted(s: &Spot) -> Option<Spot> {
    let (a, rest) = s.path.split_once(" (conflict")?;
    let b = rest.split_once(')')?.1;
    Some(Spot { root: s.root.clone(), path: format!("{a}{b}") })
}

fn own_only(op: &Op) -> bool {
    op.roots().iter().all(|r| **r == Root::Own)
}

fn plain_conflict(name: &str) -> String {
    match (name.find(" (conflict from "), name.rfind(')')) {
        (Some(a), Some(b)) if b > a => format!("{} (conflict){}", &name[..a], &name[b + 1..]),
        _ => name.into(),
    }
}

fn spots_of(ev: &Event) -> Vec<Spot> {
    let spot = |t: &Target| match t {
        Target::Store(s) => Some(s.clone()),
        _ => None,
    };
    match ev {
        Event::Renamed { from, to } => [spot(from), spot(to)].into_iter().flatten().collect(),
        Event::Deleted { at } | Event::Made { at } | Event::Wrote { at, .. } => spot(at).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn describe_event(ev: &Event) -> String {
    let at = |t: &Target| match t {
        Target::Store(s) => show(s),
        t => format!("{t:?}"),
    };
    match ev {
        Event::Renamed { from, to } => format!("rename {} to {}", at(from), at(to)),
        Event::Deleted { at: s } => format!("delete {}", at(s)),
        Event::Wrote { at: s, .. } => format!("write {}", at(s)),
        Event::Made { at: s } => format!("make folder {}", at(s)),
        other => format!("{other:?}"),
    }
}

fn describe(op: &Op) -> String {
    match op {
        Op::MakeFolder { at } => format!("make folder {}", show(at)),
        Op::Rename { from, to, over, then } => format!("rename {} to {}{}{}", show(from), show(to), if over.is_some() { " over a file" } else { "" }, if then.is_some() { " then save" } else { "" }),
        Op::RenameFolder { from, to } => format!("rename folder {} to {}", show(from), show(to)),
        Op::Copy { from, to, then } => format!("copy {} to {}{}", show(from), show(to), if then.is_some() { " then save" } else { "" }),
        Op::Put { at, base, .. } => format!("save {}{}", show(at), if base.is_none() { " as new" } else { "" }),
        Op::Delete { at, folder, .. } => format!("delete {}{}", if *folder { "folder " } else { "" }, show(at)),
        Op::Restore { at, .. } => format!("restore {}", show(at)),
    }
}
