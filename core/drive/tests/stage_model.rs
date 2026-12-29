// The stage against a model (files-drive.md, From the folder to storage):
// random makes, saves, renames, moves and deletions of files and folders,
// commits in between, changes recorded between any two calls of a commit,
// against a plain map of what the person made of them. What the drive shows
// is always the map; what storage holds once all has settled is exactly the
// map. Then with another device writing at any moment, and at any call a
// failure, an answer lost after the call landed, or a quit and a new start:
// no file's bytes are ever gone unless someone who saw them replaced or
// deleted them.
use commonty_accounts_core::access::Rung;
use commonty_drive::names::System;
use commonty_drive::stage::{Event, Stage, Staged, Target, SETTLE, SETTLE_DELETE};
use commonty_drive::store::{DriveStore, MemStore, Root, Spot, StageId, StoreError};
use commonty_drive::tree::{build, Home, Kind, Sources, Space, Tree};
use commonty_drive::VersionId;
use std::collections::{BTreeMap, BTreeSet};

const ACME: &str = "acacacacacacacacacacacacacacacacacacacacacacacacacacacacacacacac";
const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];

type Raw = [u32; 4];

thread_local!(static TRYING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as u32
    }
}

fn script(seed: u64, len: usize) -> Vec<Raw> {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..4 {
        r.next();
    }
    (0..len).map(|_| [r.next(), r.next(), r.next(), r.next()]).collect()
}

#[derive(Clone, PartialEq)]
enum Node {
    File(Vec<u8>),
    Folder,
}
impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Node::File(b) => write!(f, "{:?}", String::from_utf8_lossy(b)),
            Node::Folder => f.write_str("a folder"),
        }
    }
}

#[derive(Clone, Copy)]
struct Mode {
    // another device writes meanwhile, calls fail, the app quits
    others: bool,
    // a space beside the person's own files
    space: bool,
}

struct World {
    mode: Mode,
    store: MemStore,
    tree: Tree,
    stage: Stage,
    model: BTreeMap<Spot, Node>,
    // bytes someone who saw them replaced or deleted
    dropped: BTreeSet<Vec<u8>>,
    made: BTreeSet<Vec<u8>>,
    held: Vec<Spot>,
    n: u64,
    now: u64,
    log: Vec<String>,
}

fn tree_of(store: &MemStore, space: bool) -> Tree {
    let own = store.list(&Root::Own).unwrap();
    let l = store.list(&Root::Space(ACME.into())).unwrap();
    let spaces = if space { vec![Space { record: ACME.into(), name: "Acme".into(), rung: Rung::Write, files_hidden: false, files: l.files, folders: l.folders }] } else { vec![] };
    build(&Sources { files: own.files, folders: own.folders, spaces, ..Default::default() }, System::Linux)
}

fn same<V: PartialEq + std::fmt::Debug>(got: BTreeMap<Spot, V>, want: BTreeMap<Spot, V>, what: &str) {
    let odd: BTreeSet<&Spot> = got.keys().chain(want.keys()).filter(|s| got.get(s) != want.get(s)).collect();
    let odd: Vec<String> = odd.into_iter().map(|s| format!("{} {}: {:?}, not {:?}", if s.root == Root::Own { "own" } else { "space" }, s.path, got.get(s), want.get(s))).collect();
    assert!(odd.is_empty(), "{what}, not what was made: {odd:#?}");
}

fn spot_of(h: &Home) -> Option<Spot> {
    match h {
        Home::Own(p) => Some(Spot::own(std::str::from_utf8(p).unwrap())),
        Home::Space { record, path } if !path.is_empty() => Some(Spot::space(record, std::str::from_utf8(path).unwrap())),
        _ => None,
    }
}

