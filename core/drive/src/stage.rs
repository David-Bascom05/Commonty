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
use crate::store::{DriveStore, Held, Made, Root, Spot, StageId, StoreError};
use crate::tree::{Home, Id, Kind, Node, Tree};
use commonty_storage_core::index::VersionId;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Bound;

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
    // the stored file the person saw here when this place first changed:
    // what lands here replaces that version and no other
    over: Option<VersionId>,
    // while the bytes here are still being written: the last ones that were
    // closed here, kept until these are
    writing: Option<Option<(StageId, Option<VersionId>)>>,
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

#[derive(Debug)]
struct Todo {
    call: Planned,
    // the entries it settles, as they were taken
    seqs: Vec<(Spot, u64)>,
    done: Option<Result<Made, StoreError>>,
    settled: bool,
}

/// The calls taken to make, made with no lock of the platform layer held:
/// `next` gives one call, `answer` takes what it came to, and
/// `Stage::settle` applies the answers so far. It can stop between any two
/// of these for good (a quit, a crash) or go on later; `run` drives it
/// through a store, `Stage::finish` settles the rest and reports
#[derive(Debug, Default)]
pub struct Batch {
    todo: Vec<Todo>,
    refused: Vec<(Spot, String)>,
    // roots a call was put off in: the calls after it touching them wait too
    stopped: HashSet<Root>,
    // the call given and not answered
    given: Option<usize>,
    // how far every call is answered or passed over
    at: usize,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.todo.is_empty()
    }
    /// The calls, in order
    pub fn ops(&self) -> impl Iterator<Item = &Op> {
        self.todo.iter().map(|t| &t.call.op)
    }

    /// The next call to make, if any `pick` takes: in the batch's order, no
    /// further than the first call that `pick` leaves, so no call runs
    /// before one it may follow. A call put off ("not now") puts off every
    /// later call touching its roots, and theirs in turn: a space that
    /// cannot be reached never holds up the person's own files. A call that
    /// goes after one refused, changed or not made is not made either
    pub fn next(&mut self, pick: &dyn Fn(&Op) -> bool) -> Option<Op> {
        if !self.more() || !pick(&self.todo[self.at].call.op) {
            return None;
        }
        self.given = Some(self.at);
        Some(self.op_now(&self.todo[self.at]))
    }

    /// Whether a call is left to make, by whichever store: those put off or
    /// left out passed over
    pub fn more(&mut self) -> bool {
        while let Some(t) = self.todo.get(self.at) {
            let went = |j: &usize| matches!(self.todo[*j].done, Some(Ok(_)) | Some(Err(StoreError::Missing(_))));
            let roots: Vec<Root> = t.call.op.roots().into_iter().cloned().collect();
            if t.done.is_none() && roots.iter().any(|r| self.stopped.contains(r)) {
                self.stopped.extend(roots);
            } else if t.done.is_none() && t.call.after.iter().all(went) {
                return true;
            }
            self.at += 1;
        }
        false
    }

    // the call, a rename's base the version the save before it made
    fn op_now(&self, t: &Todo) -> Op {
        let mut op = t.call.op.clone();
        if let (Op::Rename { base, .. }, Some(j)) = (&mut op, t.call.saved) {
            if let Some(Ok(Made { version: Some(v), .. })) = &self.todo[j].done {
                *base = Some(*v);
            }
        }
        op
    }

    /// What the call last given came to; one whose answer never came is
    /// `StoreError::Unsure`: whether it landed shows in the next listing
    pub fn answer(&mut self, r: Result<Made, StoreError>) {
        let Some(i) = self.given.take() else { return };
        if matches!(r, Err(StoreError::Later(_) | StoreError::Unsure(..))) {
            let roots: Vec<Root> = self.todo[i].call.op.roots().into_iter().cloned().collect();
            self.stopped.extend(roots);
        }
        self.todo[i].done = Some(r);
    }

    /// Each call made through `store`, in order
    pub fn run(&mut self, store: &mut dyn DriveStore) {
        self.run_where(store, &|_| true);
    }

    /// The same for the calls `pick` takes, in the batch's order (each
    /// store its own: the own files with the client lent, a space's through
    /// its own content)
    pub fn run_where(&mut self, store: &mut dyn DriveStore, pick: &dyn Fn(&Op) -> bool) {
        while let Some(op) = self.next(pick) {
            let r = op.call(store);
            self.answer(r);
        }
    }
}

/// A storage call planned: each is one call of the store, and each write
/// holds only for the version it was planned on
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    MakeFolder { at: Spot },
    /// the file at version `base`, onto version `over` of the one it replaces
    Rename { from: Spot, to: Spot, over: Option<VersionId>, base: Option<VersionId> },
    /// `holds`: every file in it when planned; with any other in it, or any
    /// changed, nothing moves
    RenameFolder { from: Spot, to: Spot, holds: Vec<Held> },
    Copy { from: Spot, to: Spot, over: Option<VersionId>, base: Option<VersionId> },
    Put { at: Spot, base: Option<VersionId>, stage: StageId },
    Delete { at: Spot, folder: bool, base: Option<VersionId> },
    Restore { at: Spot, version: VersionId },
}

impl Op {
    /// The one store call this is
    pub fn call(&self, store: &mut dyn DriveStore) -> Result<Made, StoreError> {
        let made = Made::from;
        match self {
            Op::MakeFolder { at } => store.make_folder(at).map(|_| Made::default()),
            Op::Rename { from, to, over, base } => store.rename(from, to, *over, *base).map(made),
            Op::RenameFolder { from, to, holds } => store.rename_folder(from, to, holds).map(|moved| Made { version: None, moved }),
            Op::Copy { from, to, over, base } => store.copy(from, to, *over, *base).map(made),
            Op::Put { at, base, stage } => store.put_on(at, *stage, *base).map(made),
            Op::Delete { at, folder: true, .. } => store.delete_folder(at).map(|_| Made::default()),
            Op::Delete { at, base, .. } => store.delete(at, *base).map(|_| Made::default()),
            Op::Restore { at, version } => store.restore(at, *version).map(made),
        }
    }

