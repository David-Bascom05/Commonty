//! Changes made in the folder, staged and committed (files-drive.md, From
//! the folder to storage). The platform layer stages a changed file's
//! bytes and records what happened; the callback returns at once. The
//! drive's worker plans the storage calls from the net effect of what is
//! staged and commits them between the sync's steps: each save on top of
//! the version it began from, a rename as one change, a deletion kept in
//! history. An editor's save by a temporary file renamed over the original
//! is a new version of the original. The systems' litter stays on this
//! device; links and device files are refused; nothing in a space the
//! person may only read is ever planned.
use crate::guard::{Guard, Question};
use crate::names;
use crate::photos::{self, Action};
use crate::store::{DriveStore, Root, Spot, StageId, StoreError};
use crate::tree::{Home, Id, Kind, Node, Tree};
use commonty_storage_core::index::VersionId;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Seconds the folder is quiet before its changes commit, so an editor's
/// save settles into one version
pub const SETTLE: u64 = 2;
/// A change older than this commits even while others keep coming
pub const MOST_WAIT: u64 = 30;
/// Seconds a deletion waits: a mass deletion is caught before any of it
/// is committed (Mass changes)
pub const SETTLE_DELETE: u64 = 60;

/// Where something in the folder lands
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Store(Spot),
    Photo([u8; 32]),
    NewPhoto(String),
}

impl Target {
    /// A name inside this folder, for a folder not yet in the tree
    pub fn child(&self, local: &str) -> Result<Target, Refused> {
        let name = names::stored_from_new(local).map_err(Refused::Name)?;
        match self {
            Target::Store(s) => Ok(Target::Store(s.child(&name))),
            _ => Err(Refused::NotFound),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// a space the person may only read (Read or Comment), or a name not UTF-8
    ReadOnly,
    /// the top folders and each space's folder stay
    Fixed,
    Name(String),
    /// nothing new at the top
    Top,
    /// symbolic and hard links and device files are not synced
    Link,
    NotMedia(String),
    NotFound,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::ReadOnly => f.write_str("You can only view this"),
            Refused::Fixed => f.write_str("This folder cannot be changed"),
            Refused::Name(e) => f.write_str(e),
            Refused::Top => f.write_str("Only Files and Photos are here"),
            Refused::Link => f.write_str("Links are not synced"),
            Refused::NotMedia(_) => f.write_str("Not a photo or video"),
            Refused::NotFound => f.write_str("Not found"),
        }
    }
}

/// The place of a node in the tree
pub fn target_of(tree: &Tree, id: &Id) -> Option<Target> {
    let n = tree.get(id)?;
    let utf8 = |p: &[u8]| String::from_utf8(p.to_vec()).ok();
    Some(match &n.home {
        Home::Own(p) => Target::Store(Spot::own(&utf8(p)?)),
        Home::Space { record, path } => Target::Store(Spot::space(record, &utf8(path)?)),
        Home::Files => Target::Store(Spot::own("")),
        Home::Photo(e) => Target::Photo(*e),
        Home::Photos | Home::Root => return None,
    })
}

/// Where the name a system gave lands in a folder: the node already
/// there, or a new one
pub fn target_in(tree: &Tree, folder: &Id, local: &str) -> Result<Target, Refused> {
    if let Some(n) = tree.child(folder, local) {
        return target_of(tree, &n.id).ok_or(Refused::Top);
    }
    let parent = tree.get(folder).ok_or(Refused::NotFound)?;
    let name = names::stored_from_new(local).map_err(Refused::Name)?;
    match &parent.home {
        Home::Root => Err(Refused::Top),
        Home::Photos => Ok(Target::NewPhoto(name)),
        Home::Photo(_) => Err(Refused::NotFound),
        _ => target_of(tree, folder).ok_or(Refused::NotFound)?.child(&name),
    }
}

/// Files that never leave this device: the systems' own and editors' lock
/// and swap files (and `*.tmp` while it is open, which the platform layer
/// asks with `open`)
pub fn litter(name: &str, open: bool) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(lower.as_str(), "desktop.ini" | "thumbs.db" | ".ds_store")
        || name.starts_with("._")
        || name.starts_with("~$")
        || (name.starts_with(".~lock.") && name.ends_with('#'))
        || lower.ends_with(".swp")
        || (open && lower.ends_with(".tmp"))
}

/// What happened in the folder, as the platform layer saw it
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// a file's new bytes, staged
    Wrote { at: Target, stage: StageId },
    /// a new folder
    Made { at: Target },
    Renamed { from: Target, to: Target },
    Deleted { at: Target },
    /// moved out of the drive (the system downloaded it first)
    MovedOut { at: Target },
    /// a folder dropped into Photos, every file in it by its path in it
    DroppedFolder { files: Vec<(String, StageId)> },
    /// a symbolic or hard link, or a device file
    Link { at: Target },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Staged,
    /// stays on this device only
    LocalOnly,
    /// the library change the app makes on the worker
    Photos(photos::Change),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Local {
    // its bytes (None: as stored) and the stored file whose identity and
    // version it carries
    File { stage: Option<StageId>, origin: Option<(Spot, Option<VersionId>)> },
    Folder { origin: Option<Spot> },
    Gone { folder: bool },
}

#[derive(Clone, Debug)]
struct Pending {
    local: Local,
    at: u64,
    by: String,
    refused: Option<String>,
    // which change this is: a commit settles it only if no later one came
    seq: u64,
    // the mass-change guard's number for the deletion this is
    del: Option<u64>,
}