impl World {
    fn new(mode: Mode) -> World {
        let mut store = MemStore::default();
        let mut made = BTreeSet::new();
        for p in ["a", "b", "c/a", "c/b", "d/a", "d/c/a", "e/b"] {
            let b = format!("seed {p}").into_bytes();
            store.seed(&Spot::own(p), &b);
            made.insert(b);
            if mode.space {
                let b = format!("space {p}").into_bytes();
                store.seed(&Spot::space(ACME, p), &b);
                made.insert(b);
            }
        }
        let tree = tree_of(&store, mode.space);
        let mut w = World { mode, store, tree, stage: Stage::new(), model: BTreeMap::new(), dropped: BTreeSet::new(), made, held: vec![], n: 0, now: 100_000, log: vec![] };
        w.model = w.view();
        w
    }

    // now and then the very bytes this name's file had before: a file made
    // again as it was
    fn again(&mut self, s: &Spot) -> Option<Vec<u8>> {
        let old = self.store.history.get(s)?.iter().map(|h| h.2.clone()).find(|b| self.dropped.contains(b))?;
        self.n += 1;
        self.dropped.remove(&old);
        Some(old)
    }

    fn fresh(&mut self, who: &str) -> Vec<u8> {
        self.n += 1;
        let b = format!("{who} {}", self.n).into_bytes();
        self.made.insert(b.clone());
        b
    }

    fn at_version(&self, v: VersionId) -> Vec<u8> {
        let all = self.store.history.values().flatten();
        all.filter(|(x, gone, _)| *x == v && !gone).map(|h| h.2.clone()).next().unwrap_or_else(|| panic!("no bytes for {v:?}"))
    }

    // what the drive shows: the tree with what is staged over it, as the
    // platform layers read it (a name staged is its staged change; what is
    // in a folder that is gone is not reached)
    fn view(&self) -> BTreeMap<Spot, Node> {
        let mut all: BTreeMap<Spot, Node> = BTreeMap::new();
        for n in self.tree.nodes() {
            let Some(s) = spot_of(&n.home) else { continue };
            if self.stage.pending(&s) {
                continue;
            }
            // a file where a folder is still leaving
            if n.kind == Kind::Folder && all.contains_key(&s) {
                continue;
            }
            all.insert(s, if n.kind == Kind::File { Node::File(self.at_version(n.version.unwrap())) } else { Node::Folder });
        }
        for s in self.stage.spots() {
            match self.stage.staged(&s) {
                Some(Staged::File { stage: Some(id), .. }) => all.insert(s, Node::File(self.store.stages[&id].clone())),
                Some(Staged::File { origin: Some((_, v)), .. }) => all.insert(s, Node::File(self.at_version(v.unwrap()))),
                Some(Staged::Folder) => all.insert(s, Node::Folder),
                _ => None,
            };
        }
        // a folder is there while something staged is in it
        for s in self.stage.spots() {
            for (i, _) in s.path.match_indices('/') {
                let dir = Spot { root: s.root.clone(), path: s.path[..i].into() };
                if all.contains_key(&s) && !self.stage.pending(&dir) {
                    all.entry(dir).or_insert(Node::Folder);
                }
            }
        }
        let reached = |s: &Spot| s.path.match_indices('/').all(|(i, _)| matches!(self.stage.staged(&Spot { root: s.root.clone(), path: s.path[..i].into() }), None | Some(Staged::Folder)));
        for (s, _, _) in self.stage.staged_files() {
            let gone = s.path.match_indices('/').any(|(i, _)| self.stage.staged(&Spot { root: s.root.clone(), path: s.path[..i].into() }) == Some(Staged::Gone));
            assert!(!gone, "staged in a folder that is gone: {s:?}");
        }
        all.iter().filter(|(s, _)| reached(s)).map(|(s, n)| (s.clone(), n.clone())).collect()
    }

