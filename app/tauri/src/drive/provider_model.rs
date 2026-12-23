// A model test of Android's document ids (provider.rs, Docs): long random
// runs of creating, saving, renaming, moving, replacing, deleting and making
// again, through the provider (staged, then committed) and by sync (another
// device, or another member of a space), with lookups, prunes and restarts
// in between, over the person's own files and folders and a space's files.
// A reference model keeps what each file and folder truly is. After every
// step, every grant is looked up:
// - a grant never reaches a file or folder the model says is another one;
// - a grant is kept through the plain cases: saves and this device's
//   renames and moves.
// The one allowed exception is the known folder gap (files-drive.md): a
// folder grant may reach a folder at its name that holds a file the granted
// folder held when its grant was last confirmed (a folder emptied to that
// file, deleted, made again and given it back between two looks).
use super::fs::Key;
use super::fs_tests::{world, World, ACME};
use super::provider::{self, Docs};
use commonty_accounts_core::access::Rung;
use commonty_drive::stage::SETTLE_DELETE;
use commonty_drive::store::Spot;
use std::collections::{BTreeMap, BTreeSet};

const APP: u32 = 10_123;
const FOLDERS: [&str; 3] = ["d", "e", "f"];
const NAMES: [&str; 3] = ["a.txt", "b.txt", "c.txt"];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<T: Clone>(&mut self, v: &[T]) -> Option<T> {
        (!v.is_empty()).then(|| v[self.below(v.len())].clone())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    File,
    Folder,
}

struct Grant {
    id: String,
    kind: Kind,
    ident: u64,
    // still only saved, or renamed and moved here, since it was given
    plain: bool,
    // the files under the granted folder when its grant was last confirmed
    held: BTreeSet<u64>,
}

// what each file and folder truly is
#[derive(Default)]
struct Truth {
    next: u64,
    files: BTreeMap<Spot, u64>,
    folders: BTreeMap<String, u64>,
}

impl Truth {
    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
    // own folders are the paths their files share: one comes to be with its
    // first file and is gone with its last
    fn settle_folders(&mut self) {
        let wanted: BTreeSet<String> = self.files.keys().filter(|s| s.root == commonty_drive::store::Root::Own).filter_map(|s| s.path.rsplit_once('/').map(|p| p.0.to_string())).collect();
        self.folders.retain(|f, _| wanted.contains(f));
        for f in wanted {
            if !self.folders.contains_key(&f) {
                let i = self.fresh();
                self.folders.insert(f, i);
            }
        }
    }
    fn under(&self, folder: &str) -> BTreeSet<u64> {
        self.files.iter().filter(|(s, _)| s.root == commonty_drive::store::Root::Own && s.path.starts_with(&format!("{folder}/"))).map(|(_, i)| *i).collect()
    }
    fn path_of_file(&self, ident: u64) -> Option<Spot> {
        self.files.iter().find(|(_, i)| **i == ident).map(|(s, _)| s.clone())
    }
    fn path_of_folder(&self, ident: u64) -> Option<String> {
        self.folders.iter().find(|(_, i)| **i == ident).map(|(f, _)| f.clone())
    }
}

fn own(path: &str) -> Spot {
    Spot::own(path)
}

fn space(path: &str) -> Spot {
    Spot::space(ACME, path)
}

fn all_spots() -> Vec<Spot> {
    let mut v: Vec<Spot> = NAMES.iter().map(|n| own(n)).collect();
    for f in FOLDERS {
        for n in NAMES {
            v.push(own(&format!("{f}/{n}")));
        }
    }
    for n in NAMES {
        v.push(space(n));
    }
    v
}

// a place as the log says it
fn show(s: &Spot) -> String {
    match s.root {
        commonty_drive::store::Root::Own => format!("own {}", s.path),
        _ => format!("space {}", s.path),
    }
}

fn parent_key(s: &Spot) -> Key {
    match s.path.rsplit_once('/') {
        Some((f, _)) => Key::Store(Spot { root: s.root.clone(), path: f.to_string() }),
        None => Key::Store(Spot { root: s.root.clone(), path: String::new() }),
    }
}

fn name(s: &Spot) -> &str {
    s.path.rsplit_once('/').map_or(s.path.as_str(), |p| p.1)
}