/// What a place holds now with its staged changes, as the platform layer
/// shows it until they are committed
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Staged {
    /// its staged bytes (None: as stored), and the stored file whose
    /// bytes and version it carries
    File { stage: Option<StageId>, origin: Option<(Spot, Option<VersionId>)> },
    Folder,
    Gone,
}

/// The calls taken to make, made with no lock of the platform layer held
/// (`Stage::take`, `Batch::run`, `Stage::finish`)
#[derive(Debug, Default)]
pub struct Batch {
    todo: Vec<(Planned, Vec<(Spot, u64)>)>,
    // each call's result, None for one not made (yet)
    done: Vec<Option<Result<Option<VersionId>, StoreError>>>,
    refused: Vec<(Spot, String)>,
    // roots a call was put off in: the calls after it touching them wait too
    stopped: HashSet<Root>,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.todo.is_empty()
    }
    /// The calls, in order
    pub fn ops(&self) -> impl Iterator<Item = &Op> {
        self.todo.iter().map(|(p, _)| &p.op)
    }
    /// Roots not to be asked in this batch (they wait out a pause, retry.rs):
    /// their calls stay staged, as a call put off does
    pub fn hold(&mut self, roots: impl IntoIterator<Item = Root>) {
        self.stopped.extend(roots);
    }
    /// The roots a call was put off in, or held
    pub fn stopped(&self) -> &HashSet<Root> {
        &self.stopped
    }
    /// Each call made through `store`, in order; a "not now" stops the rest
    /// in its root only, so a space that cannot be reached never holds up
    /// the person's own files
    pub fn run(&mut self, store: &mut dyn DriveStore) {
        self.run_where(store, &|_| true);
    }

    /// The same for the calls `pick` takes, in the batch's order (each
    /// store its own: the own files with the client lent, a space's through
    /// its own content). It goes no further than the first call not yet
    /// made that `pick` leaves, so no call runs before one it may follow;
    /// a call put off ("not now") puts off every later call touching its
    /// roots, and theirs in turn
    pub fn run_where(&mut self, store: &mut dyn DriveStore, pick: &dyn Fn(&Op) -> bool) {
        self.done.resize_with(self.todo.len(), || None);
        for i in 0..self.todo.len() {
            if self.done[i].is_some() {
                continue;
            }
            let op = &self.todo[i].0.op;
            let roots: Vec<Root> = op.roots().into_iter().cloned().collect();
            if roots.iter().any(|r| self.stopped.contains(r)) {
                self.stopped.extend(roots);
                continue;
            }
            if !pick(op) {
                break;
            }
            let r = run(store, op);
            if matches!(r, Err(StoreError::Later(_))) {
                self.stopped.extend(roots);
            }
            self.done[i] = Some(r);
        }
    }
}

/// A storage call planned
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    MakeFolder { at: Spot },
    Rename { from: Spot, to: Spot, over: Option<VersionId>, then: Option<StageId> },
    RenameFolder { from: Spot, to: Spot },
    Copy { from: Spot, to: Spot, then: Option<StageId> },
    Put { at: Spot, base: Option<VersionId>, stage: StageId },
    Delete { at: Spot, folder: bool, base: Option<VersionId> },
    Restore { at: Spot, version: VersionId },
}

impl Op {
    /// Every root the call reads or writes in
    pub fn roots(&self) -> Vec<&Root> {
        match self {
            Op::Rename { from, to, .. } | Op::RenameFolder { from, to } | Op::Copy { from, to, .. } if from.root != to.root => vec![&from.root, &to.root],
            _ => vec![self.root()],
        }
    }