    fn drop_bytes(&mut self, s: &Spot) {
        let inside: Vec<Vec<u8>> = self.model.iter().filter(|(k, _)| *k == s || k.inside(s)).filter_map(|(_, n)| if let Node::File(b) = n { Some(b.clone()) } else { None }).collect();
        self.dropped.extend(inside);
        // a folder's files are seen in it even while a file has its name too
        let hidden: Vec<Vec<u8>> = self.tree.nodes().filter(|n| n.kind == Kind::File && spot_of(&n.home).is_some_and(|k| k.inside(s) && !self.stage.pending(&k))).map(|n| self.at_version(n.version.unwrap())).collect();
        self.dropped.extend(self.stage.staged_files().into_iter().filter(|f| f.0.inside(s)).map(|f| self.store.stages[&f.1].clone()));
        let moved: Vec<Vec<u8>> = self.stage.spots().iter().filter(|k| k.inside(s)).filter_map(|k| match self.stage.staged(k) {
            Some(Staged::File { stage: None, origin: Some((_, Some(v))) }) => Some(self.at_version(v)),
            _ => None,
        }).collect();
        self.dropped.extend(moved);
        self.dropped.extend(hidden);
    }

    fn record(&mut self, ev: Event) {
        self.log.push(format!("{} {ev:?}", self.now));
        if let Err(e) = self.stage.record(&self.tree, ev, "files", self.now) {
            panic!("refused: {e:?}");
        }
    }

    // a place with nothing there, in the root or a folder there is
    fn free(&self, x: u32, y: u32) -> Option<Spot> {
        let mut dirs: Vec<Spot> = vec![Spot::own("")];
        if self.mode.space {
            dirs.push(Spot::space(ACME, ""));
        }
        dirs.extend(self.model.iter().filter(|(_, n)| **n == Node::Folder).map(|(s, _)| s.clone()));
        let d = &dirs[x as usize % dirs.len()];
        (0..NAMES.len()).map(|i| d.child(NAMES[(y as usize + i) % NAMES.len()])).find(|s| !self.model.contains_key(s))
    }

    fn pick(&self, x: u32, want: impl Fn(&Spot, &Node) -> bool) -> Option<Spot> {
        let all: Vec<&Spot> = self.model.iter().filter(|(s, n)| want(s, n)).map(|(s, _)| s).collect();
        (!all.is_empty()).then(|| all[x as usize % all.len()].clone())
    }

    fn write(&mut self, s: Spot) {
        let b = if self.n % 5 == 4 { self.again(&s) } else { None }.unwrap_or_else(|| self.fresh("mine"));
        self.store.stages.insert(StageId(self.n), b.clone());
        self.record(Event::Wrote { at: Target::Store(s.clone()), stage: StageId(self.n) });
        self.drop_bytes(&s);
        self.model.insert(s, Node::File(b));
    }

    fn rename(&mut self, a: Spot, b: Spot) {
        let is_folder = self.model[&a] == Node::Folder;
        // onto a file: its bytes are replaced; an empty folder goes first
        if self.model.contains_key(&b) {
            if is_folder {
                self.record(Event::Deleted { at: Target::Store(b.clone()) });
            }
            self.drop_bytes(&b);
            self.model.remove(&b);
        }
        self.record(Event::Renamed { from: Target::Store(a.clone()), to: Target::Store(b.clone()) });
        let moving: Vec<Spot> = self.model.keys().filter(|k| **k == a || k.inside(&a)).cloned().collect();
        for k in moving {
            let n = self.model.remove(&k).unwrap();
            self.model.insert(if k == a { b.clone() } else { k.moved(&a, &b) }, n);
        }
        for h in &mut self.held {
            if *h == a {
                *h = b.clone();
            } else if h.inside(&a) {
                *h = h.moved(&a, &b);
            }
        }
    }

