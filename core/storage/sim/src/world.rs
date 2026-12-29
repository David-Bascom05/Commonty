//! The world a script runs in: devices with the real drive stage over their
//! own files and a shared space, three boxes their indexes meet on, and the
//! reference model that says what must hold.
//!
//! The model is each device's folder as its person sees it, and the set of
//! contents saved and not yet replaced or removed by someone who saw them.
use crate::content::Content;
use commonty_sim::{Fail, Model, Run};
use crate::remote::{Faulty, Files, Replica, Stop, Trouble};
use crate::real::Real;
use crate::script::{self, Config, Step, Trouble as T};
use crate::shared::{Call, SpaceFiles, RECORD, THING};
use commonty_accounts_core::access::Rung;
use commonty_drive::names::System;
use commonty_drive::space::{version_id, SpaceStore};
use commonty_drive::commit::{self, own_only, Kept};
use commonty_drive::quit::{self, Entry, Log};
use commonty_drive::stage::{litter, Batch, Event, Op, Stage, Staged, Target, SETTLE_DELETE};
use commonty_drive::store::{DriveStore, Made, Root, Spot, StageId};
use commonty_drive::tree::{build, File, Id, Sources, Space, Tree};
use commonty_drive::VersionId;
use commonty_storage_core::history::{thin, Policy};
use commonty_storage_core::index::Index;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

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
    /// an assertion inside the drive does not hold
    Broken,
    /// one save became two files over a quit
    Twice,
    /// a change sent before a quit was left half made
    Undone,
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
        let real = self.real;
        let make = |d| -> Box<dyn Files> { if real { Box::new(Real::new()) } else { Box::new(Replica::new(d)) } };
        let mut w = World::new(shape, make, run);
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
    space: BTreeMap<String, (Content, u64)>,
    space_seen: usize,
    // how far the view is of the space's changes
    looked: usize,
    // files this device moved since its view was taken and where to, and
    // what the folder showed at the names those moves touched
    moved: Vec<(Content, Spot, bool)>,
    showed: Vec<(Spot, Content)>,
    // conflict copies removed after storage gave them the plain name, where
    // a change waiting here hid them
    under: Vec<(Spot, Content)>,
    trouble: Cell<Trouble>,
    // the calls written down before they were sent
    log: RefCell<Vec<Entry>>,
    // every file the drive here put aside out of a circle of names: where, and
    // what it held
    aside: Vec<(Spot, Option<Content>)>,
    skew: i64,
    // every content this device has shown or saved
    known: BTreeSet<Content>,
    // the view is not exactly the store's: others' changes came in while
    // changes waited, or the program crashed
    mixed: bool,
    space_mixed: bool,
    open: Vec<Spot>,
    // bytes written into a file still open: not saved until it closes
    unclosed: Vec<Content>,
}

// the lines on a device's disk: none is written once its program stopped
struct Lines<'a> {
    lines: &'a RefCell<Vec<Entry>>,
    trouble: &'a Cell<Trouble>,
}

impl Log for Lines<'_> {
    fn add(&self, line: &Entry) -> Result<(), String> {
        if self.trouble.get() == Trouble::Gone {
            return Err("the program stopped".into());
        }
        self.lines.borrow_mut().push(line.clone());
        Ok(())
    }
}

struct Boxed {
    index: Index,
    deaf: u32,
}