    /// The root the call writes in
    pub fn root(&self) -> &Root {
        match self {
            Op::MakeFolder { at } | Op::Put { at, .. } | Op::Delete { at, .. } | Op::Restore { at, .. } => &at.root,
            Op::Rename { to, .. } | Op::RenameFolder { to, .. } | Op::Copy { to, .. } => &to.root,
        }
    }
    fn rank(&self) -> u8 {
        match self {
            Op::Restore { .. } => 0,
            Op::MakeFolder { .. } => 1,
            Op::Rename { .. } | Op::RenameFolder { .. } => 2,
            Op::Copy { .. } => 3,
            Op::Put { .. } => 4,
            Op::Delete { folder: false, .. } => 5,
            Op::Delete { folder: true, .. } => 6,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub op: Op,
    // the staged entries it settles
    spots: Vec<Spot>,
    by: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub committed: Vec<Op>,
    /// what each committed call made, beside `committed` (a save's new
    /// version, which a platform layer marks its copy in sync with)
    pub made: Vec<Option<VersionId>>,
    /// refused by the core or the edge: kept on this device, marked
    pub refused: Vec<(Spot, String)>,
    /// stopped for now (offline, the client out)
    pub later: Option<String>,
    pub questions: Vec<Question>,
}

#[derive(Default)]
pub struct Stage {
    overlay: BTreeMap<Spot, Pending>,
    photos: Vec<photos::Change>,
    restores: Vec<(Spot, VersionId)>,
    pub guard: Guard,
    // files open for writing now: never committed half written
    held: HashMap<Spot, u32>,
    seq: u64,
}

fn parent_path(s: &Spot) -> &str {
    s.path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn stored<'t>(tree: &'t Tree, s: &Spot) -> Option<&'t Node> {
    let id = |folder| match &s.root {
        Root::Own if s.path.is_empty() => Id::files(),
        Root::Own => Id::own(s.path.as_bytes(), folder),
        Root::Space(r) => Id::space(r, s.path.as_bytes(), folder),
    };
    tree.get(&id(false)).or_else(|| tree.get(&id(true)))
}

/// Whether the person may write in a root, by the tree's marks: a space's
/// folder is read only at Read and Comment
pub fn writable(tree: &Tree, root: &Root) -> bool {
    match root {
        Root::Own => tree.get(&Id::files()).is_some(),
        Root::Space(r) => tree.get(&Id::space(r, b"", true)).is_some_and(|n| !n.read_only),
    }
}

fn may_write(tree: &Tree, s: &Spot) -> Result<(), Refused> {
    if !writable(tree, &s.root) || stored(tree, s).is_some_and(|n| n.read_only) {
        return Err(Refused::ReadOnly);
    }
    Ok(())
}

fn may_remove(tree: &Tree, s: &Spot) -> Result<(), Refused> {
    if s.path.is_empty() || stored(tree, s).is_some_and(|n| n.fixed) {
        return Err(Refused::Fixed);
    }
    may_write(tree, s)?;
    // a folder with a name in it that cannot change cannot move or go
    if let Some(n) = stored(tree, s) {
        if tree.under(&n.id).iter().any(|c| c.read_only) {
            return Err(Refused::ReadOnly);
        }
    }
    Ok(())
}

fn spot_of(n: &Node) -> Option<Spot> {
    match &n.home {
        Home::Own(p) => Some(Spot::own(std::str::from_utf8(p).ok()?)),
        Home::Space { record, path } => Some(Spot::space(record, std::str::from_utf8(path).ok()?)),
        _ => None,
    }
}

impl Stage {
    pub fn new() -> Stage {
        Stage::default()
    }

    /// Whether anything waits to commit
    pub fn is_empty(&self) -> bool {
        self.overlay.is_empty() && self.restores.is_empty()
    }
    pub fn len(&self) -> usize {
        self.overlay.len()
    }
    pub fn pending(&self, s: &Spot) -> bool {
        self.overlay.contains_key(s)
    }
    /// Deletions staged and not yet committed
    pub fn deletions(&self) -> usize {
        self.overlay.values().filter(|p| matches!(p.local, Local::Gone { folder: false })).count()
    }
    /// Every place a staged change waits on (a file being committed reads
    /// from its staging)
    pub fn spots(&self) -> HashSet<Spot> {
        self.overlay.keys().cloned().collect()
    }

    // entries that come to nothing: a file back as stored, a folder that
    // is stored, a place gone that storage never had
    fn drop_settled(&mut self, tree: &Tree) {
        self.overlay.retain(|s, e| match &e.local {
            Local::File { stage: None, origin: Some((o, _)) } => o != s,
            Local::Folder { origin } => !(stored(tree, s).is_some_and(|n| n.kind == Kind::Folder) && origin.as_ref().is_none_or(|o| o == s)),
            Local::Gone { .. } => stored(tree, s).is_some(),
            _ => true,
        });
    }

    /// The library changes recorded, for the worker to make
    pub fn take_photos(&mut self) -> Vec<photos::Change> {
        std::mem::take(&mut self.photos)
    }

    fn current(&self, tree: &Tree, s: &Spot) -> Option<Local> {
        if let Some(p) = self.overlay.get(s) {
            return Some(p.local.clone());
        }
        let n = stored(tree, s)?;
        Some(match n.kind {
            Kind::File => Local::File { stage: None, origin: Some((s.clone(), n.version)) },
            Kind::Folder => Local::Folder { origin: Some(s.clone()) },
        })
    }

    // the stored file whose identity a place holds now: its own, or one
    // renamed there
    fn stored_file(&self, tree: &Tree, s: &Spot) -> Option<Spot> {
        match self.current(tree, s)? {
            Local::File { origin: Some((o, _)), .. } if stored(tree, &o).is_some_and(|n| n.kind == Kind::File) => Some(o),
            _ => None,
        }
    }

    fn put(&mut self, s: Spot, local: Local, by: &str, now: u64) {
        self.seq += 1;
        self.overlay.insert(s, Pending { local, at: now, by: by.to_string(), refused: None, seq: self.seq, del: None });
    }

    /// What a place holds with its staged changes; None: as the tree has it
    pub fn staged(&self, s: &Spot) -> Option<Staged> {
        self.overlay.get(s).map(|p| match &p.local {
            Local::File { stage, origin } => Staged::File { stage: *stage, origin: origin.clone() },
            Local::Folder { .. } => Staged::Folder,
            Local::Gone { .. } => Staged::Gone,
        })
    }

    /// The staged places directly inside a folder (gone ones too)
    pub fn staged_in(&self, dir: &Spot) -> Vec<(Spot, Staged)> {
        self.overlay
            .keys()
            .filter(|k| k.root == dir.root && k.path.len() > dir.path.len() && parent_path(k) == dir.path)
            .filter_map(|k| Some((k.clone(), self.staged(k)?)))
            .collect()
    }

    /// Every staged file's bytes still waited on: the platform layer drops
    /// the rest
    pub fn stage_ids(&self) -> HashSet<StageId> {
        self.staged_files().into_iter().map(|f| f.1).collect()
    }