    // something the person does in the folder
    fn act(&mut self, r: Raw) {
        let file = |_: &Spot, n: &Node| matches!(n, Node::File(_));
        match r[0] % 16 {
            0 | 1 => {
                if let Some(s) = self.free(r[1], r[2]) {
                    self.write(s);
                }
            }
            2 | 3 => {
                if let Some(s) = self.pick(r[1], file) {
                    self.write(s);
                }
            }
            4 => {
                if let Some(s) = self.free(r[1], r[2]) {
                    self.record(Event::Made { at: Target::Store(s.clone()) });
                    self.model.insert(s, Node::Folder);
                }
            }
            5..=8 => {
                // renamed or moved, onto a free name
                if let (Some(a), Some(b)) = (self.pick(r[1], |_, _| true), self.free(r[2], r[3])) {
                    if !b.inside(&a) {
                        self.rename(a, b);
                    }
                }
            }
            9 | 10 => {
                // onto a file there is, or a folder onto an empty one
                let Some(a) = self.pick(r[1], |_, _| true) else { return };
                let folder = self.model[&a] == Node::Folder;
                let empty = |s: &Spot| !self.model.keys().any(|k| k.inside(s));
                let b = self.pick(r[2], |s, n| *s != a && !s.inside(&a) && if folder { *n == Node::Folder && empty(s) } else { matches!(n, Node::File(_)) });
                if let Some(b) = b {
                    self.rename(a, b);
                }
            }
            11 | 12 => {
                if let Some(s) = self.pick(r[1], |s, n| matches!(n, Node::File(_)) || r[2] % 3 == 0 || s.path.contains('/')) {
                    self.drop_bytes(&s);
                    self.record(Event::Deleted { at: Target::Store(s.clone()) });
                    self.model.retain(|k, _| *k != s && !k.inside(&s));
                    // the platform layers let go of an open file that is deleted
                    for h in std::mem::take(&mut self.held) {
                        if h == s || h.inside(&s) {
                            self.stage.unhold(&h, self.now);
                        } else {
                            self.held.push(h);
                        }
                    }
                }
            }
            13 => {
                // two names swapped, through a third
                let (Some(a), Some(b), Some(t)) = (self.pick(r[1], |_, _| true), self.pick(r[2], |_, _| true), self.free(0, r[3])) else { return };
                if a != b && !a.inside(&b) && !b.inside(&a) {
                    // each onto a name shown free by then: a folder another
                    // device made may show once the file of its name is gone
                    for (from, to) in [(a.clone(), t.clone()), (b.clone(), a), (t, b)] {
                        if !self.model.contains_key(&to) {
                            self.rename(from, to);
                            self.shown();
                        }
                    }
                }
            }
            14 => {
                // an editor's save: a new file beside, renamed over
                if let (Some(s), Some(t)) = (self.pick(r[1], file), self.free(0, r[2])) {
                    self.write(t.clone());
                    self.rename(t, s);
                }
            }
            _ => {
                // a file open for writing, then closed
                if let Some(h) = self.held.pop() {
                    self.stage.unhold(&h, self.now);
                } else if let Some(s) = self.pick(r[1], file) {
                    self.write(s.clone());
                    self.stage.hold(&s);
                    self.log.push(format!("  open {s:?}"));
                    self.held.push(s);
                }
            }
        }
    }

    // another device, straight in storage
    fn other(&mut self, r: Raw) {
        let files: Vec<Spot> = self.store.files.keys().cloned().collect();
        let pick = |x: u32| files.get(x as usize % files.len().max(1)).cloned();
        match r[0] % 4 {
            0 | 1 => {
                let at = if r[0] % 8 < 4 { pick(r[1]) } else { Some(Spot::own(NAMES[r[1] as usize % 5]).child(NAMES[r[2] as usize % 5])) };
                let Some(at) = at else { return };
                if let Some(f) = self.store.files.get(&at) {
                    self.dropped.insert(f.bytes.clone());
                }
                let b = self.fresh("theirs");
                self.log.push(format!("other writes {at:?}"));
                self.store.seed(&at, &b);
            }
            2 => {
                let Some(at) = pick(r[1]) else { return };
                self.log.push(format!("other deletes {at:?}"));
                self.dropped.insert(self.store.files[&at].bytes.clone());
                self.store.delete(&at, None).unwrap();
            }
            _ => {
                let Some(at) = pick(r[1]) else { return };
                let to = Spot { root: at.root.clone(), path: format!("{}/{}", NAMES[r[2] as usize % 5], NAMES[r[3] as usize % 5]) };
                if !self.store.files.contains_key(&to) {
                    self.log.push(format!("other renames {at:?} to {to:?}"));
                    self.store.rename(&at, &to, None, None).unwrap();
                }
            }
        }
    }