    /// Every root the call reads or writes in
    pub fn roots(&self) -> Vec<&Root> {
        match self {
            Op::Rename { from, to, .. } | Op::RenameFolder { from, to, .. } | Op::Copy { from, to, .. } if from.root != to.root => vec![&from.root, &to.root],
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
    // where it lands, or what it deletes
    fn at(&self) -> &Spot {
        match self {
            Op::MakeFolder { at } | Op::Put { at, .. } | Op::Delete { at, .. } | Op::Restore { at, .. } => at,
            Op::Rename { to, .. } | Op::RenameFolder { to, .. } | Op::Copy { to, .. } => to,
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
    // the calls before it that it may not run without
    after: Vec<usize>,
    // the save on the file this renames, whose version it goes on from
    saved: Option<usize>,
    // a save on the file itself, not something new on its name
    on_itself: bool,
    // a file moved aside, out of a circle of names each taken by the next
    aside: bool,
}

impl Planned {
    fn none() -> Planned {
        Planned { op: Op::MakeFolder { at: Spot::own("") }, spots: vec![], by: String::new(), after: vec![], saved: None, on_itself: false, aside: false }
    }
}

// a call whose answer never came, with what it made if it landed
struct Unsure {
    op: Op,
    made: Made,
    todo: Todo,
}

// a call as the staged changes ask for it, before its order is known
#[derive(Clone)]
struct Want {
    op: Op,
    spots: Vec<Spot>,
    by: String,
    ready: bool,
    // the stored file whose place the entry took its bytes from
    origin: Option<Spot>,
    // new bytes on a file before its rename, for the entry it goes to
    first: Option<Spot>,
    on_itself: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub committed: Vec<Op>,
    /// refused by the core or the edge: kept on this device, marked
    pub refused: Vec<(Spot, String)>,
    /// stopped for now (offline, the client out)
    pub later: Option<String>,
    pub questions: Vec<Question>,
}

// The staged entries, and by each stored file the entries that carry it
#[derive(Default)]
struct Overlay {
    at: BTreeMap<Spot, Pending>,
    carry: BTreeMap<Spot, BTreeSet<Spot>>,
    // and by its version, whatever name the listing gives it now
    versions: HashMap<(u64, u64), BTreeSet<Spot>>,
}

fn key(v: VersionId) -> (u64, u64) {
    (v.device, v.seq)
}

impl std::ops::Deref for Overlay {
    type Target = BTreeMap<Spot, Pending>;
    fn deref(&self) -> &BTreeMap<Spot, Pending> {
        &self.at
    }
}

impl Overlay {
    fn insert(&mut self, s: Spot, p: Pending) {
        self.remove(&s);
        if let Local::File { origin: Some((o, v)), .. } = &p.local {
            self.carry.entry(o.clone()).or_default().insert(s.clone());
            if let Some(v) = v {
                self.versions.entry(key(*v)).or_default().insert(s.clone());
            }
        }
        self.at.insert(s, p);
    }
    fn remove(&mut self, s: &Spot) {
        if let Some(Pending { local: Local::File { origin: Some((o, v)), .. }, .. }) = self.at.remove(s) {
            if let Some(c) = v.and_then(|v| self.versions.get_mut(&key(v))) {
                c.remove(s);
                if c.is_empty() {
                    v.map(|v| self.versions.remove(&key(v)));
                }
            }
            if let Some(c) = self.carry.get_mut(&o) {
                c.remove(s);
                if c.is_empty() {
                    self.carry.remove(&o);
                }
            }
        }
    }
    // an entry's marks; its origin only through `carries`
    fn get_mut(&mut self, s: &Spot) -> Option<&mut Pending> {
        self.at.get_mut(s)
    }
    // whether a version is carried somewhere from a name other than `s`
    fn carried_from(&self, s: &Spot, v: VersionId) -> bool {
        let other = |x: &Spot| matches!(self.at.get(x).map(|e| &e.local), Some(Local::File { origin: Some((o, _)), .. }) if o != s);
        self.versions.get(&key(v)).is_some_and(|c| c.iter().any(other))
    }
    // whether any entry carries a stored file inside a folder
    fn carried_inside(&self, dir: &Spot) -> bool {
        let from = Spot { root: dir.root.clone(), path: format!("{}/", dir.path) };
        self.carry.range((Bound::Included(from), Bound::Unbounded)).next().is_some_and(|(k, _)| k.inside(dir))
    }
    fn carriers(&self, o: &Spot) -> Vec<Spot> {
        self.carry.get(o).into_iter().flatten().cloned().collect()
    }
    fn carries(&mut self, s: &Spot, to: Option<(Spot, Option<VersionId>)>) {
        let Some(mut e) = self.at.get(s).cloned() else { return };
        if let Local::File { origin, .. } = &mut e.local {
            *origin = to;
            self.insert(s.clone(), e);
        }
    }
}

#[derive(Default)]
pub struct Stage {
    overlay: Overlay,
    photos: Vec<photos::Change>,
    restores: Vec<(Spot, VersionId)>,
    unsure: Vec<Unsure>,
    // deleted files listed since under a name something else has here: each
    // goes by its version
    doomed: BTreeMap<VersionId, Pending>,
    // a batch was taken and not finished
    out: bool,
    pub guard: Guard,
    // files open for writing now: never committed half written
    held: HashMap<Spot, u32>,
    seq: u64,
}

fn parent_path(s: &Spot) -> &str {
    s.path.rsplit_once('/').map_or("", |(d, _)| d)
}

// the folders a place is in, the outermost first
fn above(s: &Spot) -> impl Iterator<Item = Spot> + '_ {
    s.path.match_indices('/').map(|(i, _)| Spot { root: s.root.clone(), path: s.path[..i].into() })
}

fn stored<'t>(tree: &'t Tree, s: &Spot) -> Option<&'t Node> {
    let id = |folder| match &s.root {
        Root::Own if s.path.is_empty() => Id::files(),
        Root::Own => Id::own(s.path.as_bytes(), folder),
        Root::Space(r) => Id::space(r, s.path.as_bytes(), folder),
    };
    tree.get(&id(false)).or_else(|| tree.get(&id(true)))
}

// the stored file at a place, or the stored folder: a name may be both for
// as long as one waits to go
fn stored_as<'t>(tree: &'t Tree, s: &Spot, kind: Kind) -> Option<&'t Node> {
    let folder = kind == Kind::Folder;
    tree.get(&match &s.root {
        Root::Own if s.path.is_empty() => Id::files(),
        Root::Own => Id::own(s.path.as_bytes(), folder),
        Root::Space(r) => Id::space(r, s.path.as_bytes(), folder),
    })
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
        self.overlay.is_empty() && self.restores.is_empty() && self.unsure.is_empty() && self.doomed.is_empty()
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
    // is stored, a place gone that storage never had or that another
    // device wrote since (its new version shows; it is never deleted unseen)
    fn drop_settled(&mut self, tree: &Tree) {
        let there = self.doomed_now(tree);
        self.doomed.retain(|v, _| there.contains_key(v));
        let (files, folders) = self.claims(tree);
        let files: HashSet<Spot> = files.into_keys().cloned().collect();
        let folders: HashSet<Spot> = folders.into_keys().cloned().collect();
        let keep = |s: &Spot, e: &Pending| match &e.local {
            Local::File { stage: None, origin: Some((o, _)) } => o != s,
            Local::Folder { .. } => {
                let there = stored_as(tree, s, Kind::File);
                self.live_inside(s) && stored_as(tree, s, Kind::Folder).is_none() || folders.contains(s) || files.contains(s) || there.is_some_and(|n| n.version == e.over) || there.is_none() && stored_as(tree, s, Kind::Folder).is_none()
            }
            Local::Gone { .. } => stored_as(tree, s, Kind::Folder).is_some() || stored_as(tree, s, Kind::File).is_some_and(|n| n.version == e.over || files.contains(s)),
            _ => true,
        };
        let done: Vec<Spot> = self.overlay.iter().filter(|(s, e)| !keep(s, e)).map(|(s, _)| s.clone()).collect();
        for s in &done {
            self.overlay.remove(s);
        }
    }

    // The version a change is on may be listed under another name now: a
    // conflict copy gets the plain name as the file beside it leaves, and a
    // file becomes the copy as another device's save of its name arrives.
    // What is staged on it follows it
    fn follow_names(&mut self, tree: &Tree) {
        let lost = |s: &Spot, v: Option<VersionId>| s.root == Root::Own && v.is_some() && stored_as(tree, s, Kind::File).and_then(|n| n.version) != v;
        let mut want: BTreeSet<(VersionId, Spot)> = self.overlay.iter().filter(|(s, e)| matches!(e.local, Local::Gone { .. }) && lost(s, e.over)).filter_map(|(s, e)| Some((e.over?, s.clone()))).collect();
        for e in self.overlay.values() {
            if let Local::File { origin: Some((o, Some(v))), .. } = &e.local {
                if lost(o, Some(*v)) {
                    want.insert((*v, o.clone()));
                }
            }
        }
        if want.is_empty() {
            return;
        }
        let versions: BTreeSet<VersionId> = want.iter().map(|x| x.0).collect();
        let now: BTreeMap<VersionId, Spot> = tree.nodes().filter(|n| matches!(n.home, Home::Own(_))).filter_map(|n| Some((n.version.filter(|v| versions.contains(v))?, spot_of(n)?))).collect();
        for (v, was) in want {
            let Some(to) = now.get(&v) else { continue };
            // new bytes on the file itself stay: they are saved on the version
            let moved: Vec<Spot> = self.overlay.carriers(&was).into_iter().filter(|s| *s != was).filter(|s| matches!(self.overlay.get(s).map(|e| &e.local), Some(Local::File { origin: Some((_, x)), .. }) if *x == Some(v))).collect();
            let Some(e) = self.overlay.get(&was).filter(|e| e.over == Some(v)).cloned() else {
                for s in &moved {
                    self.overlay.carries(s, Some((to.clone(), Some(v))));
                }
                continue;
            };
            let gone = matches!(e.local, Local::Gone { .. });
            if moved.is_empty() && !gone {
                continue;
            }
            // something new is there already: it lands once this has left
            let taken = self.overlay.contains_key(to);
            if taken && moved.is_empty() {
                self.overlay.remove(&was);
                self.doomed.insert(v, e);
                continue;
            }
            // it leaves the name it is listed under now; the old name is
            // another file's, that nothing here replaces
            for s in &moved {
                self.overlay.carries(s, Some((to.clone(), Some(v))));
            }
            self.now_here(&was, None);
            if gone {
                self.overlay.remove(&was);
            }
            if !taken {
                self.overlay.insert(to.clone(), Pending { local: Local::Gone { folder: false }, ..e });
            } else if let Some(x) = self.overlay.get_mut(to).filter(|x| x.over.is_none()) {
                // what is there takes its place should it be deleted where it went
                x.over = Some(v);
            }
        }
    }

    // where each doomed version is listed now, if it still is
    fn doomed_now(&self, tree: &Tree) -> BTreeMap<VersionId, Spot> {
        if self.doomed.is_empty() {
            return BTreeMap::new();
        }
        tree.nodes().filter(|n| matches!(n.home, Home::Own(_))).filter_map(|n| Some((n.version.filter(|v| self.doomed.contains_key(v))?, spot_of(n)?))).collect()
    }

    // A file moved here with nothing written in it, that another device
    // saved since: its new version moves, and shows from now on
    fn take_newer(&mut self, tree: &Tree) {
        let newer: Vec<(Spot, Spot, Option<VersionId>, VersionId)> = self
            .overlay
            .iter()
            .filter_map(|(p, e)| match &e.local {
                Local::File { stage: None, origin: Some((o, v)) } if o != p => {
                    let now = stored_as(tree, o, Kind::File)?.version?;
                    (*v != Some(now)).then(|| (p.clone(), o.clone(), *v, now))
                }
                _ => None,
            })
            .collect();
        for (p, o, was, now) in newer {
            self.overlay.carries(&p, Some((o.clone(), Some(now))));
            if let Some(e) = self.overlay.get_mut(&o).filter(|e| e.over == was) {
                e.over = Some(now);
            }
        }
    }

    // Each stored file and folder that was renamed within its root, and
    // where to: it left its place, and one staged elsewhere carries it. New
    // bytes made on a version another device replaced since are no rename:
    // they are a file of their own, and that version stays where it is
    fn claims(&self, tree: &Tree) -> (HashMap<&Spot, &Spot>, HashMap<&Spot, &Spot>) {
        let vacated = |o: &Spot| match self.overlay.get(o).map(|p| &p.local) {
            Some(Local::Gone { .. }) => true,
            Some(Local::File { origin, .. }) => origin.as_ref().map(|x| &x.0) != Some(o),
            Some(Local::Folder { origin }) => origin.as_ref() != Some(o),
            None => false,
        };
        let mut files: HashMap<&Spot, &Spot> = HashMap::new();
        let mut folders: HashMap<&Spot, &Spot> = HashMap::new();
        for (p, e) in self.overlay.iter() {
            if litter(p.name(), false) || e.refused.is_some() {
                continue;
            }
            match &e.local {
                Local::File { stage, origin: Some((o, v)) }
                    if o != p && o.root == p.root && vacated(o) && stored_as(tree, o, Kind::File).is_some_and(|n| stage.is_none() || n.version == *v) =>
                {
                    files.entry(o).or_insert(p);
                }
                // until everything in it has moved
                Local::Folder { origin: Some(o) }
                    if o != p && o.root == p.root && vacated(o) && (stored_as(tree, p, Kind::Folder).is_none() || self.overlay.carried_inside(o)) =>
                {
                    folders.entry(o).or_insert(p);
                }
                _ => {}
            }
        }
        (files, folders)
    }

    // the staged entries inside a folder
    fn staged_inside<'a>(&'a self, dir: &'a Spot) -> impl Iterator<Item = (&'a Spot, &'a Pending)> + 'a {
        let from = Spot { root: dir.root.clone(), path: format!("{}/", dir.path) };
        self.overlay.range((Bound::Included(from), Bound::Unbounded)).take_while(move |(k, _)| k.inside(dir))
    }

    fn live_inside(&self, dir: &Spot) -> bool {
        self.staged_inside(dir).any(|(_, e)| !matches!(e.local, Local::Gone { .. }))
    }

    // whether a folder of this name shows something in it, stored or staged
    fn shows_inside(&self, tree: &Tree, s: &Spot) -> bool {
        let shown = |n: &Node| spot_of(n).is_some_and(|f| !self.overlay.contains_key(&f));
        self.live_inside(s) || stored_as(tree, s, Kind::Folder).is_some_and(|n| tree.files_in(&n.id).into_iter().any(shown))
    }

    // A file and a folder with something in it may have one name for as
    // long as two devices made them so. Moved with the folder they are in,
    // each keeps its own place: the file one beside
    fn both(&self, tree: &Tree, s: &Spot) -> bool {
        !self.overlay.contains_key(s) && stored_as(tree, s, Kind::File).is_some() && self.shows_inside(tree, s)
    }

    // what is at a place once its file is gone: the folder of its name, if
    // there is one with something in it
    fn after_file(&self, tree: &Tree, s: &Spot) -> Local {
        if self.shows_inside(tree, s) {
            Local::Folder { origin: None }
        } else {
            Local::Gone { folder: false }
        }
    }

    /// The library changes recorded, for the worker to make
    pub fn take_photos(&mut self) -> Vec<photos::Change> {
        std::mem::take(&mut self.photos)
    }

    fn current(&self, tree: &Tree, s: &Spot) -> Option<Local> {
        if let Some(p) = self.overlay.get(s) {
            return Some(p.local.clone());
        }
        let Some(n) = stored(tree, s) else {
            // a folder with nothing stored in it any more, only staged
            return self.live_inside(s).then_some(Local::Folder { origin: None });
        };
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

    fn put(&mut self, tree: &Tree, s: Spot, local: Local, by: &str, now: u64) {
        self.seq += 1;
        let over = match self.overlay.get(&s) {
            Some(e) => e.over,
            // in a folder gone here, another device's file is not seen
            None if above(&s).any(|a| matches!(self.overlay.get(&a), Some(Pending { local: Local::Gone { .. }, .. }))) => None,
            // nor is one that was moved from here under another name
            None => stored_as(tree, &s, Kind::File).and_then(|n| n.version).filter(|v| s.root != Root::Own || !self.overlay.carried_from(&s, *v)),
        };
        // back on the name it left, that something else has taken since: new there
        let local = match local {
            Local::File { stage: Some(id), origin: Some((o, v)) } if o == s && v != over => Local::File { stage: Some(id), origin: None },
            l => l,
        };
        self.overlay.insert(s, Pending { local, at: now, by: by.to_string(), refused: None, seq: self.seq, del: None, over, writing: None });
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
        self.staged_files().into_iter().chain(self.closed_files()).map(|f| f.1).collect()
    }

    /// Each place with staged bytes, the bytes, and the version there they
    /// go on: all that is needed to save them there after a quit. None where
    /// the file there was moved: with the move forgotten it is still there,
    /// and is kept beside
    pub fn staged_files(&self) -> Vec<(Spot, StageId, Option<VersionId>)> {
        self.overlay.iter().filter_map(|(s, p)| self.bytes_at(s, p).map(|(id, base)| (s.clone(), id, base))).collect()
    }

    /// The same for the bytes that are complete: each place's last closed
    /// ones, which a file open for writing may have written over since
    pub fn closed_files(&self) -> Vec<(Spot, StageId, Option<VersionId>)> {
        self.overlay.iter().filter_map(|(s, p)| self.closed(s, p).map(|(id, base)| (s.clone(), id, base))).collect()
    }

    fn bytes_at(&self, s: &Spot, p: &Pending) -> Option<(StageId, Option<VersionId>)> {
        match &p.local {
            Local::File { stage: Some(id), origin: Some((o, v)) } if o == s => Some((*id, *v)),
            Local::File { stage: Some(id), .. } => Some((*id, p.over.filter(|_| self.overlay.carriers(s).is_empty()))),
            _ => None,
        }
    }

    fn writing(&mut self, s: &Spot, before: Option<Option<(StageId, Option<VersionId>)>>) {
        if let Some(e) = self.overlay.get_mut(s) {
            e.writing = before;
        }
    }

    fn closed(&self, s: &Spot, p: &Pending) -> Option<(StageId, Option<VersionId>)> {
        match p.writing {
            Some(before) => before,
            None => self.bytes_at(s, p),
        }
    }

    /// A file open for writing: never committed while it is. Taken before
    /// its new bytes are recorded
    pub fn hold(&mut self, s: &Spot) {
        *self.held.entry(s.clone()).or_default() += 1;
    }

    pub fn is_held(&self, s: &Spot) -> bool {
        self.held.contains_key(s)
    }

    /// Closed again: it commits once the folder is quiet from now
    pub fn unhold(&mut self, s: &Spot, now: u64) {
        if let Some(n) = self.held.get_mut(s) {
            *n -= 1;
            if *n == 0 {
                self.held.remove(s);
            }
        }
        let open = self.held.contains_key(s);
        if let Some(p) = self.overlay.get_mut(s) {
            p.at = p.at.max(now);
            if !open {
                p.writing = None;
            }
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

    // every place inside a folder, stored or staged, and the folders that
    // only what is staged in them keeps there
    fn inside(&self, tree: &Tree, dir: &Spot) -> Vec<Spot> {
        let mut out: Vec<Spot> = Vec::new();
        for (k, e) in self.staged_inside(dir) {
            out.push(k.clone());
            if !matches!(e.local, Local::Gone { .. }) {
                out.extend(above(k).filter(|a| a.inside(dir)));
            }
        }
        if let Some(n) = stored_as(tree, dir, Kind::Folder) {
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
                // in a file open for writing they are not saved until it closes
                let before = self.held.contains_key(&s).then(|| self.overlay.get(&s).and_then(|e| self.closed(&s, e)));
                self.put(tree, s.clone(), Local::File { stage: Some(stage), origin }, program, now);
                self.writing(&s, before);
                Ok(out)
            }
            Event::Wrote { at: Target::Photo(entry), stage } => self.photos_change(Action::Rewrite { entry, stage }),
            Event::Wrote { at: Target::NewPhoto(name), stage } => self.photos_change(Action::DropIn { name, stage }),
            Event::Made { at: Target::Store(s) } => {
                may_write(tree, &s)?;
                if !matches!(self.current(tree, &s), Some(Local::Folder { .. })) {
                    self.put(tree, s, Local::Folder { origin: None }, program, now);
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
        if let Some(Local::File { origin: Some((o, had)), .. }) = self.overlay.get(&s).map(|e| e.local.clone()) {
            let here = o == s;
            // a file moved here too: saved by another device since it was
            // opened, that version stays where it was and this one is new
            if here || self.overlay.get(&o).is_some_and(|e| e.over == had) {
                self.now_here(&o, base);
            }
            // opened with no file there: a new one, whatever is there now
            self.overlay.carries(&s, base.map(|b| (o, Some(b))));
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
        let cur = self.current(tree, &a).filter(|l| !matches!(l, Local::Gone { .. })).ok_or(Refused::NotFound)?;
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
                // the deepest first, each while the folder it is in is there
                let inside: Vec<(Spot, Local)> = self.inside(tree, &a).into_iter().rev().filter_map(|c| Some((c.clone(), self.current(tree, &c)?))).collect();
                let both: HashSet<Spot> = inside.iter().map(|x| &x.0).filter(|c| self.both(tree, c)).cloned().collect();
                for (c, local) in inside {
                    if matches!(local, Local::Gone { .. }) {
                        continue;
                    }
                    let folder = matches!(local, Local::Folder { .. });
                    let before = self.overlay.get(&c).and_then(|e| e.writing);
                    if both.contains(&c) {
                        let to = self.beside(tree, &c.moved(&a, &b), " (conflict");
                        self.put(tree, to.clone(), local, program, now);
                        self.writing(&to, before);
                        self.put(tree, c.moved(&a, &b), Local::Folder { origin: Some(c.clone()) }, program, now);
                        if !copy_only {
                            self.put(tree, c, Local::Gone { folder: false }, program, now);
                        }
                        continue;
                    }
                    self.put(tree, c.moved(&a, &b), local, program, now);
                    self.writing(&c.moved(&a, &b), before);
                    if !copy_only {
                        self.put(tree, c, Local::Gone { folder }, program, now);
                    }
                }
                self.put(tree, b, Local::Folder { origin }, program, now);
                if !copy_only {
                    self.put(tree, a, Local::Gone { folder: true }, program, now);
                }
            }
            file => {
                // bytes being written go on being so where the file goes
                let before = self.overlay.get(&a).and_then(|e| e.writing);
                self.put(tree, b.clone(), file, program, now);
                self.writing(&b, before);
                if !copy_only {
                    let left = self.after_file(tree, &a);
                    self.put(tree, a, left, program, now);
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
            for c in self.inside(tree, &s).into_iter().rev() {
                match self.current(tree, &c) {
                    Some(Local::Gone { .. }) | None => {}
                    Some(l) => gone.push((c, matches!(l, Local::Folder { .. }))),
                }
            }
        }
        let left = if matches!(cur, Local::Folder { .. }) { Local::Gone { folder: true } } else { self.after_file(tree, &s) };
        gone.push((s.clone(), matches!(cur, Local::Folder { .. })));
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
            let local = if c == s { left.clone() } else { Local::Gone { folder } };
            self.put(tree, c.clone(), local, program, now);
            if let Some(e) = self.overlay.get_mut(&c) {
                e.del = del;
            }
        }
        Ok(Outcome::Staged)
    }

    /// The storage calls the staged changes come to, in the order they are
    /// made, with the entries each settles. Only what has settled: the
    /// folder quiet for `SETTLE` (or a change waiting `MOST_WAIT`), and a
    /// deletion `SETTLE_DELETE`; and nothing before what it goes after,
    /// settled or not: what lands on a name goes after what leaves it or
    /// still reads it, and a file leaves storage only once its bytes are
    /// where they were moved to
    pub fn plan(&self, tree: &Tree, now: u64) -> Vec<Planned> {
        // folders renamed file by file, not as one: each other's names in a circle
        let mut apart: HashSet<Spot> = HashSet::new();
        let (wants, order, circles) = loop {
            let wants = self.wants(tree, now, &apart);
            let after = afters(&wants);
            let (order, circles) = in_order(&wants, &after);
            let folders: Vec<Spot> = circles
                .iter()
                .flatten()
                .filter_map(|i| match &wants[*i].op {
                    Op::RenameFolder { from, .. } => Some(from.clone()),
                    _ => None,
                })
                .collect();
            if folders.is_empty() {
                let order: Vec<(usize, Vec<usize>)> = order.into_iter().map(|i| (i, after[i].clone())).collect();
                break (wants, order, circles);
            }
            apart.extend(folders);
        };
        let mut out: Vec<Planned> = self
            .restores
            .iter()
            .map(|(at, version)| Planned { op: Op::Restore { at: at.clone(), version: *version }, spots: vec![], by: String::new(), after: vec![], saved: None, on_itself: false, aside: false })
            .collect();
        let mut place: HashMap<usize, usize> = HashMap::new();
        for (i, after) in order {
            place.insert(i, out.len());
            let w = &wants[i];
            out.push(Planned { op: w.op.clone(), spots: w.spots.clone(), by: w.by.clone(), after: after.iter().map(|j| place[j]).collect(), saved: save_before(&wants, &after, i).map(|j| place[&j]), on_itself: w.on_itself, aside: false });
        }
        // names in a circle: one file aside first, the rest at the next step
        let mut moved: HashSet<Spot> = HashSet::new();
        for c in circles {
            if !c.iter().all(|i| wants[*i].ready) {
                continue;
            }
            let Some((from, base, by)) = c.iter().find_map(|i| match &wants[*i].op {
                Op::Rename { from, base, .. } | Op::Copy { from, base, .. } => Some((from, *base, &wants[*i].by)),
                _ => None,
            }) else {
                continue;
            };
            if moved.insert(from.clone()) {
                let to = self.beside(tree, from, " (moving");
                out.push(Planned { op: Op::Rename { from: from.clone(), to, over: None, base }, spots: vec![], by: by.clone(), after: vec![], saved: None, on_itself: false, aside: true });
            }
        }
        out
    }

    // a free name beside a file: "a (moving).txt", "a (moving 2).txt" and on
    fn beside(&self, tree: &Tree, s: &Spot, mark: &str) -> Spot {
        let dir = parent_path(s);
        let (stem, ext) = names::split_ext(s.name());
        let sep = if dir.is_empty() { "" } else { "/" };
        (1..)
            .map(|n| if n == 1 { format!("{dir}{sep}{stem}{mark}){ext}") } else { format!("{dir}{sep}{stem}{mark} {n}){ext}") })
            .map(|path| Spot { root: s.root.clone(), path })
            .find(|x| !self.overlay.contains_key(x) && stored(tree, x).is_none())
            .expect("names without end")
    }

    fn wants(&self, tree: &Tree, now: u64, apart: &HashSet<Spot>) -> Vec<Want> {
        let quiet = self
            .overlay
            .iter()
            .filter(|(s, p)| !matches!(p.local, Local::Gone { .. }) && !self.held.contains_key(*s))
            .all(|(_, p)| p.at + SETTLE <= now);
        let ready = |p: &Pending| quiet || p.at + MOST_WAIT <= now;
        let gone_ready = |p: &Pending| p.at + SETTLE_DELETE <= now;
        let (claims, folder_claims) = self.claims(tree);
        // stored files whose bytes only a change that stays on this device
        // carries (refused, or a name never uploaded): not deleted under it
        let mut kept: HashSet<&Spot> = HashSet::new();
        for (p, e) in self.overlay.iter() {
            if let Local::File { stage: None, origin: Some((o, _)) } = &e.local {
                if o != p && (litter(p.name(), false) || e.refused.is_some()) {
                    kept.insert(o);
                }
            }
        }
        // the version what lands at a place replaces: the one the person
        // saw there, none once that file is moved or kept
        let over = |p: &Spot, e: &Pending| if claims.contains_key(p) || kept.contains(p) { None } else { e.over };
        // the file the person saw there and deleted, or put something else for
        let file_goes = |p: &Spot, e: &Pending| !claims.contains_key(p) && !kept.contains(p) && stored_as(tree, p, Kind::File).is_some_and(|n| n.version == e.over);
        // a call on a stored file holds for the version listed now
        let now_at = |o: &Spot| stored_as(tree, o, Kind::File).and_then(|n| n.version);
        let mut out: Vec<Want> = Vec::new();
        for (p, e) in self.overlay.iter() {
            if litter(p.name(), false) || e.refused.is_some() {
                continue;
            }
            let mut want = |op: Op, spots: Vec<Spot>, ready: bool, origin: Option<&Spot>| {
                // a save that settles nothing is on the file a rename then moves here
                let first = (matches!(op, Op::Put { .. }) && spots.is_empty()).then(|| p.clone());
                let on_itself = first.is_some() || matches!((&op, &e.local), (Op::Put { .. }, Local::File { origin: Some((o, _)), .. }) if o == p);
                out.push(Want { op, spots, by: e.by.clone(), ready, origin: origin.cloned(), first, on_itself });
            };
            let settled = ready(e) && !self.held.contains_key(p);
            match &e.local {
                Local::File { stage, origin: Some((o, v)) } if o == p => {
                    if let Some(stage) = stage {
                        want(Op::Put { at: p.clone(), base: *v, stage: *stage }, vec![p.clone()], settled, None);
                    }
                }
                Local::File { stage, origin: Some((o, v)) } if claims.get(o) == Some(&p) => {
                    // the place it left settles with it, unless something
                    // new is there: that commits on its own, after it
                    let mut spots = vec![p.clone()];
                    if matches!(self.overlay.get(o).map(|x| &x.local), Some(Local::Gone { .. })) {
                        spots.push(o.clone());
                    }
                    let rename = Op::Rename { from: o.clone(), to: p.clone(), over: over(p, e), base: now_at(o) };
                    want(rename, spots, settled, None);
                    if let Some(stage) = stage {
                        let put = Op::Put { at: o.clone(), base: *v, stage: *stage };
                        want(put, vec![], settled, None);
                    }
                }
                Local::File { stage, origin: Some((o, _)) } => {
                    // half of a move into another root waits as its deletion does
                    let moving = self.overlay.get(o).is_some_and(|x| matches!(x.local, Local::Gone { .. }));
                    let settled = settled && (!moving || gone_ready(e));
                    let op = match stage {
                        Some(stage) => Op::Put { at: p.clone(), base: over(p, e), stage: *stage },
                        None => Op::Copy { from: o.clone(), to: p.clone(), over: over(p, e), base: now_at(o) },
                    };
                    want(op, vec![p.clone()], settled, Some(o));
                }
                Local::File { stage: Some(stage), origin: None } => {
                    want(Op::Put { at: p.clone(), base: over(p, e), stage: *stage }, vec![p.clone()], settled, None);
                }
                Local::File { stage: None, origin: None } => {}
                Local::Folder { .. } => {
                    // another device's file has the name: the folder shows by
                    // what is in it
                    let taken = stored_as(tree, p, Kind::File).is_some_and(|n| n.version != e.over) && !claims.contains_key(p);
                    if stored_as(tree, p, Kind::Folder).is_none() && !taken {
                        want(Op::MakeFolder { at: p.clone() }, vec![p.clone()], settled, None);
                    }
                }
                // whatever was stored there when it went, a file or a folder
                Local::Gone { .. } => {
                    if stored_as(tree, p, Kind::Folder).is_some() {
                        // a file of the name that goes or moves settles it instead
                        let spots = if file_goes(p, e) || claims.contains_key(p) || kept.contains(p) { vec![] } else { vec![p.clone()] };
                        want(Op::Delete { at: p.clone(), folder: true, base: None }, spots, gone_ready(e), None);
                    }
                    if file_goes(p, e) {
                        want(Op::Delete { at: p.clone(), folder: false, base: e.over }, vec![p.clone()], gone_ready(e), None);
                    }
                }
            }
            // a folder where a file was deleted, or a file where an empty
            // folder was: the one before goes too
            match &e.local {
                Local::Folder { .. } => {
                    if file_goes(p, e) {
                        want(Op::Delete { at: p.clone(), folder: false, base: e.over }, vec![], gone_ready(e), None);
                    }
                }
                Local::File { .. } => {
                    if !folder_claims.contains_key(p) && stored_as(tree, p, Kind::Folder).is_some_and(|n| tree.list(&n.id).is_empty()) {
                        want(Op::Delete { at: p.clone(), folder: true, base: None }, vec![], settled, None);
                    }
                }
                Local::Gone { .. } => {}
            }
        }
        for (v, n) in self.doomed_now(tree) {
            let e = &self.doomed[&v];
            out.push(Want { op: Op::Delete { at: n, folder: false, base: Some(v) }, spots: vec![], by: e.by.clone(), ready: gone_ready(e), origin: None, first: None, on_itself: false });
        }
        self.whole_folders(tree, folder_claims, apart, &mut out, &ready);
        out.sort_by(|a, b| {
            let deep = |w: &Want| if matches!(w.op, Op::Delete { folder: true, .. }) { usize::MAX - depth(&w.op) } else { depth(&w.op) };
            a.op.rank().cmp(&b.op.rank()).then_with(|| deep(a).cmp(&deep(b)))
        });
        out
    }

    // A stored folder renamed with everything in it is one call, the
    // outermost first so it takes the folders in it along. In the person's
    // own files only: a space's store commits file by file, so each file's
    // rename there is its own call
    fn whole_folders(&self, tree: &Tree, claims: HashMap<&Spot, &Spot>, apart: &HashSet<Spot>, out: &mut Vec<Want>, ready: &dyn Fn(&Pending) -> bool) {
        let mut claims: Vec<(&Spot, &Spot)> = claims.into_iter().filter(|(o, _)| o.root == Root::Own && !apart.contains(*o)).collect();
        claims.sort_by_key(|(o, _)| (o.path.matches('/').count(), (*o).clone()));
        let saved: HashSet<&Spot> = out.iter().filter(|w| w.first.is_some()).map(|w| w.op.at()).collect();
        // each file's rename as wanted, by where it leaves
        let renames: HashMap<&Spot, &Want> = out
            .iter()
            .filter_map(|w| match &w.op {
                Op::Rename { from, over: None, .. } if !saved.contains(from) => Some((from, w)),
                _ => None,
            })
            .collect();
        let mut whole: Vec<(&Spot, &Spot)> = Vec::new();
        for (o, p) in claims {
            if whole.iter().any(|(a, b)| o.inside(a) && *p == o.moved(a, b)) {
                continue;
            }
            let Some(folder) = stored_as(tree, o, Kind::Folder) else { continue };
            let all = tree.under(&folder.id).into_iter().all(|n| {
                let Some(f) = spot_of(n) else { return false };
                let to = f.moved(o, p);
                match n.kind {
                    Kind::File => renames.get(&f).is_some_and(|w| matches!(&w.op, Op::Rename { to: t, .. } if *t == to)),
                    Kind::Folder => matches!(self.overlay.get(&to), Some(Pending { local: Local::Folder { origin: Some(x) }, refused: None, .. }) if *x == f),
                }
            });
            if all {
                whole.push((o, p));
            }
        }
        // onto a name a stored folder has, only once that one leaves whole
        loop {
            let left: HashSet<&Spot> = whole.iter().map(|(o, _)| *o).collect();
            let n = whole.len();
            whole.retain(|(_, p)| stored_as(tree, p, Kind::Folder).is_none() || left.contains(*p));
            if whole.len() == n {
                break;
            }
        }
        let mut made: Vec<Want> = Vec::new();
        for (o, p) in &whole {
            let e = &self.overlay[*p];
            let mut spots = vec![(*p).clone()];
            let mut settled = ready(e);
            spots.extend(self.staged_inside(p).filter_map(|(k, x)| match &x.local {
                // moved with it: not one written here, or gone from it meanwhile
                Local::File { stage: None, origin: Some((f, _)) } if f.inside(o) && *k == f.moved(o, p) && stored_as(tree, f, Kind::File).is_some() => Some(k.clone()),
                Local::Folder { origin: Some(f) } if f.inside(o) && *k == f.moved(o, p) => Some(k.clone()),
                _ => None,
            }));
            settled &= spots.iter().all(|k| ready(&self.overlay[k]) && !self.held.contains_key(k));
            let gone = |e: &Pending| matches!(e.local, Local::Gone { .. });
            spots.extend(self.staged_inside(o).filter(|(_, x)| gone(x)).map(|(k, _)| k.clone()));
            match self.overlay.get(*o) {
                // a file of its name settles it instead
                Some(x) if gone(x) => spots.extend(stored_as(tree, o, Kind::File).is_none().then(|| (*o).clone())),
                // a folder there again, made once this one has left
                Some(x) if matches!(x.local, Local::Folder { .. }) && !whole.iter().any(|(_, q)| q == o) => {
                    made.push(Want { op: Op::MakeFolder { at: (*o).clone() }, spots: vec![(*o).clone()], by: x.by.clone(), ready: ready(x), origin: None, first: None, on_itself: false });
                }
                _ => {}
            }
            let holds = stored_as(tree, o, Kind::Folder).map(|n| tree.files_in(&n.id)).unwrap_or_default();
            let mut holds: Vec<Held> = holds.into_iter().filter_map(|n| Some(Held { path: spot_of(n)?.path, version: n.version })).collect();
            holds.sort();
            made.push(Want { op: Op::RenameFolder { from: (*o).clone(), to: (*p).clone(), holds }, spots, by: e.by.clone(), ready: settled, origin: None, first: None, on_itself: false });
        }
        let whole: Vec<(Spot, Spot)> = whole.into_iter().map(|(o, p)| (o.clone(), p.clone())).collect();
        out.retain(|w| {
            !whole.iter().any(|(o, p)| match &w.op {
                Op::Rename { from, .. } | Op::Delete { at: from, folder: false, .. } => from.inside(o),
                Op::Delete { at, .. } => at.inside(o) || at == o,
                Op::MakeFolder { at } => at == p || (at.inside(p) && matches!(&self.overlay[at].local, Local::Folder { origin: Some(f) } if f.inside(o) && *at == f.moved(o, p))),
                _ => false,
            })
        });
        out.extend(made);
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

    /// A new listing read: calls whose answers never came are told by it,
    /// and what is staged follows each file to the name it has now. Until
    /// then nothing more is taken after such a call
    pub fn listed(&mut self, tree: &Tree, now: u64) {
        self.answer_unsure(tree, now);
        // what a batch still out may make is not judged by a listing without it
        if !self.out {
            self.settle_on(tree);
        }
    }

    fn settle_on(&mut self, tree: &Tree) {
        self.follow_names(tree);
        self.drop_settled(tree);
        self.take_newer(tree);
    }

    /// The settled changes' calls taken to make, so the platform layer can
    /// make them (`Batch::run`) holding nothing of its own, and settle them
    /// after (`finish`). Changes recorded meanwhile are kept: a commit
    /// settles only what it read.
    pub fn take(&mut self, tree: &Tree, now: u64) -> Batch {
        self.settle_on(tree);
        let mut batch = Batch::default();
        if !self.unsure.is_empty() {
            return batch;
        }
        // each planned call's place in the batch, none for one left out:
        // what goes after it is left out too
        let mut place: Vec<Option<usize>> = Vec::new();
        for mut p in self.plan(tree, now) {
            place.push(None);
            let Some(after) = p.after.iter().map(|j| place[*j]).collect::<Option<Vec<usize>>>() else { continue };
            p.after = after;
            p.saved = p.saved.and_then(|j| place[j]);
            // a held program's deletions wait, however they were staged, and
            // so do its copies into another root (each half of a move)
            let deletion = match &p.op {
                Op::Delete { at, .. } => Some(at),
                Op::Copy { from, .. } => Some(from),
                // new bytes for one moved out of another root
                Op::Put { at, .. } => match self.overlay.get(at).map(|e| &e.local) {
                    Some(Local::File { origin: Some((o, _)), .. }) if o.root != at.root => Some(o),
                    _ => None,
                },
                Op::Rename { from, .. } if p.aside => Some(from),
                _ => None,
            };
            if let Some(at) = deletion {
                let doomed = match &p.op {
                    Op::Delete { base: Some(v), .. } => self.doomed.get(v),
                    _ => None,
                };
                let held = match doomed.or_else(|| self.overlay.get(at)).and_then(|e| e.del) {
                    Some(id) => self.guard.holds(&p.by, id),
                    None => self.guard.holding(&p.by),
                };
                if held {
                    continue;
                }
            }
            if !writable(tree, p.op.root()) {
                let who = if p.spots.is_empty() { self.overlay.carriers(p.op.at()) } else { p.spots };
                self.refuse(who, &Refused::ReadOnly.to_string(), &mut batch.refused);
                continue;
            }
            let seqs = p.spots.iter().filter_map(|s| Some((s.clone(), self.overlay.get(s)?.seq))).collect();
            *place.last_mut().expect("just pushed") = Some(batch.todo.len());
            batch.todo.push(Todo { call: p, seqs, done: None, settled: false });
        }
        self.out = !batch.is_empty();
        batch
    }

    /// The rest of a batch settled, and what it came to
    pub fn finish(&mut self, mut batch: Batch, now: u64) -> Report {
        self.settle(&mut batch, now);
        self.out = false;
        let mut report = Report { refused: batch.refused, ..Default::default() };
        for t in batch.todo {
            match t.done {
                Some(Ok(_)) => report.committed.push(t.call.op),
                Some(Err(StoreError::Later(e) | StoreError::Unsure(e, _))) => report.later = Some(e),
                _ => {}
            }
        }
        report.questions = self.guard.questions(now);
        report
    }

    /// The answers a batch has so far applied, each once: what committed
    /// leaves the stage (unless changed again meanwhile), what the edge
    /// refused stays here marked, what changed in storage is planned again
    /// on the next listing. A change recorded since follows its file to
    /// where the calls put it, on the version they made, so it is never a
    /// conflict with itself
    pub fn settle(&mut self, batch: &mut Batch, now: u64) {
        for i in 0..batch.todo.len().min(batch.at + 1) {
            if batch.todo[i].settled || batch.todo[i].done.is_none() {
                continue;
            }
            let op = batch.op_now(&batch.todo[i]);
            batch.todo[i].settled = true;
            if let Some(Err(StoreError::Unsure(_, made))) = &batch.todo[i].done {
                let made = made.clone();
                let t = &mut batch.todo[i];
                let call = std::mem::replace(&mut t.call, Planned::none());
                self.unsure.push(Unsure { op: op.clone(), made, todo: Todo { call, seqs: std::mem::take(&mut t.seqs), done: None, settled: true } });
                continue;
            }
            let t = &batch.todo[i];
            match t.done.as_ref().expect("answered") {
                Ok(made) => self.landed(t, &op, made, now),
                Err(StoreError::Later(_) | StoreError::Changed(_) | StoreError::Unsure(..)) => {}
                Err(StoreError::Refused(e)) => {
                    // one saved before its rename, or moved aside: the
                    // changes that carry it are refused
                    let mut who: Vec<Spot> = t.call.spots.iter().filter(|s| self.same(t, s)).cloned().collect();
                    match &op {
                        Op::Rename { from, .. } if t.call.aside => who.extend(self.overlay.carriers(from)),
                        Op::Put { at, .. } if t.call.spots.is_empty() => who.extend(self.overlay.carriers(at)),
                        _ => {}
                    }
                    self.refuse(who, e, &mut batch.refused);
                }
                Err(StoreError::Missing(_)) => self.missing(t, &op),
            }
        }
    }

    // kept on this device and marked, until the person changes it again
    fn refuse(&mut self, who: Vec<Spot>, why: &str, told: &mut Vec<(Spot, String)>) {
        for s in who {
            if let Some(e) = self.overlay.get_mut(&s) {
                e.refused = Some(why.to_string());
            }
            told.push((s, why.to_string()));
        }
    }

    // calls whose answers never came, told by the listing read since: one
    // that landed is settled as if answered, one that did not is planned again
    fn answer_unsure(&mut self, tree: &Tree, now: u64) {
        let at = |s: &Spot| stored_as(tree, s, Kind::File).and_then(|n| n.version);
        for u in std::mem::take(&mut self.unsure) {
            let landed = match &u.op {
                Op::Rename { from, base, .. } if at(from).is_some() && (base.is_none() || at(from) == *base) => false,
                Op::Put { at: to, .. } | Op::Rename { to, .. } | Op::Copy { to, .. } | Op::Restore { at: to, .. } => u.made.version.is_some() && at(to) == u.made.version,
                Op::RenameFolder { from, .. } => match u.made.moved.first() {
                    Some(m) => at(&m.to) == Some(m.now),
                    None => stored_as(tree, from, Kind::Folder).is_none(),
                },
                Op::Delete { at: s, folder: false, base } => at(s).is_none() || base.is_some() && at(s) != *base,
                // these show for themselves
                Op::MakeFolder { .. } | Op::Delete { folder: true, .. } => false,
            };
            if landed {
                self.landed(&u.todo, &u.op, &u.made, now);
            }
        }
    }

    // whether an entry is as it was taken: a change recorded since stays
    fn same(&self, t: &Todo, s: &Spot) -> bool {
        self.overlay.get(s).is_some_and(|e| t.seqs.iter().any(|(x, q)| x == s && *q == e.seq))
    }

    fn landed(&mut self, t: &Todo, op: &Op, made: &Made, now: u64) {
        match (op, made.version) {
            (Op::Put { at, base, stage }, Some(v)) => {
                // saved on the file it renames next: those bytes are stored
                for s in self.overlay.carriers(at) {
                    if let Some(Pending { local: Local::File { stage: x, .. }, .. }) = self.overlay.get_mut(&s) {
                        if s != *at && *x == Some(*stage) {
                            *x = None;
                        }
                    }
                }
                if t.call.on_itself {
                    self.follow(at, *base, at, v);
                }
                self.now_here(at, Some(v));
            }
            (Op::Rename { from, to, base, .. }, Some(v)) => {
                self.follow(from, *base, to, v);
                self.now_here(from, None);
                if t.call.aside {
                    let carried = self.overlay.carriers(to).first().and_then(|c| self.overlay.get(c));
                    let (at, by) = carried.map_or((now, t.call.by.clone()), |e| (e.at, e.by.clone()));
                    self.seq += 1;
                    self.overlay.insert(to.clone(), Pending { local: Local::Gone { folder: false }, at, by, refused: None, seq: self.seq, del: None, over: Some(v), writing: None });
                } else {
                    self.now_here(to, Some(v));
                }
            }
            (Op::RenameFolder { .. }, _) => {
                for m in &made.moved {
                    self.follow(&m.from, Some(m.was), &m.to, m.now);
                    self.now_here(&m.from, None);
                    self.now_here(&m.to, Some(m.now));
                }
            }
            (Op::Copy { from, to, base, .. }, Some(v)) => {
                if !self.same(t, to) {
                    self.follow(from, *base, to, v);
                }
                self.now_here(to, Some(v));
            }
            (Op::Delete { at, folder: false, base }, _) => {
                if let Some(v) = base {
                    if self.doomed.remove(v).is_some() {
                        self.guard.committed(&t.call.by, at.clone(), *v, now);
                        return;
                    }
                    self.guard.committed(&t.call.by, at.clone(), *v, now);
                }
                self.now_here(at, None);
            }
            (Op::Restore { at, version }, _) => {
                if let Some(i) = self.restores.iter().position(|(a, v)| a == at && v == version) {
                    self.restores.remove(i);
                }
            }
            _ => {}
        }
        for s in &t.call.spots {
            if self.same(t, s) {
                self.overlay.remove(s);
            }
        }
    }

    // storage has nothing there any more
    fn missing(&mut self, t: &Todo, op: &Op) {
        match op {
            // deleted or moved by another device: what only carries its
            // bytes goes with it, new bytes stay
            Op::Rename { from, .. } | Op::Copy { from, .. } => {
                for s in self.overlay.carriers(from) {
                    match self.overlay.get(&s).map(|e| &e.local) {
                        Some(Local::File { stage: Some(_), .. }) => self.overlay.carries(&s, None),
                        _ => self.overlay.remove(&s),
                    }
                }
                self.now_here(from, None);
            }
            // the staged bytes are gone: a rename still stands
            Op::Put { at, stage, .. } if t.call.spots.is_empty() => {
                for s in self.overlay.carriers(at) {
                    if let Some(Pending { local: Local::File { stage: x, .. }, .. }) = self.overlay.get_mut(&s) {
                        if *x == Some(*stage) {
                            *x = None;
                        }
                    }
                }
            }
            Op::Restore { at, version } => self.restores.retain(|(a, v)| !(a == at && v == version)),
            _ => {}
        }
        for s in &t.call.spots {
            // an entry left with new bytes by the above stays
            let bytes = matches!(op, Op::Rename { .. }) && matches!(self.overlay.get(s).map(|e| &e.local), Some(Local::File { stage: Some(_), .. }));
            if self.same(t, s) && !bytes {
                self.overlay.remove(s);
            }
        }
    }

    // what carries the stored file `from` carries it at `to` now: on version
    // `now` if it was on `was`, else still on the older one it has
    fn follow(&mut self, from: &Spot, was: Option<VersionId>, to: &Spot, now: VersionId) {
        for s in self.overlay.carriers(from) {
            let v = match self.overlay.get(&s).map(|e| &e.local) {
                // only its place is carried: whatever version was moved
                Some(Local::File { stage: None, .. }) => Some(now),
                Some(Local::File { origin: Some((_, v)), .. }) if *v == was && was.is_some() => Some(now),
                Some(Local::File { origin: Some((_, v)), .. }) => *v,
                _ => continue,
            };
            self.overlay.carries(&s, Some((to.clone(), v)));
        }
    }

    // what storage holds at a place after a call made here
    fn now_here(&mut self, s: &Spot, v: Option<VersionId>) {
        if let Some(e) = self.overlay.get_mut(s) {
            e.over = v;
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
        self.doomed.retain(|_, p| !(p.by == program && p.del.is_none_or(|d| d <= upto)));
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
    op.at().path.matches('/').count()
}

// What each call goes after: what lands on a name after what leaves it,
// reads it or takes a folder above it away; a folder's rename also after
// what leaves from inside the name it takes; a folder made after the file
// of its name is deleted; a deletion after the changes that carry the
// file's bytes elsewhere, a folder's after what leaves from inside it
fn afters(wants: &[Want]) -> Vec<Vec<usize>> {
    let mut leaves: BTreeMap<&Spot, Vec<usize>> = BTreeMap::new();
    let mut folders: HashMap<&Spot, usize> = HashMap::new();
    let mut files_gone: HashMap<&Spot, usize> = HashMap::new();
    let mut carried: BTreeMap<&Spot, Vec<usize>> = BTreeMap::new();
    let mut first: HashMap<&Spot, usize> = HashMap::new();
    for (i, w) in wants.iter().enumerate() {
        match &w.op {
            Op::Rename { from, .. } | Op::Copy { from, .. } => leaves.entry(from).or_default().push(i),
            Op::RenameFolder { from, .. } => {
                leaves.entry(from).or_default().push(i);
                folders.insert(from, i);
            }
            Op::Delete { at, folder: false, .. } => {
                files_gone.insert(at, i);
            }
            _ => {}
        }
        if let Some(p) = &w.first {
            first.insert(p, i);
        }
        if let Some(o) = &w.origin {
            carried.entry(o).or_default().push(i);
        }
    }
    fn inside(of: &BTreeMap<&Spot, Vec<usize>>, dir: &Spot) -> Vec<usize> {
        let from = Spot { root: dir.root.clone(), path: format!("{}/", dir.path) };
        of.range::<Spot, _>((Bound::Included(&from), Bound::Unbounded)).take_while(|(k, _)| k.inside(dir)).flat_map(|(_, v)| v.iter().copied()).collect()
    }
    wants
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let mut out: Vec<usize> = Vec::new();
            if let Op::Rename { to, .. } = &w.op {
                out.extend(first.get(to));
            }
            let lands = match &w.op {
                // on the file itself, before it leaves
                Op::Put { .. } if w.first.is_some() => None,
                Op::Rename { to, .. } | Op::RenameFolder { to, .. } | Op::Copy { to, .. } => Some(to),
                Op::Put { at, .. } | Op::MakeFolder { at } => Some(at),
                Op::Delete { at, folder: false, .. } => {
                    out.extend(carried.get(at).into_iter().flatten());
                    None
                }
                Op::Delete { at, .. } => {
                    out.extend(inside(&leaves, at));
                    out.extend(inside(&carried, at));
                    None
                }
                _ => None,
            };
            if let Some(t) = lands {
                out.extend(leaves.get(t).into_iter().flatten());
                out.extend(above(t).filter_map(|a| folders.get(&a)));
                if matches!(w.op, Op::MakeFolder { .. } | Op::RenameFolder { .. }) {
                    out.extend(files_gone.get(t));
                }
                if matches!(w.op, Op::RenameFolder { .. }) {
                    out.extend(inside(&leaves, t));
                }
            }
            out.retain(|j| *j != i);
            out.sort_unstable();
            out.dedup();
            out
        })
        .collect()
}

// the save a rename goes on from, among what it goes after
fn save_before(wants: &[Want], after: &[usize], i: usize) -> Option<usize> {
    let Op::Rename { to, .. } = &wants[i].op else { return None };
    after.iter().copied().find(|j| wants[*j].first.as_ref() == Some(to))
}

// The calls that can go now, each after those it goes after, else in the
// order given; and every circle found, none of whose calls can go
fn in_order(wants: &[Want], after: &[Vec<usize>]) -> (Vec<usize>, Vec<Vec<usize>>) {
    #[derive(Clone, Copy, PartialEq)]
    enum At {
        New,
        Open,
        Goes,
        Waits,
    }
    let mut at = vec![At::New; wants.len()];
    let (mut order, mut circles) = (Vec::new(), Vec::new());
    for i in 0..wants.len() {
        if at[i] != At::New {
            continue;
        }
        at[i] = At::Open;
        // the call, the next of those before it to look at, whether one waits
        let mut path: Vec<(usize, usize, bool)> = vec![(i, 0, !wants[i].ready)];
        while let Some((n, k, waits)) = path.last_mut() {
            let Some(d) = after[*n].get(*k).copied() else {
                let (n, waits) = (*n, *waits);
                at[n] = if waits { At::Waits } else { At::Goes };
                if !waits {
                    order.push(n);
                }
                path.pop();
                if let (true, Some(up)) = (waits, path.last_mut()) {
                    up.2 = true;
                }
                continue;
            };
            *k += 1;
            match at[d] {
                At::Goes => {}
                At::Waits => *waits = true,
                At::New => {
                    at[d] = At::Open;
                    path.push((d, 0, !wants[d].ready));
                }
                At::Open => {
                    *waits = true;
                    let from = path.iter().position(|x| x.0 == d).unwrap_or(0);
                    circles.push(path[from..].iter().map(|x| x.0).collect());
                }
            }
        }
    }
    (order, circles)
}