struct World<'r> {
    run: &'r mut Run,
    now: u64,
    devices: Vec<Device>,
    space: SpaceFiles,
    boxes: Vec<Boxed>,
    delayed: Vec<(usize, Index)>,
    staged: BTreeMap<StageId, Content>,
    stage_seq: u64,
    content_seq: u64,
    live: BTreeSet<Content>,
    // what each name last held when it was deleted
    past: BTreeMap<Spot, Content>,
    // what was saved last, by anyone
    last: Option<Content>,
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
            .map(|i| Device { own: make(i as u64 + 1), stage: Stage::new(), tree: Tree::default(), view: View::default(), space: BTreeMap::new(), space_seen: 0, trouble: Cell::default(), log: RefCell::default(), aside: Vec::new(), skew: 0, known: BTreeSet::new(), mixed: false, space_mixed: false, open: Vec::new(), looked: 0, moved: Vec::new(), showed: Vec::new(), under: Vec::new(), unclosed: Vec::new() })
            .collect();
        let mut w = World {
            now: T0,
            devices,
            space: SpaceFiles::default(),
            boxes: (0..BOXES).map(|_| Boxed { index: Index::default(), deaf: 0 }).collect(),
            delayed: Vec::new(),
            staged: BTreeMap::new(),
            stage_seq: 0,
            content_seq: 0,
            live: BTreeSet::new(),
            past: BTreeMap::new(),
            last: None,
            run,
            names: shape.names,
            dirs: shape.dirs,
        };
        for d in 0..w.devices.len() {
            w.read(d);
        }
        w
    }

    // the tree rebuilt from what the device holds
    fn retree(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        let own = dev.own.listing();
        let files = dev.space.iter().map(|(p, (c, t))| File { path: p.clone().into_bytes(), version: Some(version_id(p, c.bytes_hash(), *t)), size: c.len, time: *t, conflict: p.contains(" (conflict") }).collect();
        let spaces = vec![Space { record: RECORD.into(), name: "Home".into(), rung: Rung::Write, files_hidden: false, files, folders: vec![] }];
        dev.tree = build(&Sources { files: own.files, folders: own.folders, spaces, ..Default::default() }, System::Linux);
        for v in dev.stage.versions() {
            if let Some(w) = dev.own.follow(v).filter(|w| *w != v) {
                dev.stage.tell(v, w);
            }
        }
        dev.stage.listed(&dev.tree, self.now);
    }

    // the folder as the store now holds it, becoming what the person sees
    fn look(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        let mut view = View::default();
        let own = dev.own.listing();
        let versions: BTreeMap<&[u8], Option<VersionId>> = own.files.iter().map(|f| (f.path.as_slice(), f.version)).collect();
        for (path, c, _) in dev.own.files() {
            view.files.insert(Spot::own(&path), (c, versions.get(path.as_bytes()).copied().flatten()));
        }
        view.dirs.extend(own.folders.iter().map(|p| Spot::own(&String::from_utf8_lossy(p))));
        for (p, (c, t)) in &dev.space {
            view.files.insert(spot(true, p), (*c, Some(version_id(p, c.bytes_hash(), *t))));
        }
        let parents: Vec<Spot> = view.files.keys().filter_map(parent).collect();
        view.dirs.extend(parents);
        dev.known.extend(view.files.values().map(|f| f.0));
        dev.view = view;
        dev.mixed = false;
        dev.space_mixed = false;
        dev.looked = dev.space_seen;
        dev.moved.clear();
        dev.showed.clear();
        dev.under.clear();
    }

    fn read_space(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        dev.space = self.space.files.clone();
        dev.space_seen = self.space.log.len();
    }

    fn read(&mut self, d: usize) {
        self.read_space(d);
        self.retree(d);
        self.look(d);
    }

    fn publish(&mut self, d: usize, fault: u64) {
        let Some(replica) = self.devices[d].own.replica() else { return };
        for (i, b) in self.boxes.iter_mut().enumerate() {
            if b.deaf > 0 {
                b.deaf -= 1;
                // late, and more than once: merging must not care
                if fault % 2 == 0 {
                    self.delayed.push((i, replica.index.clone()));
                }
                continue;
            }
            b.index = commonty_storage_core::index::merge(&b.index, &replica.index);
        }
    }

    fn sync(&mut self, d: usize) {
        self.run.count("syncs");
        let midway = !self.devices[d].stage.is_empty();
        let from = (self.run.at() + d) % BOXES;
        if let Some(replica) = self.devices[d].own.replica() {
            replica.take_in(&self.boxes[from].index);
        }
        self.read_space(d);
        self.retree(d);
        if midway {
            self.run.count("midway_syncs");
            self.devices[d].mixed = true;
            self.devices[d].space_mixed = true;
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
        Content { id: self.content_seq, len, file: self.content_seq }
    }

    // the same bytes as `old`, saved as a file of their own
    fn again(&mut self, old: Content) -> Content {
        self.content_seq += 1;
        Content { file: self.content_seq, ..old }
    }

    fn mixed(&self, d: usize) -> bool {
        self.devices[d].mixed || self.devices[d].space_mixed
    }

    // whether the file the person sees at `s` is the one the drive has
    // there: not so once another's change came in mid-session
    fn current(&self, d: usize, s: &Spot) -> bool {
        let dev = &self.devices[d];
        // a conflict copy's name changes as the file beside it leaves
        let copy = unconflicted(s).is_some();
        let seen = dev.view.files.get(s).map(|f| f.0);
        // one moved here and saved by another device since shows that save
        if let Some(Staged::File { stage: None, origin: Some((o, Some(v))) }) = dev.stage.staged(s) {
            return match o.root {
                Root::Own => dev.own.content(v) == seen,
                Root::Space(_) => dev.space.get(&o.path).is_some_and(|(c, t)| Some(*c) == seen && version_id(&o.path, c.bytes_hash(), *t) == v),
            };
        }
        if (!self.mixed(d) && !copy) || dev.stage.pending(s) {
            return true;
        }
        let stored = match s.root {
            Root::Own => dev.own.read(&s.path),
            Root::Space(_) => dev.space.get(&s.path).map(|x| x.0),
        };
        stored == dev.view.files.get(s).map(|f| f.0)
    }

    fn record(&mut self, d: usize, ev: Event) -> Result<bool, Fail<Kind>> {
        let now = self.now;
        let dev = &mut self.devices[d];
        let before = dev.stage.state();
        let r = dev.stage.record(&dev.tree, ev.clone(), PROGRAM, now);
        if r.is_err() && dev.stage.state() != before {
            return Err(self.failure(Kind::Broken, format!("refused and yet it changed something: {}", describe_event(&ev))));
        }
        match r {
            Ok(_) => Ok(true),
            // another's change arriving mid-session may have taken it away
            Err(_) if dev.mixed || dev.space_mixed => Ok(false),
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
        // after a sync a name with nothing staged shows what storage lists
        // there, also one that was empty when the person last looked
        let dev = &mut self.devices[d];
        if dev.mixed && s.root == Root::Own && !dev.stage.pending(s) && !dev.view.files.contains_key(s) {
            let v = dev.own.listing().files.iter().find(|f| f.path == s.path.as_bytes()).and_then(|f| f.version);
            if let Some((_, c, _)) = dev.own.files().into_iter().find(|f| f.0 == s.path) {
                dev.known.insert(c);
                dev.view.files.insert(s.clone(), (c, v));
            }
        }
        let seen = self.devices[d].view.files.get(s).copied();
        let ok = if self.current(d, s) {
            self.record(d, Event::Wrote { at: Target::Store(s.clone()), stage })?
        } else {
            // the file was opened at what the person saw: the version goes with it
            let now = self.now;
            let dev = &mut self.devices[d];
            dev.stage.wrote_on(&dev.tree, s.clone(), stage, seen.and_then(|f| f.1), PROGRAM, now).is_ok()
        };
        if ok {
            // new bytes on a file that was moved: that file still, as moved
            let on = seen.and_then(|f| self.moved_with(d, s, f.0));
            let dev = &mut self.devices[d];
            dev.moved.extend(on.map(|shared| (c, s.clone(), shared)));
            if let Some((old, _)) = dev.view.files.insert(s.clone(), (c, seen.and_then(|f| f.1))) {
                dev.showed.push((s.clone(), old));
                self.live.remove(&old);
            }
            dev.known.insert(c);
            if !litter(s.name(), false) {
                self.live.insert(c);
            }
            if dev.open.contains(s) {
                dev.unclosed.push(c);
            }
        }
        Ok(ok)
    }

    fn close(&mut self, d: usize) {
        self.devices[d].unclosed.clear();
        for s in std::mem::take(&mut self.devices[d].open) {
            let now = self.now;
            self.devices[d].stage.unhold(&s, now);
            self.run.say(|| format!("device {d} closes {}", show(&s)));
        }
    }

    // whether the file the folder shows at `s` was moved there, and if so
    // whether it came out of a space, by however many moves
    fn moved_with(&self, d: usize, s: &Spot, c: Content) -> Option<bool> {
        self.devices[d].moved.iter().rev().find(|m| m.1 == *s && m.0 == c).map(|m| m.2)
    }

    fn moved(&mut self, d: usize, from: &Spot, to: &Spot) {
        // what storage holds at the target now stays there if the move is not made
        let held = match &to.root {
            Root::Own => self.devices[d].own.read(&to.path),
            Root::Space(_) => self.space.files.get(&to.path).map(|f| f.0),
        };
        self.devices[d].showed.extend(held.map(|c| (to.clone(), c)));
        // and a conflict copy of the name takes it once that one leaves
        let copies: Vec<(Spot, Content)> = self.devices[d].view.files.iter().filter(|(v, _)| unconflicted(v).as_ref() == Some(to)).map(|(_, f)| (to.clone(), f.0)).collect();
        self.devices[d].showed.extend(copies);
        let held = self.devices[d].view.files.get(from).map(|f| f.0);
        let shared = matches!(from.root, Root::Space(_)) || held.and_then(|c| self.moved_with(d, from, c)) == Some(true);
        let dev = &mut self.devices[d];
        for s in [from, to] {
            dev.showed.extend(dev.view.files.get(s).map(|f| (s.clone(), f.0)));
        }
        dev.moved.extend(held.map(|c| (c, to.clone(), shared)));
        // a hold goes with the file, as the stage moves it
        for o in dev.open.iter_mut().filter(|o| *o == from) {
            *o = to.clone();
        }
        if let Some(f) = dev.view.files.remove(from) {
            if let Some((old, _)) = dev.view.files.insert(to.clone(), f) {
                self.live.remove(&old);
            }
        }
    }

    fn removed(&mut self, d: usize, s: &Spot) {
        if let Some((old, _)) = self.devices[d].view.files.remove(s) {
            if let Some(b) = unconflicted(s).filter(|b| self.devices[d].stage.pending(b) && b.root == Root::Own && self.devices[d].own.read(&b.path) == Some(old)) {
                self.devices[d].under.push((b, old));
            }
            self.live.remove(&old);
            self.past.insert(s.clone(), old);
            self.devices[d].showed.push((s.clone(), old));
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
            Step::Save { dev, name, space } | Step::SaveAlike { dev, name, space } => {
                let d = dev as usize % n;
                let s = self.place(d, name, space);
                let again = match step {
                    Step::SaveAlike { .. } => self.last,
                    // now and then a file made again just as it was
                    _ => self.past.get(&s).copied().filter(|_| (name >> 5) % 4 == 0),
                };
                let c = match again {
                    Some(old) => self.again(old),
                    None => self.next_content(name >> 4),
                };
                if self.write(d, &s, c)? {
                    self.last = Some(c);
                    self.run.add("same_bytes_again", again.is_some() as u64);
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
                    // every open file's handle goes with the folder, one
                    // deleted while open too (app/tauri drive/fs.rs rename)
                    for o in self.devices[d].open.iter_mut().filter(|o| o.inside(&from)) {
                        *o = o.moved(&from, &to);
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
                let Some(s) = self.dir(d, dir) else { return Ok(()) };
                if self.mixed(d) {
                    return Ok(());
                }
                if self.record(d, Event::Deleted { at: Target::Store(s.clone()) })? {
                    let inside: Vec<Spot> = self.devices[d].view.files.keys().filter(|k| k.inside(&s)).cloned().collect();
                    for f in inside {
                        self.removed(d, &f);
                    }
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
                self.devices[d].trouble.set(match what {
                    T::Down(c) => Trouble::Down(c as u32),
                    T::Lost(c) => Trouble::Lost(c as u32),
                });
                self.run.say(|| match what {
                    T::Down(c) => format!("device {d} loses the connection after {c} more calls"),
                    T::Lost(c) => format!("device {d} will lose the answer of a call that lands ({c} calls from now)"),
                });
            }
            Step::Crash { dev, calls } => {
                let d = dev as usize % n;
                self.crash(d, calls as u32)?;
            }
            Step::Box { which, what } => {
                let b = &mut self.boxes[which as usize % BOXES];
                if what == 0 {
                    b.index = Index::default();
                    self.run.count("box_wipes");
                } else {
                    b.deaf = what as u32 * 2;
                }
                for (i, index) in std::mem::take(&mut self.delayed).into_iter().rev() {
                    self.boxes[i].index = commonty_storage_core::index::merge(&self.boxes[i].index, &index);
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
            Step::Thin { dev } => {
                let d = dev as usize % n;
                self.thin(d)?;
            }
        }
        Ok(())
    }

    // one turn of the drive's worker, in the drive's own order
    // (core/drive commit.rs): the own files' calls, then the spaces'
    fn run_batch(&mut self, d: usize, batch: &mut Batch) {
        for (from, to, base) in batch.asides() {
            let dev = &mut self.devices[d];
            let held = match from.root {
                Root::Own => base.and_then(|v| dev.own.content(v)),
                Root::Space(_) => dev.space.get(&from.path).map(|f| f.0),
            };
            dev.aside.push((to, held));
        }
        while batch.more() {
            self.run_turn(d, batch);
        }
    }

    fn run_turn(&mut self, d: usize, batch: &mut Batch) {
        let World { devices, staged, run, now, .. } = self;
        let dev = &mut devices[d];
        dev.own.set_time((*now as i64 + dev.skew).max(0) as u64);
        let trouble = &dev.trouble;
        let log = Lines { lines: &dev.log, trouble };
        let mut lost_answers = 0;
        let lost = &mut lost_answers;
        dev.own.with_store(staged, &mut |s| {
            commit::run_own(batch, &mut Faulty { inner: s, trouble, lost }, &log);
        });
        run.add("lost_answers", lost_answers);
        if batch.ops().all(own_only) {
            return;
        }
        self.through_space(d, &mut |s, log| commit::run_spaces(batch, s, log));
    }

    // calls through the space's real store, with this device's trouble
    fn through_space(&mut self, d: usize, f: &mut dyn FnMut(&mut dyn DriveStore, &dyn Log)) {
        let World { devices, space, staged, run, now, .. } = self;
        let dev = &mut devices[d];
        let mut lost_answers = 0;
        let listing = [Space {
            record: RECORD.into(),
            name: "Home".into(),
            rung: Rung::Write,
            files_hidden: false,
            files: vec![],
            folders: vec![],
        }];
        let things: BTreeMap<Spot, String> = dev.space.keys().map(|p| (spot(true, p), THING.into())).collect();
        let bytes: &BTreeMap<StageId, Content> = staged;
        let reader = |id: StageId| -> std::io::Result<Box<dyn std::io::Read>> {
            let c = bytes.get(&id).ok_or_else(|| std::io::Error::other("no staged bytes"))?;
            Ok(Box::new(std::io::Cursor::new(c.token())))
        };
        let call = Call {
            space: RefCell::new(space),
            own: RefCell::new(&mut *dev.own),
            trouble: &dev.trouble,
            lost: RefCell::new(&mut lost_answers),
            device: d,
            now: *now,
        };
        let log = Lines { lines: &dev.log, trouble: &dev.trouble };
        let sending = |m: &Made| log.add(&Entry::Makes(m.clone()));
        f(&mut SpaceStore { spaces: &call, listing: &listing, things: &things, staged: &reader, sending: &sending }, &log);
        if space.log[dev.space_seen..].iter().any(|c| c.device != d) {
            dev.space_mixed = true;
        }
        run.add("lost_answers", lost_answers);
    }

    fn commit(&mut self, d: usize) -> Result<(), Fail<Kind>> {
        let now = self.now;
        let dev = &mut self.devices[d];
        // another member wrote in the space since it was last read here
        dev.space_mixed |= self.space.log[dev.space_seen..].iter().any(|c| c.device != d);
        let mut batch = dev.stage.take(&dev.tree, now);
        if let Some(why) = batch.broken() {
            return Err(self.failure(Kind::Broken, why));
        }
        if !batch.is_empty() {
            self.run.add("calls", batch.ops().count() as u64);
            if self.run.telling() {
                let calls: Vec<String> = batch.ops().map(describe).collect();
                self.run.say(|| format!("device {d} commits: {}", calls.join("; ")));
            }
            self.run_batch(d, &mut batch);
        }
        let dev = &mut self.devices[d];
        let report = dev.stage.finish(batch, now);
        for q in &report.questions {
            dev.stage.answer(&dev.tree, &q.program, true, now);
        }
        if let Some(why) = &report.later {
            self.run.say(|| format!("device {d}: put off ({why})"));
        }
        self.read_space(d);
        self.retree(d);
        let dev = &mut self.devices[d];
        if !dev.stage.asks() {
            dev.log.get_mut().clear();
        }
        // a file moved and not written shows what another device saved in it
        for s in dev.stage.spots() {
            if let Some(Staged::File { stage: None, origin: Some((Spot { root: Root::Own, .. }, Some(v))) }) = dev.stage.staged(&s) {
                if let (Some(c), Some(f)) = (dev.own.content(v), dev.view.files.get_mut(&s)) {
                    f.0 = c;
                    dev.known.insert(c);
                    dev.moved.push((c, s.clone(), false));
                }
            }
        }
        // a conflict copy's name changes as the file beside it leaves, and
        // the folder shows it so
        let files = dev.own.files();
        let mut listed: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
        listed.sort();
        for (path, c, _) in files {
            let now = Spot::own(&path);
            let shown = |k: &Spot| dev.stage.pending(k);
            if dev.view.files.contains_key(&now) || shown(&now) {
                continue;
            }
            let was = dev.view.files.iter().find(|(k, f)| f.0 == c && !shown(k) && listed.binary_search(&k.path).is_err() && k.root == Root::Own && unconflicted(k).is_some_and(|b| b == now || unconflicted(&now).as_ref() == Some(&b))).map(|(k, _)| k.clone());
            if let Some(f) = was.and_then(|k| dev.view.files.remove(&k)) {
                dev.view.files.insert(now, f);
            }
        }
        // a space keeps no empty folder: it goes from the folder too
        let gone: Vec<Spot> = self.devices[d].view.dirs.iter().filter(|s| !self.has_dir(d, s)).cloned().collect();
        for s in gone {
            self.devices[d].view.dirs.remove(&s);
        }
        // the boxes are told now and then, as a device's flushes go
        if self.run.at() % 4 == 0 {
            self.publish(d, self.run.at() as u64);
        }
        if let Some((s, why)) = report.refused.first() {
            if !self.mixed(d) {
                return Err(self.failure(Kind::Refused, format!("a commit was refused at {}: {why}", show(s))));
            }
        }
        Ok(())
    }

    // what others saved in place of `c`, in the space or in the person's own
    // files, and whether they removed it
    fn later(&mut self, d: usize, c: Content) -> (Vec<Content>, bool) {
        let mut newer = vec![c];
        let mut gone = false;
        for i in 0.. {
            let Some(x) = newer.get(i).copied() else { break };
            let mut found = Vec::new();
            for change in self.space.log.iter().filter(|o| o.device != d && o.was == Some(x)) {
                gone |= change.now.is_none();
                found.extend(change.now);
            }
            if let Some(r) = self.devices[d].own.replica() {
                let is = |v: &&commonty_storage_core::index::Version| Content::of_hash(&v.content) == Some(x) && !v.deleted;
                let versions: Vec<VersionId> = r.index.versions.iter().filter(is).map(|v| v.id).collect();
                for v in r.index.versions.iter().filter(|v| v.id.device != r.device && v.parent.is_some_and(|p| versions.contains(&p))) {
                    gone |= v.deleted;
                    found.extend((!v.deleted).then(|| Content::of_hash(&v.content)).flatten());
                }
                // two devices saved over one version at once, or one saved and
                // one removed it: which the file went on as cannot be told
                gone |= versions.iter().any(|v| r.index.versions.iter().filter(|c| c.parent == Some(*v)).count() > 1);
            }
            newer.extend(found.into_iter().filter(|f| !newer.contains(f)).collect::<Vec<_>>());
        }
        newer.remove(0);
        (newer, gone)
    }

    // with nothing waiting: the store against what the person did
    fn check(&mut self, d: usize) -> Result<(), Fail<Kind>> {
        if !self.devices[d].stage.is_empty() {
            return Ok(());
        }
        let moved = self.devices[d].moved.clone();
        let later: Vec<(Content, Spot, Vec<Content>, bool)> = moved.into_iter().map(|(c, to, shared)| {
            let (newer, gone) = self.later(d, c);
            // a space tells nothing of what became of a version: saved over
            // by another member, with the same bytes even, it is not followed,
            // and the move is not made
            let put = |o: &crate::shared::Change| o.device != d && o.was == Some(c);
            let gone = gone || shared && (!newer.is_empty() || self.space.log.iter().skip(self.devices[d].looked).any(put));
            (c, to, newer, gone)
        }).collect();
        let dev = &self.devices[d];
        let mut rows: BTreeMap<Spot, Vec<(Content, bool)>> = BTreeMap::new();
        if !dev.mixed {
            for (path, c, conflict) in dev.own.files() {
                rows.entry(Spot::own(&path)).or_default().push((c, conflict));
            }
        }
        for (p, (c, _)) in &dev.space {
            rows.entry(spot(true, p)).or_default().push((*c, p.contains(" (conflict")));
        }
        // the space's names another member changed since the view was taken,
        // a conflict copy counting with the name it is beside: the person has
        // not seen those
        let base = |s: Spot| unconflicted(&s).unwrap_or(s);
        let changes = self.space.log.iter().zip(&self.space.names);
        let touched: BTreeSet<Spot> = changes.skip(dev.looked).filter(|(c, _)| c.device != d).map(|(_, n)| base(spot(true, n))).collect();
        // a file that was moved goes as others have it by then: it is what
        // they saved over it, or, where they removed it first, the move is
        // not made and what it was to replace stays
        let theirs = |x: Content| later.iter().any(|(_, _, newer, _)| newer.contains(&x));
        // where a move is not made, its target keeps what storage still has
        // there: something the folder showed at that name since it was last
        // compared
        let showed = |s: &Spot, x: Content| dev.showed.iter().any(|(at, c)| at == s && *c == x);
        let covered = |s: &Spot| match s.root {
            Root::Own => !dev.mixed,
            Root::Space(_) => !touched.contains(&base(s.clone())),
        };
        let stayed = |s: &Spot, x: Content| later.iter().any(|(_, to, _, gone)| *gone && to == s) && showed(s, x);
        let mut wrong = None;
        for (s, (c, _)) in dev.view.files.iter().filter(|(s, _)| covered(s) && !litter(s.name(), false)) {
            // a conflict copy takes the name itself once the other goes
            let holds = |s: &Spot| rows.get(s).is_some_and(|r| r.iter().any(|x| x.0 == *c));
            // or another copy's name, as one beside it goes
            let copy = |b: &Spot| holds(b) || rows.iter().any(|(k, r)| unconflicted(k).as_ref() == Some(b) && r.iter().any(|x| x.0 == *c));
            let moved_on = later.iter().any(|(was, _, newer, gone)| was == c && match rows.get(s) {
                Some(r) => r.iter().any(|x| newer.contains(&x.0) || (*gone && showed(s, x.0))),
                None => *gone,
            });
            // saved on what the person saw where another's newer one had
            // arrived by then: that keeps the name, this one is beside it
            let beside = rows.get(s).is_some_and(|r| r.iter().any(|x| theirs(x.0) || stayed(s, x.0))) && rows.iter().any(|(k, r)| unconflicted(k).as_ref() == Some(s) && r.iter().any(|x| x.0 == *c));
            if !holds(s) && !unconflicted(s).is_some_and(|b| copy(&b)) && !moved_on && !beside {
                let held = rows.get(s).map(|r| r.iter().map(|x| x.0.id).collect::<Vec<_>>());
                wrong = Some(format!("{} should hold content {}, the store has {held:?}", show(s), c.id));
                break;
            }
        }
        if wrong.is_none() {
            let was_conflict = |s: &Spot, c: Content| dev.view.files.iter().any(|(v, f)| f.0 == c && unconflicted(v).as_ref() == Some(s));
            // storage's file under a new one of its name goes only by itself:
            // the folder did not show it there when that one was removed
            let under = |s: &Spot, x: Content| !dev.known.contains(&x) || dev.under.iter().any(|(at, c)| at == s && *c == x);
            // a copy whose name alone is another copy's of the same file: as many
            // with its bytes in the folder as in storage, not one more or less
            let named = |s: &Spot, x: Content| unconflicted(s).is_some_and(|b| {
                let of = |k: &Spot| unconflicted(k).as_ref() == Some(&b);
                let stored: usize = rows.iter().filter(|(k, _)| of(k)).map(|(_, r)| r.iter().filter(|y| y.0 == x).count()).sum();
                stored == dev.view.files.iter().filter(|(k, f)| of(k) && f.0 == x).count()
            });
            let unshown = |s: &Spot, x: &(Content, bool)| !x.1 && !named(s, x.0) && !under(s, x.0) && !was_conflict(s, x.0) && covered(s) && !theirs(x.0) && !stayed(s, x.0);
            let extra = rows.iter().find(|(s, r)| !dev.view.files.contains_key(s) && r.iter().any(|x| unshown(s, x)));
            wrong = extra.map(|(s, r)| format!("the store has {} (content {}), which the folder no longer showed", show(s), r[0].0.id));
        }
        self.run.add("exact_checks", (!self.mixed(d)) as u64);
        match wrong {
            Some(w) => Err(self.failure(Kind::Differs, w)),
            None => {
                self.look(d);
                Ok(())
            }
        }
    }

    // the program ends partway through a commit; the saves it had sealed on
    // the disk (core/drive commit.rs `kept`) land at the next start
    fn crash(&mut self, d: usize, calls: u32) -> Result<(), Fail<Kind>> {
        let keep: Vec<Kept> = commit::kept(&self.devices[d].stage);
        // a file still open for writing was not saved yet
        for c in std::mem::take(&mut self.devices[d].unclosed) {
            self.live.remove(&c);
        }
        let now = self.now;
        let how = [Stop::Before, Stop::Made, Stop::OnItsWay][(self.stage_seq % 3) as usize];
        let dev = &mut self.devices[d];
        let mut batch = dev.stage.take(&dev.tree, now);
        self.run.add("crashes_mid_commit", (!batch.is_empty()) as u64);
        self.devices[d].trouble.set(Trouble::Quit(calls, how));
        self.run_batch(d, &mut batch);
        self.run.say(|| format!("device {d} stops {calls} calls into a commit ({how:?}), and starts again"));
        let dev = &mut self.devices[d];
        dev.trouble.set(Trouble::None);
        dev.stage = Stage::new();
        dev.open.clear();
        // the first listing tells what became of the calls that were sent
        self.read_space(d);
        self.retree(d);
        let World { devices, staged, .. } = self;
        let Device { own, tree, log, .. } = &mut devices[d];
        let saved: Vec<Content> = keep.iter().filter_map(|k| staged.get(&k.stage).copied()).collect();
        let mut left = quit::Left::default();
        own.with_store(staged, &mut |store| {
            left = quit::after(log.get_mut(), keep.clone(), store, tree);
            left.put_back(store, &|r| *r == Root::Own);
            for k in left.saves.iter().filter(|k| k.at.root == Root::Own) {
                // a name the store takes no save under keeps its staged file
                drop(commit::land(k, store));
            }
        });
        self.through_space(d, &mut |store, _| {
            left.put_back(store, &|r| *r != Root::Own);
        });
        self.run.add("saves_taken_after_crash", left.saves.iter().filter(|k| k.at.root == Root::Own).count() as u64);
        self.publish(d, self.run.at() as u64);
        self.read(d);
        let mut undone = Vec::new();
        for again in left.again {
            let ev = again.change.clone();
            let now = self.now;
            let dev = &mut self.devices[d];
            let from = match &ev {
                Event::Renamed { from: Target::Store(s), .. } | Event::Deleted { at: Target::Store(s) } => Some((s.clone(), again.was)),
                _ => None,
            };
            match dev.stage.record_again(&dev.tree, &again, now) {
                Ok(true) => {
                    undone.extend(from);
                    self.run.count("changes_sent_and_made_after_a_quit");
                    self.run.say(|| format!("device {d} makes again: {}", describe_event(&ev)));
                }
                Ok(false) => {}
                Err(r) => return Err(self.failure(Kind::Refused, format!("sent before the crash and refused after it ({r:?}): {}", describe_event(&ev)))),
            }
        }
        // a space's go back in the drive and commit as any change does
        for k in left.saves.into_iter().filter(|k| k.at.root != Root::Own) {
            self.run.count("space_saves_taken_after_crash");
            let now = self.now;
            let dev = &mut self.devices[d];
            let path = &k.at.path;
            for (i, _) in path.match_indices('/') {
                let above = Spot { root: k.at.root.clone(), path: path[..i].to_string() };
                let _ = dev.stage.record(&dev.tree, Event::Made { at: Target::Store(above) }, PROGRAM, now);
            }
            let at = k.at.clone();
            match dev.stage.wrote_on(&dev.tree, k.at, k.stage, k.base, PROGRAM, now) {
                Ok(_) if dev.stage.pending(&at) => {}
                r => return Err(self.failure(Kind::Broken, format!("saved before the crash and not listed after it: {} ({r:?})", show(&at)))),
            }
        }
        if !self.devices[d].stage.is_empty() {
            self.now += SETTLE_DELETE + 1;
            self.commit(d)?;
            self.read(d);
        }
        self.after_quit(d, &saved, &undone)
    }

    // each save is there once, and what was sent is done: nothing stays under
    // the name it was to leave, or under one the drive made up on the way
    fn after_quit(&self, d: usize, saved: &[Content], undone: &[(Spot, Option<VersionId>)]) -> Result<(), Fail<Kind>> {
        let dev = &self.devices[d];
        let own = dev.own.files();
        let all: Vec<(Spot, Content)> = own.iter().map(|(p, c, _)| (Spot::own(p), *c)).chain(dev.space.iter().map(|(p, (c, _))| (spot(true, p), *c))).collect();
        // that very file: another of the same bytes may have the name by then
        let listed = dev.own.listing().files;
        let version = |s: &Spot| match s.root {
            Root::Own => listed.iter().find(|f| f.path == s.path.as_bytes()).and_then(|f| f.version),
            Root::Space(_) => dev.space.get(&s.path).map(|(c, t)| version_id(&s.path, c.bytes_hash(), *t)),
        };
        if let Some(c) = saved.iter().find(|c| all.iter().filter(|(_, x)| x == *c).count() > 1) {
            let at: Vec<String> = all.iter().filter(|(_, x)| x == c).map(|(s, _)| show(s)).collect();
            return Err(self.failure(Kind::Twice, format!("content {} was saved once and is there as {at:?}", c.id)));
        }
        if let Some(s) = undone.iter().find(|(s, was)| all.iter().any(|(x, _)| x == s && was.is_some() && version(s) == *was || x.inside(s))).map(|u| &u.0) {
            return Err(self.failure(Kind::Undone, format!("sent before the crash, and {} is still there", show(s))));
        }
        // (another device may be in the middle of its own)
        let others = self.devices.iter().enumerate().any(|(o, x)| o != d && x.stage.asks());
        let left = |s: &Spot, c: Content| dev.aside.iter().any(|(at, held)| at == s && held.is_none_or(|h| h == c)) && (s.root == Root::Own || !others);
        if let Some((s, _)) = all.iter().find(|(s, c)| !saved.contains(c) && left(s, *c)) {
            return Err(self.failure(Kind::Undone, format!("{} was never given its name", show(s))));
        }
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
            if let Some(why) = self.devices.iter().find_map(|d| d.stage.broken()) {
                return Err(self.failure(Kind::Broken, why));
            }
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
        self.run.say(|| "the faults stop".into());
        for d in 0..self.devices.len() {
            self.devices[d].trouble.set(Trouble::None);
            self.close(d);
            // the waits that failed calls earned run out
            self.now += commonty_drive::stage::WAIT_MOST;
            self.devices[d].stage.network_changed();
            for _ in 0..6 {
                if self.devices[d].stage.is_empty() {
                    break;
                }
                self.now += 61;
                self.commit(d)?;
            }
            if !self.devices[d].stage.is_empty() {
                let waiting: Vec<String> = self.devices[d].stage.spots().iter().map(show).collect::<BTreeSet<_>>().into_iter().collect();
                return Err(self.failure(Kind::Stuck, format!("device {d} still waits on {waiting:?}")));
            }
            self.check(d)?;
        }
        for _ in 0..2 {
            for d in 0..self.devices.len() {
                self.publish(d, 1);
            }
            for d in 0..self.devices.len() {
                self.sync(d);
            }
        }
        let mut all: Vec<Vec<(Spot, u64)>> = Vec::new();
        let mut listed: BTreeSet<Content> = self.space.files.values().map(|x| x.0).collect();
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
        if let Some(c) = self.live.iter().copied().find(|c| !listed.contains(c)) {
            let hash = c.hash();
            let kept = self.devices.iter_mut().any(|d| d.own.replica().is_some_and(|r| r.index.versions.iter().any(|v| v.content == hash)));
            return Err(if kept {
                self.failure(Kind::Unseen, format!("content {} is in history only: it was replaced by someone who never saw it", c.id))
            } else {
                self.failure(Kind::Lost, format!("content {} is nowhere, and nobody who saw it removed it", c.id))
            });
        }
        let mut files = all.swap_remove(0);
        files.extend(self.space.files.iter().map(|(p, (c, _))| (spot(true, p), c.id)));
        Ok(files)
    }
}

// "a (conflict from d2).txt" -> "a.txt"
fn unconflicted(s: &Spot) -> Option<Spot> {
    let (a, rest) = s.path.rsplit_once(" (conflict")?;
    let b = rest.split_once(')')?.1;
    Some(Spot { root: s.root.clone(), path: format!("{a}{b}") })
}

fn plain_conflict(name: &str) -> String {
    match (name.find(" (conflict from "), name.rfind(')')) {
        (Some(a), Some(b)) if b > a => format!("{} (conflict){}", &name[..a], &name[b + 1..]),
        _ => name.into(),
    }
}

fn describe_event(ev: &Event) -> String {
    let at = |t: &Target| match t {
        Target::Store(s) => show(s),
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
        Op::Rename { from, to, over, .. } => format!("rename {} to {}{}", show(from), show(to), if over.is_some() { " over a file" } else { "" }),
        Op::RenameFolder { from, to, .. } => format!("rename folder {} to {}", show(from), show(to)),
        Op::Copy { from, to, over, .. } => format!("copy {} to {}{}", show(from), show(to), if over.is_some() { " over a file" } else { "" }),
        Op::Put { at, base, .. } => format!("save {}{}", show(at), if base.is_none() { " as new" } else { "" }),
        Op::Delete { at, folder, .. } => format!("delete {}{}", if *folder { "folder " } else { "" }, show(at)),
        Op::Restore { at, .. } => format!("restore {}", show(at)),
    }
}