    fn refresh(&mut self) {
        self.tree = tree_of(&self.store, self.mode.space);
        self.stage.listed(&self.tree, self.now);
        self.shown();
    }

    // what is shown is what was made. Folders come and go with the files in
    // them; files never
    fn shown(&mut self) {
        let view = self.view();
        if !self.mode.others {
            let files = |m: &BTreeMap<Spot, Node>| m.iter().filter(|(_, n)| **n != Node::Folder).map(|(s, n)| (s.clone(), n.clone())).collect::<BTreeMap<_, _>>();
            same(files(&view), files(&self.model), "shown");
        }
        self.model = view;
    }

    // the app quits and starts again: the staged saves of closed files are
    // sealed on the disk, everything else staged is forgotten
    fn restart(&mut self) {
        self.log.push("restart".into());
        let old = std::mem::take(&mut self.stage);
        for h in std::mem::take(&mut self.held) {
            if let Some(Staged::File { stage: Some(id), .. }) = old.staged(&h) {
                self.dropped.insert(self.store.stages[&id].clone());
            }
        }
        for (at, id, base) in old.staged_files() {
            if !self.dropped.contains(&self.store.stages[&id]) {
                let to = self.store.put_on(&at, id, base);
                self.log.push(format!("  kept {at:?} {id:?} on {base:?} -> {to:?}"));
            } else {
                self.log.push(format!("  not kept {at:?} {id:?}"));
            }
        }
        self.refresh();
    }

    // `during`: what happens between the calls. `r` decides whether each
    // call's answer is settled and the listing read again at once
    fn commit(&mut self, r: Raw, during: &[Raw]) {
        let mut batch = self.stage.take(&self.tree, self.now);
        self.log.push(format!("{} commit {:?}", self.now, batch.ops().collect::<Vec<_>>()));
        self.shown();
        let each = r[2] & 1 == 0;
        let mut luck = Rng(((r[3] as u64) << 32 | r[2] as u64) | 1);
        let mut during = during.iter();
        loop {
            if let Some(d) = during.next() {
                if self.mode.others && d[0] & 0x100 != 0 {
                    self.other(*d);
                } else {
                    self.act(*d);
                }
                self.shown();
            }
            let Some(op) = batch.next(&|_| true) else { break };
            let fate = if self.mode.others { luck.next() % 24 } else { 9 };
            if fate == 0 {
                return self.restart();
            }
            let answer = if fate == 1 { Err(StoreError::Later("offline".into())) } else { op.call(&mut self.store) };
            self.log.push(format!("  {op:?} -> {answer:?}, {}", ["quit before", "offline", "answer lost", "quit after"].get(fate as usize).unwrap_or(&"")));
            if fate == 3 {
                return self.restart();
            }
            batch.answer(match answer {
                Ok(made) if fate == 2 => Err(StoreError::Unsure("no answer".into(), made)),
                a => a,
            });
            if each {
                self.stage.settle(&mut batch, self.now);
                self.refresh();
            }
        }
        let rep = self.stage.finish(batch, self.now);
        assert!(rep.refused.is_empty(), "refused: {:?}", rep.refused);
        self.refresh();
    }

    // a commit with nothing going wrong
    fn calm(&mut self) {
        let mut batch = self.stage.take(&self.tree, self.now);
        self.log.push(format!("{} commit {:?}", self.now, batch.ops().collect::<Vec<_>>()));
        batch.run(&mut self.store);
        let rep = self.stage.finish(batch, self.now);
        assert!(rep.refused.is_empty() && rep.later.is_none(), "{rep:?}");
        self.refresh();
    }