    /// Each place with staged bytes, the bytes, and the version they go on
    pub fn staged_files(&self) -> Vec<(Spot, StageId, Option<VersionId>)> {
        self.overlay
            .iter()
            .filter_map(|(s, p)| match &p.local {
                Local::File { stage: Some(id), origin } => Some((s.clone(), *id, origin.as_ref().and_then(|o| o.1))),
                _ => None,
            })
            .collect()
    }

    /// A file open for writing: never committed while it is
    pub fn hold(&mut self, s: &Spot) {
        *self.held.entry(s.clone()).or_default() += 1;
    }

    /// Closed again: it commits once the folder is quiet from now
    pub fn unhold(&mut self, s: &Spot, now: u64) {
        if let Some(n) = self.held.get_mut(s) {
            *n -= 1;
            if *n == 0 {
                self.held.remove(s);
            }
        }
        if let Some(p) = self.overlay.get_mut(s) {
            p.at = p.at.max(now);
        }
    }

    // holds follow a rename, a folder's with everything in it
    fn move_holds(&mut self, a: &Spot, b: &Spot) {
        let moving: Vec<Spot> = self.held.keys().filter(|k| *k == a || k.inside(a)).cloned().collect();
        for k in moving {
            if let Some(n) = self.held.remove(&k) {
                let to = if k == *a { b.clone() } else { k.moved(a, b) };
                *self.held.entry(to).or_default() += n;
            }
        }
    }

    // every place inside a folder, stored or staged
    fn inside(&self, tree: &Tree, dir: &Spot) -> Vec<Spot> {
        let mut out: Vec<Spot> = self.overlay.keys().filter(|k| k.inside(dir)).cloned().collect();
        if let Some(n) = stored(tree, dir) {
            out.extend(tree.under(&n.id).iter().filter_map(|c| spot_of(c)));
        }
        out.sort();
        out.dedup();
        out
    }

    fn photos_change(&mut self, a: Action) -> Result<Outcome, Refused> {
        match photos::change(a) {
            photos::Change::NotMedia { name } => Err(Refused::NotMedia(name)),
            c => {
                self.photos.push(c.clone());
                Ok(Outcome::Photos(c))
            }
        }
    }

    /// One thing that happened in the folder, by `program`
    pub fn record(&mut self, tree: &Tree, ev: Event, program: &str, now: u64) -> Result<Outcome, Refused> {
        match ev {
            Event::Link { .. } => Err(Refused::Link),
            Event::Wrote { at: Target::Store(s), stage } => {
                may_write(tree, &s)?;
                let origin = match self.current(tree, &s) {
                    Some(Local::File { origin, .. }) => origin,
                    _ => None,
                };
                if origin.as_ref().is_some_and(|(o, _)| *o == s) && !litter(s.name(), false) {
                    self.guard.rewrote(program, now);
                }
                let out = if litter(s.name(), false) { Outcome::LocalOnly } else { Outcome::Staged };
                self.put(s, Local::File { stage: Some(stage), origin }, program, now);
                Ok(out)
            }
            Event::Wrote { at: Target::Photo(entry), stage } => self.photos_change(Action::Rewrite { entry, stage }),
            Event::Wrote { at: Target::NewPhoto(name), stage } => self.photos_change(Action::DropIn { name, stage }),
            Event::Made { at: Target::Store(s) } => {
                may_write(tree, &s)?;
                if !matches!(self.current(tree, &s), Some(Local::Folder { .. })) {
                    self.put(s, Local::Folder { origin: None }, program, now);
                }
                Ok(Outcome::Staged)
            }
            // a folder made in Photos is never kept: its files come as a dropped folder
            Event::Made { .. } => Ok(Outcome::LocalOnly),
            Event::DroppedFolder { files } => self.photos_change(Action::DropFolder { files }),
            Event::Renamed { from: Target::Store(a), to: Target::Store(b) } => self.rename(tree, a, b, program, now),
            Event::Renamed { from: Target::Photo(entry), to: Target::NewPhoto(name) } => self.photos_change(Action::Rename { entry, name }),
            Event::Renamed { from: Target::Photo(entry), to: Target::Photo(other) } => {
                let name = tree.get(&Id::photo(&other)).map(|n| n.name.clone()).ok_or(Refused::NotFound)?;
                self.photos_change(Action::Rename { entry, name })
            }
            Event::Renamed { from: Target::Photo(entry), to: Target::Store(to) } => {
                may_write(tree, &to)?;
                self.photos_change(Action::ToFiles { entry, to })
            }
            Event::Renamed { from: Target::Store(from), to: Target::Photo(_) | Target::NewPhoto(_) } => {
                let version = match self.current(tree, &from) {
                    Some(Local::File { origin, .. }) => origin.and_then(|o| o.1),
                    _ => return Err(Refused::NotFound),
                };
                self.photos_change(Action::FromFiles { from, version })
            }
            Event::Renamed { from: Target::NewPhoto(_), .. } => Err(Refused::NotFound),
            Event::Deleted { at: Target::Store(s) } | Event::MovedOut { at: Target::Store(s) } => self.delete(tree, s, program, now),
            Event::Deleted { at: Target::Photo(entry) } => self.photos_change(Action::Delete { entry }),
            Event::MovedOut { at: Target::Photo(entry) } => self.photos_change(Action::MoveOut { entry }),
            Event::Deleted { .. } | Event::MovedOut { .. } => Err(Refused::NotFound),
        }
    }