struct Run {
    w: World,
    t: Truth,
    grants: Vec<Grant>,
    rng: Rng,
    staged: bool,
    rev: u64,
    log: Vec<String>,
}

impl Run {
    fn bytes(&mut self, ident: u64) -> Vec<u8> {
        self.rev += 1;
        format!("{ident}:{}", self.rev).into_bytes()
    }

    fn fs(&self) -> Option<&super::fs::Fs> {
        Some(&*self.w.fs)
    }

    fn id(&self, k: &Key) -> String {
        provider::doc_id(&self.w.fs, k)
    }

    // the grants on a file, or on a folder at or above it, are no longer
    // plain
    fn touched(&mut self, s: &Spot) {
        let file = self.t.files.get(s).copied();
        let folders: Vec<u64> = self.t.folders.iter().filter(|(f, _)| s.root == commonty_drive::store::Root::Own && (s.path.starts_with(&format!("{f}/")) || s.path == **f)).map(|(_, i)| *i).collect();
        for g in &mut self.grants {
            if (g.kind == Kind::File && Some(g.ident) == file) || (g.kind == Kind::Folder && folders.contains(&g.ident)) {
                g.plain = false;
            }
        }
    }

    // a file came into or left the folders above `s`: their grants are no
    // longer plain (a folder is the same folder by the files it keeps)
    fn folders_above(&mut self, s: &Spot) {
        let folders: Vec<u64> = self.t.folders.iter().filter(|(f, _)| s.root == commonty_drive::store::Root::Own && s.path.starts_with(&format!("{f}/"))).map(|(_, i)| *i).collect();
        for g in &mut self.grants {
            if g.kind == Kind::Folder && folders.contains(&g.ident) {
                g.plain = false;
            }
        }
    }

    // a file or folder gone: grants on it, and folders it was in, not plain
    fn touch_folder(&mut self, f: &str) {
        let ident = self.t.folders.get(f).copied();
        let inside: Vec<Spot> = self.t.files.keys().filter(|s| s.root == commonty_drive::store::Root::Own && s.path.starts_with(&format!("{f}/"))).cloned().collect();
        for s in inside {
            self.touched(&s);
        }
        for g in &mut self.grants {
            if g.kind == Kind::Folder && Some(g.ident) == ident {
                g.plain = false;
            }
        }
    }

    // everything staged committed, as the worker's turns would; false while
    // something is still waiting (a change by sync then would race it)
    fn commit(&mut self) -> bool {
        for _ in 0..3 {
            self.staged = !self.w.fs.stage.lock().unwrap().is_empty();
            if !self.staged {
                return true;
            }
            self.w.commit_space(SETTLE_DELETE + 1, Rung::Write);
            self.staged = !self.w.fs.stage.lock().unwrap().is_empty();
            self.log.push("commit".into());
        }
        !self.staged
    }

    // each remote change is seen at the next sync, all at once
    fn sync(&mut self) {
        self.w.c.sync().unwrap();
        self.w.with_space(Some(Rung::Write));
    }