    fn run(&mut self, script: &[Raw]) {
        let mut i = 0;
        while i < script.len() {
            let r = script[i];
            i += 1;
            match r[0] >> 8 & 15 {
                0..=2 => {
                    self.now += [0, SETTLE, SETTLE, SETTLE_DELETE][r[1] as usize % 4];
                    let end = (i + [0, 0, 1, 3][(r[1] >> 8) as usize % 4]).min(script.len());
                    self.commit(r, &script[i..end]);
                    i = end;
                }
                3 | 4 if self.mode.others => self.other(r),
                5 if self.mode.others => self.refresh(),
                6 if self.mode.others && r[1] % 4 == 0 => self.restart(),
                _ => self.act(r),
            }
            self.shown();
        }
        // all closed, all settled
        for h in std::mem::take(&mut self.held) {
            self.stage.unhold(&h, self.now);
        }
        for _ in 0..12 {
            self.now += SETTLE_DELETE;
            self.calm();
        }
        let left: Vec<_> = self.stage.spots().into_iter().map(|s| (s.clone(), self.stage.staged(&s))).collect();
        assert!(left.is_empty(), "never settled: {left:?}");
        let live: BTreeSet<Vec<u8>> = self.store.files.values().map(|f| f.bytes.clone()).collect();
        let lost: Vec<String> = self.made.iter().filter(|b| !self.dropped.contains(*b) && !live.contains(*b)).map(|b| String::from_utf8_lossy(b).into()).collect();
        assert!(lost.is_empty(), "lost: {lost:?}");
        if !self.mode.others {
            let stored: BTreeMap<Spot, Vec<u8>> = self.store.files.iter().map(|(s, f)| (s.clone(), f.bytes.clone())).collect();
            let want: BTreeMap<Spot, Vec<u8>> = self.model.iter().filter_map(|(s, n)| if let Node::File(b) = n { Some((s.clone(), b.clone())) } else { None }).collect();
            same(stored, want, "stored");
        }
    }
}

fn fails(mode: Mode, script: &[Raw]) -> Option<(String, Vec<String>)> {
    let mut w = World::new(mode);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.run(script)));
    r.err().map(|e| (e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default(), w.log))
}

// each seed's script; one that fails is cut down to the steps it needs
fn runs(mode: Mode) {
    // STAGE_RUNS and STAGE_SEED for a longer run by hand
    let env = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (runs, from) = (env("STAGE_RUNS", 1500), env("STAGE_SEED", 1));
    static QUIET: std::sync::Once = std::sync::Once::new();
    // a failing try says nothing until it is cut down
    QUIET.call_once(|| {
        let loud = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |i| {
            if !TRYING.get() {
                loud(i);
            }
        }));
    });
    TRYING.set(true);
    let mut bad = None;
    for seed in from..from + runs {
        let mut s = script(seed, 10 + (seed % 5) as usize * 10);
        if fails(mode, &s).is_none() {
            continue;
        }
        let mut cut = s.len() / 2;
        while cut > 0 {
            let mut i = 0;
            while i < s.len() {
                let mut t = s.clone();
                t.drain(i..(i + cut).min(s.len()));
                if fails(mode, &t).is_some() {
                    s = t;
                } else {
                    i += cut;
                }
            }
            cut /= 2;
        }
        bad = Some((seed, fails(mode, &s).unwrap()));
        break;
    }
    TRYING.set(false);
    if let Some((seed, (why, log))) = bad {
        panic!("seed {seed}: {why}\n{}", log.join("\n").replace(ACME, "acme"));
    }
}

#[test]
fn own_files_end_as_they_were_made() {
    runs(Mode { others: false, space: false });
}

#[test]
fn files_moved_between_a_space_and_own_end_as_they_were_made() {
    runs(Mode { others: false, space: true });
}

#[test]
fn threat_no_bytes_lost_with_another_device_and_failing_calls() {
    runs(Mode { others: true, space: false });
}

#[test]
fn threat_no_bytes_lost_in_spaces_with_another_device_and_failing_calls() {
    runs(Mode { others: true, space: true });
}