    /// A file's new bytes on the version it was opened at (the platform
    /// layer carries it in the open handle): if the file moved on since,
    /// the save becomes a conflict beside it, never an overwrite
    pub fn wrote_on(&mut self, tree: &Tree, s: Spot, stage: StageId, base: Option<VersionId>, program: &str, now: u64) -> Result<Outcome, Refused> {
        let out = self.record(tree, Event::Wrote { at: Target::Store(s.clone()), stage }, program, now)?;
        if let Some(Pending { local: Local::File { origin: Some((o, v)), .. }, .. }) = self.overlay.get_mut(&s) {
            if *o == s {
                *v = base;
            }
        }
        Ok(out)
    }

    fn rename(&mut self, tree: &Tree, a: Spot, b: Spot, program: &str, now: u64) -> Result<Outcome, Refused> {
        may_write(tree, &b)?;
        // a move out of a space the person may only read is a copy only
        let copy_only = a.root != b.root && !writable(tree, &a.root);
        if !copy_only {
            may_remove(tree, &a)?;
        }
        let cur = self.current(tree, &a).ok_or(Refused::NotFound)?;
        if !copy_only {
            self.move_holds(&a, &b);
        }
        let mut dels: Vec<(Spot, u64)> = Vec::new();
        // a move into another root, or onto a name that never leaves this
        // device, takes the file out of where it was: a deletion there, for
        // the mass-change guard as any other
        if !copy_only && (a.root != b.root || litter(b.name(), false)) {
            let files = match cur {
                Local::Folder { .. } => self.inside(tree, &a),
                _ => vec![a.clone()],
            };
            for f in files {
                if self.stored_file(tree, &f).is_some() {
                    let id = self.guard.deleted(program, now);
                    dels.push((f, id));
                }
            }
        }
        match cur {
            Local::Gone { .. } => return Err(Refused::NotFound),
            Local::Folder { origin } => {
                for c in self.inside(tree, &a) {
                    let Some(local) = self.current(tree, &c) else { continue };
                    let local = match local {
                        Local::Gone { .. } => continue,
                        l => l,
                    };
                    self.put(c.moved(&a, &b), local, program, now);
                    if !copy_only {
                        let folder = matches!(self.current(tree, &c), Some(Local::Folder { .. }));
                        self.put(c, Local::Gone { folder }, program, now);
                    }
                }
                self.put(b, Local::Folder { origin }, program, now);
                if !copy_only {
                    self.put(a, Local::Gone { folder: true }, program, now);
                }
            }
            file => {
                self.put(b, file, program, now);
                if !copy_only {
                    self.put(a, Local::Gone { folder: false }, program, now);
                }
            }
        }
        for (f, id) in dels {
            if let Some(e) = self.overlay.get_mut(&f) {
                e.del = Some(id);
            }
        }
        Ok(Outcome::Staged)
    }

    fn delete(&mut self, tree: &Tree, s: Spot, program: &str, now: u64) -> Result<Outcome, Refused> {
        may_remove(tree, &s)?;
        let cur = self.current(tree, &s).ok_or(Refused::NotFound)?;
        let mut gone = vec![];
        if let Local::Folder { .. } = cur {
            for c in self.inside(tree, &s) {
                match self.current(tree, &c) {
                    Some(Local::Gone { .. }) | None => {}
                    Some(l) => gone.push((c, matches!(l, Local::Folder { .. }))),
                }
            }
        }
        gone.push((s, matches!(cur, Local::Folder { .. })));
        for (c, folder) in gone {
            let mut del = None;
            if !folder {
                if let Some(o) = self.stored_file(tree, &c) {
                    let id = self.guard.deleted(program, now);
                    del = Some(id);
                    // a stored file renamed here and deleted: its deletion
                    // is this program's, held with the rest
                    if let Some(e) = self.overlay.get_mut(&o).filter(|e| matches!(e.local, Local::Gone { .. })) {
                        e.by = program.to_string();
                        e.del = Some(id);
                    }
                }
            }
            self.put(c.clone(), Local::Gone { folder }, program, now);
            if let Some(e) = self.overlay.get_mut(&c) {
                e.del = del;
            }
        }
        Ok(Outcome::Staged)
    }