    fn step(&mut self) {
        let spots = all_spots();
        match self.rng.below(16) {
            // through the provider, staged
            0 | 1 => {
                // save a file
                let present: Vec<Spot> = self.t.files.keys().cloned().collect();
                let Some(s) = self.rng.pick(&present) else { return };
                let ident = self.t.files[&s];
                let id = self.id(&Key::Store(s.clone()));
                let Ok(fh) = provider::open(self.fs(), &id, "w", APP) else { return };
                let b = self.bytes(ident);
                provider::write(self.fs(), fh, 0, &b).unwrap();
                provider::release(self.fs(), fh);
                self.staged = true;
                self.log.push(format!("save here {}", show(&s)));
            }
            2 => {
                // make a file in an existing folder, or at the top
                let free: Vec<Spot> = spots.iter().filter(|s| !self.t.files.contains_key(s)).filter(|s| match parent_key(s) {
                    Key::Store(p) if p.path.is_empty() => true,
                    Key::Store(p) => self.t.folders.contains_key(&p.path) && p.root == commonty_drive::store::Root::Own,
                    _ => false,
                }).cloned().collect();
                let Some(s) = self.rng.pick(&free) else { return };
                let parent = self.id(&parent_key(&s));
                let Ok(id) = provider::create(self.fs(), &parent, name(&s), false, APP) else { return };
                let ident = self.t.fresh();
                self.t.files.insert(s.clone(), ident);
                self.t.settle_folders();
                self.folders_above(&s);
                self.staged = true;
                let fh = provider::open(self.fs(), &id, "w", APP).unwrap_or_else(|e| panic!("a file made here does not open: {e:?}"));
                let b = self.bytes(ident);
                provider::write(self.fs(), fh, 0, &b).unwrap();
                provider::release(self.fs(), fh);
                self.log.push(format!("make here {}", show(&s)));
            }
            3 => {
                // rename a file in its folder
                let present: Vec<Spot> = self.t.files.keys().cloned().collect();
                let Some(s) = self.rng.pick(&present) else { return };
                let to = NAMES[self.rng.below(NAMES.len())];
                let dest = match parent_key(&s) {
                    Key::Store(p) if p.path.is_empty() => Spot { root: s.root.clone(), path: to.into() },
                    Key::Store(p) => Spot { root: s.root.clone(), path: format!("{}/{to}", p.path) },
                    _ => return,
                };
                if self.t.files.contains_key(&dest) {
                    return;
                }
                let id = self.id(&Key::Store(s.clone()));
                if provider::rename(self.fs(), &id, to, APP).is_err() {
                    return;
                }
                let ident = self.t.files.remove(&s).unwrap();
                self.t.files.insert(dest.clone(), ident);
                self.t.settle_folders();
                self.staged = true;
                self.log.push(format!("rename here {} {}", show(&s), show(&dest)));
            }
            4 => {
                // move an own file to another folder, or the top
                let present: Vec<Spot> = self.t.files.keys().filter(|s| s.root == commonty_drive::store::Root::Own).cloned().collect();
                let Some(s) = self.rng.pick(&present) else { return };
                let targets: Vec<String> = std::iter::once(String::new()).chain(self.t.folders.keys().cloned()).collect();
                let Some(f) = self.rng.pick(&targets) else { return };
                let dest = own(&if f.is_empty() { name(&s).to_string() } else { format!("{f}/{}", name(&s)) });
                if dest == s || self.t.files.contains_key(&dest) {
                    return;
                }
                let (id, from, to) = (self.id(&Key::Store(s.clone())), self.id(&parent_key(&s)), self.id(&Key::Store(own(&f))));
                if provider::move_to(self.fs(), &id, &from, &to, APP).is_err() {
                    return;
                }
                self.folders_above(&s);
                let before = self.t.folders.clone();
                let ident = self.t.files.remove(&s).unwrap();
                self.t.files.insert(dest.clone(), ident);
                self.t.settle_folders();
                self.folders_above(&dest);
                // a folder left empty is gone; one given its first file is new
                self.plain_unless_kept(&before);
                self.staged = true;
                self.log.push(format!("move here {} {}", show(&s), show(&dest)));
            }
            5 => {
                // rename a folder here
                let fs: Vec<String> = self.t.folders.keys().cloned().collect();
                let Some(f) = self.rng.pick(&fs) else { return };
                let free: Vec<&str> = FOLDERS.iter().copied().filter(|x| !self.t.folders.contains_key(*x)).collect();
                let Some(to) = self.rng.pick(&free) else { return };
                let id = self.id(&Key::Store(own(&f)));
                if provider::rename(self.fs(), &id, to, APP).is_err() {
                    return;
                }
                let moving: Vec<Spot> = self.t.files.keys().filter(|s| s.root == commonty_drive::store::Root::Own && s.path.starts_with(&format!("{f}/"))).cloned().collect();
                for s in moving {
                    let i = self.t.files.remove(&s).unwrap();
                    self.t.files.insert(own(&format!("{to}/{}", name(&s))), i);
                }
                let i = self.t.folders.remove(&f).unwrap();
                self.t.folders.insert(to.to_string(), i);
                self.staged = true;
                self.log.push(format!("rename folder here {f} {to}"));
            }
            6 => {
                // delete a file here
                let present: Vec<Spot> = self.t.files.keys().cloned().collect();
                let Some(s) = self.rng.pick(&present) else { return };
                let id = self.id(&Key::Store(s.clone()));
                if provider::delete(self.fs(), &id, APP).is_err() {
                    return;
                }
                self.touched(&s);
                let before = self.t.folders.clone();
                self.t.files.remove(&s);
                self.t.settle_folders();
                self.plain_unless_kept(&before);
                self.staged = true;
                self.log.push(format!("delete here {}", show(&s)));
            }
            7 => {
                self.commit();
            }
            // by sync: committed first, so nothing of this device's races it
            8 | 9 => {
                if !self.commit() {
                    return;
                }
                // save or make a file elsewhere
                let s = self.rng.pick(&spots).unwrap();
                if let Key::Store(p) = parent_key(&s) {
                    if !p.path.is_empty() && p.root != commonty_drive::store::Root::Own {
                        return;
                    }
                }
                let existed = self.t.files.get(&s).copied();
                let ident = match existed {
                    Some(i) => i,
                    None => self.t.fresh(),
                };
                let b = self.bytes(ident);
                if s.root == commonty_drive::store::Root::Own {
                    self.w.c.put(&s.path, &b).unwrap();
                } else {
                    // another member's save is another version, and so another
                    // file to a grant (a space keeps no line of saves)
                    self.touched(&s);
                    self.w.space.seed(&s, &b);
                }
                let before = self.t.folders.clone();
                self.t.files.insert(s.clone(), ident);
                self.t.settle_folders();
                if existed.is_none() {
                    self.plain_unless_kept(&before);
                    self.touched(&s);
                }
                self.sync();
                self.log.push(format!("save elsewhere {}", show(&s)));
            }
            10 => {
                if !self.commit() {
                    return;
                }
                // delete a file elsewhere, or delete it and make it again
                let present: Vec<Spot> = self.t.files.keys().cloned().collect();
                let Some(s) = self.rng.pick(&present) else { return };
                self.touched(&s);
                let before = self.t.folders.clone();
                if s.root == commonty_drive::store::Root::Own {
                    self.w.c.delete(&s.path).unwrap();
                } else {
                    self.w.space.files.remove(&s);
                }
                self.t.files.remove(&s);
                if self.rng.below(2) == 0 {
                    let ident = self.t.fresh();
                    let b = self.bytes(ident);
                    if s.root == commonty_drive::store::Root::Own {
                        self.w.c.put(&s.path, &b).unwrap();
                    } else {
                        self.w.space.seed(&s, &b);
                    }
                    self.t.files.insert(s.clone(), ident);
                    self.log.push(format!("delete and make again elsewhere {}", show(&s)));
                } else {
                    self.log.push(format!("delete elsewhere {}", show(&s)));
                }
                self.t.settle_folders();
                self.plain_unless_kept(&before);
                self.sync();
            }
            11 => {
                if !self.commit() {
                    return;
                }
                // rename or move a file elsewhere, onto another's name or not
                let present: Vec<Spot> = self.t.files.keys().filter(|s| s.root == commonty_drive::store::Root::Own).cloned().collect();
                let Some(s) = self.rng.pick(&present) else { return };
                let to = own(&{
                    let f = self.rng.pick(&std::iter::once(String::new()).chain(self.t.folders.keys().cloned()).collect::<Vec<_>>()).unwrap();
                    let n = NAMES[self.rng.below(NAMES.len())];
                    if f.is_empty() { n.to_string() } else { format!("{f}/{n}") }
                });
                if to == s {
                    return;
                }
                self.touched(&s);
                self.touched(&to);
                let before = self.t.folders.clone();
                if self.t.files.contains_key(&to) {
                    self.w.c.delete(&to.path).unwrap();
                }
                self.w.c.rename(&s.path, &to.path).unwrap();
                let i = self.t.files.remove(&s).unwrap();
                self.t.files.insert(to.clone(), i);
                self.t.settle_folders();
                self.plain_unless_kept(&before);
                self.sync();
                self.log.push(format!("rename elsewhere {} {}", show(&s), show(&to)));
            }
            12 => {
                if !self.commit() {
                    return;
                }
                // a folder deleted elsewhere, or another moved onto its name
                let fs: Vec<String> = self.t.folders.keys().cloned().collect();
                let Some(f) = self.rng.pick(&fs) else { return };
                self.touch_folder(&f);
                let before = self.t.folders.clone();
                self.w.c.delete_folder(&f).unwrap();
                self.t.files.retain(|s, _| !(s.root == commonty_drive::store::Root::Own && s.path.starts_with(&format!("{f}/"))));
                self.t.folders.remove(&f);
                if let Some(other) = fs.iter().find(|x| **x != f).cloned().filter(|_| self.rng.below(2) == 0) {
                    self.touch_folder(&other);
                    self.w.c.rename_folder(&other, &f).unwrap();
                    let moving: Vec<Spot> = self.t.files.keys().filter(|s| s.root == commonty_drive::store::Root::Own && s.path.starts_with(&format!("{other}/"))).cloned().collect();
                    for s in moving {
                        let i = self.t.files.remove(&s).unwrap();
                        self.t.files.insert(own(&format!("{f}/{}", name(&s))), i);
                    }
                    let i = self.t.folders.remove(&other).unwrap();
                    self.t.folders.insert(f.clone(), i);
                    self.log.push(format!("folder {other} moved onto {f} elsewhere"));
                } else {
                    self.log.push(format!("delete folder elsewhere {f}"));
                }
                self.t.settle_folders();
                self.plain_unless_kept(&before);
                self.sync();
            }
            13 => {
                // a grant on something there now
                let mut there: Vec<(Key, Kind, u64)> = self.t.files.iter().map(|(s, i)| (Key::Store(s.clone()), Kind::File, *i)).collect();
                there.extend(self.t.folders.iter().map(|(f, i)| (Key::Store(own(f)), Kind::Folder, *i)));
                let Some((k, kind, ident)) = self.rng.pick(&there) else { return };
                let id = self.id(&k);
                let held = match (&k, kind) {
                    (Key::Store(s), Kind::Folder) => self.t.under(&s.path),
                    _ => BTreeSet::new(),
                };
                if !self.grants.iter().any(|g| g.id == id) {
                    self.log.push(format!("grant {id} on {k:?} ({ident}), holding {held:?}"));
                    self.grants.push(Grant { id, kind, ident, plain: true, held });
                }
            }
            14 => {
                let _ = provider::prune(&self.w.fs);
                self.log.push("prune".into());
            }
            _ => {
                // the process started again: the ids read in from what was kept
                let kept = self.w.fs.docs().save();
                *self.w.fs.docs() = Docs::load(Some(&kept));
                self.log.push("restart".into());
            }
        }
    }

    // folder grants whose folder is gone or new since `before` are no longer
    // plain (the folder's files came or went)
    fn plain_unless_kept(&mut self, before: &BTreeMap<String, u64>) {
        for g in &mut self.grants {
            if g.kind == Kind::Folder && before.values().any(|i| *i == g.ident) && !self.t.folders.values().any(|i| *i == g.ident) {
                g.plain = false;
            }
        }
    }

    // the files the drive shows now, own and the space's
    fn shown(&self) -> BTreeSet<Spot> {
        let mut out = BTreeSet::new();
        let mut todo = vec![own(""), space("")];
        while let Some(at) = todo.pop() {
            for (n, e) in self.w.fs.list(&Key::Store(at.clone())) {
                if at.root == commonty_drive::store::Root::Own && at.path.is_empty() && n == "Acme" {
                    continue;
                }
                let c = Spot { root: at.root.clone(), path: if at.path.is_empty() { n } else { format!("{}/{n}", at.path) } };
                if e.kind == commonty_drive::tree::Kind::Folder {
                    todo.push(c);
                } else {
                    out.insert(c);
                }
            }
        }
        out
    }

    // every grant against the model
    fn look(&mut self, step: usize, seed: u64) {
        // the model and the drive agree on what is there
        let want: BTreeSet<Spot> = self.t.files.keys().cloned().collect();
        assert_eq!(self.shown(), want, "the model left the drive: seed {seed}, step {step}\n{}\nstored {:?}\nstaged {}", self.log.join("\n"), self.w.c.list().iter().map(|l| l.name.clone()).collect::<Vec<_>>(), self.w.fs.stage.lock().unwrap().is_empty());
        for i in 0..self.grants.len() {
            let (id, kind, ident) = (self.grants[i].id.clone(), self.grants[i].kind, self.grants[i].ident);
            let got = provider::key_of(&self.w.fs, &id);
            let why = || format!("seed {seed}, step {step}: {kind:?} grant {id} (it was {ident})\n{}", self.log.join("\n"));
            match (&got, kind) {
                (Some(Key::Store(s)), Kind::File) => {
                    assert_eq!(self.t.files.get(s), Some(&ident), "a file grant reached another file at {}: {}\nentry {:?}\nstaged {:?}\nstored {:?}", s.path, why(), self.w.fs.entry(&Key::Store(s.clone())).map(|e| e.version), self.w.fs.stage.lock().unwrap().staged(s), self.w.c.list().iter().map(|l| (l.name.clone(), l.version)).collect::<Vec<_>>());
                }
                (Some(Key::Store(s)), Kind::Folder) => {
                    let now = self.t.folders.get(&s.path).copied();
                    if now == Some(ident) {
                        self.grants[i].held = self.t.under(&s.path);
                    } else {
                        // the known folder gap, and only it
                        let gap = now.is_some() && !self.t.under(&s.path).is_disjoint(&self.grants[i].held);
                        assert!(gap, "a folder grant reached another folder at {}: {}", s.path, why());
                    }
                }
                (Some(k), _) => panic!("a grant reached {k:?}: {}", why()),
                (None, _) => {}
            }
            // kept through the plain cases
            if self.grants[i].plain {
                let alive = match kind {
                    Kind::File => self.t.path_of_file(ident).map(Key::Store),
                    Kind::Folder => self.t.path_of_folder(ident).map(|f| Key::Store(own(&f))),
                };
                if let Some(k) = alive {
                    if got.as_ref() != Some(&k) {
                        let view = provider::FsView::new(&self.w.fs);
                        let at = provider::View::at(&view, &k);
                        drop(view);
                        let staged = match &k { Key::Store(s) => format!("{:?}", self.w.fs.stage.lock().unwrap().staged(s)), _ => String::new() };
                        let stored: Vec<_> = self.w.c.list().iter().map(|l| (l.name.clone(), l.version)).collect();
                        let tree: Vec<_> = self.w.fs.snap().tree.nodes().map(|n| (n.name.clone(), n.version)).collect();
                        panic!("a plain grant was lost: {}\nnow at {k:?}: {at:?}\nid {}\nstaged {staged}\nstored {stored:?}\ntree {tree:?}", why(), self.w.fs.docs().explain(&id));
                    }
                }
            }
        }
        // a grant refused is revoked for good: drop it
        let fs = self.w.fs.clone();
        self.grants.retain(|g| provider::key_of(&fs, &g.id).is_some());
    }
}