    /// The storage calls the staged changes come to, in the order they are
    /// made, with the entries each settles. Only what has settled: the
    /// folder quiet for `SETTLE` (or a change waiting `MOST_WAIT`), and a
    /// deletion `SETTLE_DELETE`
    pub fn plan(&self, tree: &Tree, now: u64) -> Vec<Planned> {
        let quiet = self
            .overlay
            .iter()
            .filter(|(s, p)| !matches!(p.local, Local::Gone { .. }) && !self.held.contains_key(*s))
            .all(|(_, p)| p.at + SETTLE <= now);
        let ready = |p: &Pending| quiet || p.at + MOST_WAIT <= now;
        // a stored file left its place: a staged file elsewhere in the same
        // root carrying its identity is its rename
        let vacated = |o: &Spot| match self.overlay.get(o).map(|p| &p.local) {
            Some(Local::Gone { .. }) | Some(Local::Folder { .. }) => true,
            Some(Local::File { origin, .. }) => origin.as_ref().map(|x| &x.0) != Some(o),
            None => false,
        };
        let mut claims: HashMap<&Spot, &Spot> = HashMap::new();
        let mut folder_claims: HashMap<&Spot, &Spot> = HashMap::new();
        for (p, e) in &self.overlay {
            if litter(p.name(), false) || e.refused.is_some() {
                continue;
            }
            match &e.local {
                Local::File { origin: Some((o, _)), .. } if o != p && o.root == p.root && vacated(o) => {
                    claims.entry(o).or_insert(p);
                }
                Local::Folder { origin: Some(o) } if o != p && o.root == p.root && vacated(o) => {
                    folder_claims.entry(o).or_insert(p);
                }
                _ => {}
            }
        }
        let replaced = |p: &Spot| -> Option<VersionId> {
            if claims.contains_key(p) {
                return None;
            }
            stored(tree, p).filter(|n| n.kind == Kind::File).and_then(|n| n.version)
        };
        let mut out: Vec<Planned> = Vec::new();
        for (p, e) in &self.overlay {
            if litter(p.name(), false) || e.refused.is_some() || !ready(e) || self.held.contains_key(p) {
                continue;
            }
            let one = |op: Op, spots: Vec<Spot>| Planned { op, spots, by: e.by.clone() };
            match &e.local {
                Local::File { stage, origin: Some((o, v)) } if o == p => {
                    if let Some(stage) = stage {
                        out.push(one(Op::Put { at: p.clone(), base: *v, stage: *stage }, vec![p.clone()]));
                    }
                }
                Local::File { stage, origin: Some((o, _)) } if claims.get(o) == Some(&p) => {
                    // the place it left settles with it, unless a new file is
                    // there now: that one commits on its own, after it
                    let mut spots = vec![p.clone()];
                    if !matches!(self.overlay.get(o).map(|x| &x.local), Some(Local::File { .. })) {
                        spots.push(o.clone());
                    }
                    out.push(one(Op::Rename { from: o.clone(), to: p.clone(), over: replaced(p), then: *stage }, spots));
                }
                Local::File { stage, origin: Some((o, _)) } => {
                    // half of a move into another root waits as its deletion does
                    let moving = self.overlay.get(o).is_some_and(|x| matches!(x.local, Local::Gone { .. }));
                    if moving && e.at + SETTLE_DELETE > now {
                        continue;
                    }
                    out.push(one(Op::Copy { from: o.clone(), to: p.clone(), then: *stage }, vec![p.clone()]));
                }
                Local::File { stage: Some(stage), origin: None } => {
                    out.push(one(Op::Put { at: p.clone(), base: replaced(p), stage: *stage }, vec![p.clone()]));
                }
                Local::File { stage: None, origin: None } => {}
                Local::Folder { .. } => {
                    if stored(tree, p).is_none_or(|n| n.kind != Kind::Folder) {
                        out.push(one(Op::MakeFolder { at: p.clone() }, vec![p.clone()]));
                    }
                }
                Local::Gone { folder } => {
                    if claims.contains_key(p) || (e.at + SETTLE_DELETE > now) {
                        continue;
                    }
                    if let Some(n) = stored(tree, p) {
                        out.push(one(Op::Delete { at: p.clone(), folder: *folder, base: n.version }, vec![p.clone()]));
                    }
                }
            }
        }
        // a stored folder renamed with nothing else changed in it is one
        // call, the outermost first so it takes the folders in it along
        let mut folder_claims: Vec<(&Spot, &Spot)> = folder_claims.into_iter().collect();
        folder_claims.sort_by_key(|(o, _)| (o.path.matches('/').count(), (*o).clone()));
        for (o, p) in folder_claims {
            let files: Vec<Spot> = stored(tree, o)
                .map(|n| tree.under(&n.id).into_iter().filter(|c| c.kind == Kind::File).filter_map(spot_of).collect())
                .unwrap_or_default();
            let all_renamed = files.iter().all(|f| {
                out.iter().any(|x| matches!(&x.op, Op::Rename { from, to, then: None, over: None } if from == f && *to == f.moved(o, p)))
            });
            let quiet_inside = self.overlay.iter().filter(|(k, _)| k.inside(p) || *k == p || k.inside(o) || *k == o).all(|(k, e)| match &e.local {
                Local::File { origin: Some((x, _)), stage: None } => x.inside(o) && *k == x.moved(o, p),
                Local::Folder { origin: Some(x) } => (x.inside(o) || x == o) && *k == x.moved(o, p),
                Local::Gone { .. } => k.inside(o) || k == o,
                _ => false,
            });
            if !all_renamed || !quiet_inside || !self.overlay.get(p).is_some_and(&ready) {
                continue;
            }
            let mut spots = vec![o.clone(), p.clone()];
            out.retain(|x| {
                let inside = match &x.op {
                    Op::Rename { from, .. } | Op::Delete { at: from, .. } => from.inside(o) || from == o,
                    Op::MakeFolder { at } => at.inside(p) || at == p,
                    _ => false,
                };
                if inside {
                    spots.extend(x.spots.iter().cloned());
                }
                !inside
            });
            spots.extend(self.overlay.keys().filter(|k| k.inside(o) || k.inside(p)).cloned());
            spots.sort();
            spots.dedup();
            let by = self.overlay[p].by.clone();
            out.push(Planned { op: Op::RenameFolder { from: o.clone(), to: p.clone() }, spots, by });
        }
        out.sort_by(|a, b| a.op.rank().cmp(&b.op.rank()).then_with(|| depth(&a.op).cmp(&depth(&b.op))));
        // folders deepest first as they go
        let (keep, mut folders): (Vec<_>, Vec<_>) = out.into_iter().partition(|x| !matches!(x.op, Op::Delete { folder: true, .. }));
        folders.sort_by_key(|x| std::cmp::Reverse(depth(&x.op)));
        let mut out = keep;
        out.extend(folders);
        order_renames(&mut out);
        let mut restores: Vec<Planned> = self.restores.iter().map(|(at, version)| Planned { op: Op::Restore { at: at.clone(), version: *version }, spots: vec![], by: String::new() }).collect();
        restores.extend(out);
        restores
    }