pub(super) fn run(seed: u64, steps: usize) {
    let w = world();
    *w.fs.docs() = Docs::load(None);
    w.with_space(Some(Rung::Write));
    let mut r = Run { w, t: Truth::default(), grants: Vec::new(), rng: Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), staged: false, rev: 0, log: Vec::new() };
    for step in 0..steps {
        r.step();
        r.look(step, seed);
    }
}

// twelve seeds of 120 steps, in two tests that run side by side (each
// about a second and a half)
#[test]
fn threat_another_app_document_ids_hold_against_the_model() {
    for seed in 1..=6 {
        run(seed, 120);
    }
}

#[test]
fn threat_another_app_document_ids_hold_against_the_model_seeds_7_to_12() {
    for seed in 7..=12 {
        run(seed, 120);
    }
}

// seeds the long run found faults with, to where they were found: a
// folder renamed onto the name another left (1019), a file made where
// another was renamed away (1040)
#[test]
fn threat_another_app_document_ids_hold_against_the_model_seeds_found_faults() {
    run(1019, 150);
    run(1040, 330);
}

// the long run, here: COMMONTY_MODEL_RUNS seeds of 400 steps
#[test]
fn threat_another_app_document_ids_hold_against_the_model_long() {
    let Some(n) = std::env::var("COMMONTY_MODEL_RUNS").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
    let from = std::env::var("COMMONTY_MODEL_SEED").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(1000);
    for seed in from..from + n {
        run(seed, 400);
    }
}