    /// The settled changes committed through `store`, in the plan's order.
    /// A program over the mass-change line keeps its deletions until
    /// answered; a root the person may only read is refused here, before
    /// any call; the first "not now" stops the rest until the next step
    pub fn commit(&mut self, tree: &Tree, store: &mut dyn DriveStore, now: u64) -> Report {
        let mut batch = self.take(tree, now);
        batch.run(store);
        self.finish(batch, now)
    }

    /// The settled changes' calls taken to make, so the platform layer can
    /// make them (`Batch::run`) holding nothing of its own, and settle them
    /// after (`finish`). Changes recorded meanwhile are kept: a commit
    /// settles only what it read.
    pub fn take(&mut self, tree: &Tree, now: u64) -> Batch {
        self.drop_settled(tree);
        let mut batch = Batch::default();
        for p in self.plan(tree, now) {
            // a held program's deletions wait, however they were staged, and
            // so do its copies into another root (each half of a move)
            let deletion = match &p.op {
                Op::Delete { at, .. } => Some(at),
                Op::Copy { from, .. } => Some(from),
                _ => None,
            };
            if let Some(at) = deletion {
                let held = match self.overlay.get(at).and_then(|e| e.del) {
                    Some(id) => self.guard.holds(&p.by, id),
                    None => self.guard.holding(&p.by),
                };
                if held {
                    continue;
                }
            }
            if !writable(tree, p.op.root()) {
                for s in &p.spots {
                    if let Some(e) = self.overlay.get_mut(s) {
                        e.refused = Some(Refused::ReadOnly.to_string());
                    }
                    batch.refused.push((s.clone(), Refused::ReadOnly.to_string()));
                }
                continue;
            }
            let seqs = p.spots.iter().filter_map(|s| Some((s.clone(), self.overlay.get(s)?.seq))).collect();
            batch.todo.push((p, seqs));
        }
        batch
    }

    /// A batch's results settled: what committed leaves the stage (unless
    /// changed again meanwhile), what the edge refused stays here marked
    pub fn finish(&mut self, batch: Batch, now: u64) -> Report {
        let mut report = Report { refused: batch.refused, ..Default::default() };
        let mut done = batch.done.into_iter();
        for (p, seqs) in batch.todo {
            let Some(Some(r)) = done.next() else { continue };
            // only an entry as it was taken: a change recorded since stays
            let same = |s: &Spot, e: &Pending| seqs.iter().any(|(x, q)| x == s && *q == e.seq);
            match r {
                Ok(made) => {
                    // a change recorded since, on the version this one replaced,
                    // goes on top of the version made now: never a conflict with itself
                    if let (Some(v), Op::Put { at: to, .. } | Op::Rename { to, .. } | Op::Copy { to, .. }) = (made, &p.op) {
                        let from = match &p.op {
                            Op::Rename { from, .. } => Some(from),
                            _ => None,
                        };
                        for e in self.overlay.values_mut() {
                            if let Local::File { origin: Some((o, ov)), .. } = &mut e.local {
                                if o == to || Some(&*o) == from {
                                    *o = to.clone();
                                    *ov = Some(v);
                                }
                            }
                        }
                    }
                    if let Op::Delete { at, folder: false, base: Some(v) } = &p.op {
                        self.guard.committed(&p.by, at.clone(), *v, now);
                    }
                    if let Op::Restore { at, version } = &p.op {
                        if let Some(i) = self.restores.iter().position(|(a, v)| a == at && v == version) {
                            self.restores.remove(i);
                        }
                    }
                    for s in &p.spots {
                        if self.overlay.get(s).is_some_and(|e| same(s, e)) {
                            self.overlay.remove(s);
                        }
                    }
                    report.committed.push(p.op);
                    report.made.push(made);
                }
                // waits for the next step, the rest of its root with it
                Err(StoreError::Later(e)) => {
                    report.later = Some(e);
                }
                Err(StoreError::Refused(e)) => {
                    for s in &p.spots {
                        if let Some(x) = self.overlay.get_mut(s).filter(|x| same(s, x)) {
                            x.refused = Some(e.clone());
                        }
                        report.refused.push((s.clone(), e.clone()));
                    }
                }
                Err(StoreError::Missing(_)) => {
                    for s in &p.spots {
                        if self.overlay.get(s).is_some_and(|e| same(s, e)) {
                            self.overlay.remove(s);
                        }
                    }
                }
            }
        }
        self.settle_moved_folders(&report.committed);
        report.questions = self.guard.questions(now);
        report
    }

    // a folder moved file by file (its name taken by another folder in the
    // same commit, so no one rename for it): once nothing of it is still
    // staged, the folder it went to and the one it left settle with the
    // renames that emptied it
    fn settle_moved_folders(&mut self, committed: &[Op]) {
        let moved: Vec<(&Spot, &Spot)> = committed
            .iter()
            .filter_map(|op| match op {
                Op::Rename { from, to, .. } => Some((from, to)),
                _ => None,
            })
            .collect();
        let busy = |k: &Spot, overlay: &BTreeMap<Spot, Pending>| overlay.keys().any(|x| x.inside(k));
        let settled: Vec<Spot> = self
            .overlay
            .iter()
            .filter(|(k, e)| match &e.local {
                Local::Folder { origin: Some(x) } => {
                    !busy(k, &self.overlay) && !busy(x, &self.overlay) && moved.iter().any(|(f, t)| f.inside(x) && t.inside(k))
                }
                Local::Gone { folder: true } => !busy(k, &self.overlay) && moved.iter().any(|(f, _)| f.inside(k)),
                _ => false,
            })
            .map(|(k, _)| k.clone())
            .collect();
        for k in settled {
            self.overlay.remove(&k);
        }
    }

    /// The mass-change question answered. "Delete them": the program's
    /// deletions go on. "Put them back": its deletions not yet committed
    /// are dropped, so the files show again as they were, and those
    /// committed within the window are restored at the next step. The
    /// places put back.
    pub fn answer(&mut self, tree: &Tree, program: &str, delete: bool, now: u64) -> Vec<Spot> {
        let upto = self.guard.last(program);
        self.answer_upto(tree, program, delete, upto, now)
    }

    /// The same for the deletions a question covered (`Question::upto`):
    /// those after it stay held and are asked about anew
    pub fn answer_upto(&mut self, tree: &Tree, program: &str, delete: bool, upto: u64, _now: u64) -> Vec<Spot> {
        if delete {
            self.guard.allow(program, upto);
            return vec![];
        }
        let back: Vec<Spot> = self
            .overlay
            .iter()
            .filter(|(s, p)| p.by == program && matches!(p.local, Local::Gone { .. }) && p.del.is_none_or(|d| d <= upto) && stored(tree, s).is_some())
            .map(|(s, _)| s.clone())
            .collect();
        for s in &back {
            self.overlay.remove(s);
        }
        // and where they were moved to, into another root or onto litter
        let moved: Vec<Spot> = self
            .overlay
            .iter()
            .filter(|(_, p)| p.by == program && matches!(&p.local, Local::File { origin: Some((o, _)), .. } if back.contains(o)))
            .map(|(s, _)| s.clone())
            .collect();
        for s in moved {
            self.overlay.remove(&s);
        }
        let committed = self.guard.put_back(program, upto);
        let mut out = back;
        out.extend(committed.iter().map(|(s, _)| s.clone()));
        self.restores.extend(committed);
        out.sort();
        out
    }
}

fn depth(op: &Op) -> usize {
    let at = match op {
        Op::MakeFolder { at } | Op::Put { at, .. } | Op::Delete { at, .. } | Op::Restore { at, .. } => at,
        Op::Rename { to, .. } | Op::RenameFolder { to, .. } | Op::Copy { to, .. } => to,
    };
    at.path.matches('/').count()
}

// a rename that frees a name goes before what lands on it (a rename, a
// folder's, a copy, a save, a new folder): a folder renamed onto the name
// another folder leaves, or a file made where one was renamed away from, in
// the same commit, never lands on what is still there (found by the Android
// provider's model test: files lost under another folder, a new file saved
// as a conflict beside the one leaving)
fn order_renames(out: &mut [Planned]) {
    let n = out.len();
    // what a rename moves away from, and where it lands
    fn from(op: &Op) -> Option<&Spot> {
        match op {
            Op::Rename { from, .. } | Op::RenameFolder { from, .. } => Some(from),
            _ => None,
        }
    }
    fn to(op: &Op) -> Option<&Spot> {
        match op {
            Op::Rename { to, .. } | Op::RenameFolder { to, .. } | Op::Copy { to, .. } => Some(to),
            Op::Put { at, .. } | Op::MakeFolder { at } => Some(at),
            _ => None,
        }
    }
    // x leaves the name y lands on, a folder above it, or (y a folder) a
    // name inside the folder y lands on
    let frees = |x: &Op, y: &Op| match (from(x), to(y)) {
        (Some(f), Some(t)) => f == t || t.inside(f) || (matches!(y, Op::RenameFolder { .. }) && f.inside(t)),
        _ => false,
    };
    for _ in 0..n {
        let mut moved = false;
        for i in 0..n {
            for j in i + 1..n {
                if frees(&out[j].op, &out[i].op) {
                    out.swap(i, j);
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

// the call made, and the file version it made, if any
fn run(store: &mut dyn DriveStore, op: &Op) -> Result<Option<VersionId>, StoreError> {
    match op {
        Op::MakeFolder { at } => store.make_folder(at).map(|_| None),
        Op::Rename { from, to, over, then } => {
            let v = store.rename(from, to, *over)?;
            match then {
                Some(stage) => store.put_on(to, *stage, Some(v)).map(Some),
                None => Ok(Some(v)),
            }
        }
        Op::RenameFolder { from, to } => store.rename_folder(from, to).map(|_| None),
        Op::Copy { from, to, then } => {
            let v = store.copy(from, to)?;
            match then {
                Some(stage) => store.put_on(to, *stage, Some(v)).map(Some),
                None => Ok(Some(v)),
            }
        }
        Op::Put { at, base, stage } => store.put_on(at, *stage, *base).map(Some),
        Op::Delete { at, folder, .. } => store.delete(at, *folder).map(|_| None),
        Op::Restore { at, version } => store.restore(at, *version).map(Some),
    }
}

