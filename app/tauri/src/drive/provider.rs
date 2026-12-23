//! The drive as Android's DocumentsProvider sees it (files-drive.md, every
//! Android row): documents named by ids of their own that follow a file
//! through renames and moves and are never used again once it is gone
//! (`Docs`), never by a path or an inode; rows from the drive's own answers (fs.rs),
//! with no write, delete, rename or create flags below Write; reads and
//! writes by handle, for the proxy file descriptors DriveProvider.kt
//! opens. Nothing here is Android's own, so it is tested on any system;
//! android.rs carries it over JNI.
// called through JNI on Android, by the tests elsewhere
#![cfg_attr(not(target_os = "android"), allow(dead_code))]
use super::fs::{Entry, Fs, Key, Notice};
use super::posix::Errno;
use commonty_drive::store::{Root, Spot};
use commonty_drive::tree::{Id, Kind};
use commonty_drive::VersionId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;

/// Its one root's document
pub(crate) const ROOT: &str = "root";
/// What the root says while the drive holds nothing (the app's process
/// ended): it lists nothing until the unlock
pub(crate) const UNLOCK: &str = "Unlock Commonty";

const O_TRUNC: i32 = 0o1000;

/// Why a call was not answered, as the provider tells the system
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// nothing opens while locked: AuthenticationRequiredException with
    /// the unlock screen's intent
    Locked,
    /// not on this device and no box answers: FileNotFoundException, with
    /// the reason
    Offline(String),
    NotFound(String),
    /// a space at Read or Comment, or a folder that is fixed
    ReadOnly(String),
    Failed(String),
}

impl Refusal {
    pub fn kind(&self) -> &'static str {
        match self {
            Refusal::Locked => "locked",
            Refusal::Offline(_) => "offline",
            Refusal::NotFound(_) => "notFound",
            Refusal::ReadOnly(_) => "readOnly",
            Refusal::Failed(_) => "failed",
        }
    }
    pub fn why(&self) -> String {
        match self {
            Refusal::Locked => UNLOCK.to_string(),
            Refusal::Offline(n) => format!("{n} is not on this device, and no box can be reached"),
            Refusal::NotFound(n) => format!("{n}: no such document"),
            Refusal::ReadOnly(n) => format!("{n}: you can only view this"),
            Refusal::Failed(e) => e.clone(),
        }
    }
}

fn refusal(e: Errno, what: &str) -> Refusal {
    let what = what.to_string();
    if e == Errno::EACCES {
        Refusal::Locked
    } else if e == Errno::EROFS || e == Errno::EPERM {
        Refusal::ReadOnly(what)
    } else if e == Errno::ENOENT {
        Refusal::NotFound(what)
    } else if e == Errno::EEXIST {
        Refusal::Failed(format!("{what}: already there"))
    } else if e == Errno::ENOTEMPTY {
        Refusal::Failed(format!("{what}: not empty"))
    } else if e == Errno::EINVAL {
        Refusal::Failed(format!("{what}: not a name that can be used"))
    } else if e == Errno::ENOSPC {
        Refusal::Failed("no room on this device".into())
    } else {
        Refusal::Failed(format!("{what}: could not be read"))
    }
}

// what a node stands for, written out: "f:<path>", "s:<space>:<path>",
// "p:<entry>", "x:<node>"; only the fixed ones (the top, Files, Photos, a
// space's folder, a Photos entry, whose ids are never reused) serve as their
// document ids too
fn name_of(k: &Key) -> String {
    match k {
        Key::Root => ROOT.into(),
        Key::Photos => "photos".into(),
        Key::Store(Spot { root: Root::Own, path }) => format!("f:{path}"),
        Key::Store(Spot { root: Root::Space(r), path }) => format!("s:{}:{path}", hex::encode(r)),
        Key::Photo(e) => format!("p:{}", hex::encode(e)),
        Key::Odd(id) => format!("x:{}", id.0),
    }
}

fn key_named(id: &str) -> Option<Key> {
    if id == ROOT {
        return Some(Key::Root);
    }
    if id == "photos" {
        return Some(Key::Photos);
    }
    let (scheme, rest) = id.split_once(':')?;
    Some(match scheme {
        "f" => Key::Store(Spot::own(rest)),
        "s" => {
            let (r, path) = rest.split_once(':')?;
            Key::Store(Spot::space(&String::from_utf8(hex::decode(r).ok()?).ok()?, path))
        }
        "p" => Key::Photo(hex::decode(rest).ok()?.try_into().ok()?),
        "x" => Key::Odd(Id(rest.to_string())),
        _ => return None,
    })
}

fn fixed(k: &Key) -> bool {
    match k {
        Key::Root | Key::Photos | Key::Photo(_) => true,
        Key::Store(s) => s.path.is_empty(),
        Key::Odd(_) => false,
    }
}

/// Document ids that follow a file (files-drive.md, Threats: another app
/// calls the provider): random and never used again, carried by renames
/// and moves made through the provider, gone with the file. A grant an app
/// holds never passes to another file or folder that later takes the name:
/// each id is bound to what it stands for (`Bind`), and every lookup and
/// prune judges it by one rule (`verdict`) over one view of the drive
/// (`View`); whatever the rule does not name is refused. Kept sealed in the
/// drive's folder (android.rs); none is handed out until they are read in
/// (`ready`)
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Docs {
    // each document id and what it stands for, written out (`name_of`)
    ids: HashMap<String, String>,
    // what each id is bound to
    #[serde(default)]
    binds: HashMap<String, Bind>,
    // the versions this device's commits made (oldest first, at most
    // MOST_OURS): a folder bound while empty takes in only these
    #[serde(default)]
    ours: std::collections::VecDeque<(u64, u64)>,
    // ids a rename or move made here carried to a new name, until its
    // commit binds them to the version it made there
    #[serde(default)]
    carried: std::collections::BTreeSet<String>,
    #[serde(skip)]
    by: HashMap<String, String>,
    // a space file this device saved: the version its save went on, which
    // the listing still shows until the space is read again
    #[serde(skip)]
    before: HashMap<String, VersionId>,
    // ids refused since last told, for their grants to be revoked
    #[serde(skip)]
    pub revoked: Vec<String>,
    #[serde(skip)]
    pub ready: bool,
    // changed since last kept
    #[serde(skip)]
    pub dirty: bool,
}

/// What an id is bound to
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Bind {
    /// a saved file, by the version last seen: an own file goes on through
    /// its line of saves (a save or a rename goes on from the version before
    /// it; one made where another was deleted begins anew, one moved onto
    /// the name brings its own line); a space's file is its version (shared
    /// content keeps no line), carried by this device's own commits
    File((u64, u64)),
    /// a file made through the provider and not saved yet: it binds only to
    /// this device's commit of it, never to a file a sync brings to the name
    Pending,
    /// a folder, by some of the saved files under it when last seen (at most
    /// WITNESSES): storage keeps nothing of a folder of its own, so a folder
    /// is the same folder while one of them, or a later save of it, is still
    /// under it. Bound while empty, it takes in only what this device saved
    Folder(Vec<(u64, u64)>),
}

const WITNESSES: usize = 64;
const MOST_OURS: usize = 4096;

/// One view of the drive, the same for the whole of one id's check: the
/// listing (tree and lineage) and this device's staged changes over it,
/// read together (`FsView` holds both while it lives)
pub(crate) trait View {
    /// what is at a key: a folder or not, and its version; None for nothing
    fn at(&self, k: &Key) -> Option<(bool, Option<VersionId>)>;
    /// whether `from` was saved on top of `to` through saves and renames
    /// alone, in `k`'s storage (never in a space's, which keeps no line)
    fn descends(&self, k: &Key, from: VersionId, to: VersionId) -> bool;
    /// the saved versions of every file under a folder, as listed now with
    /// the staged changes (a file staged under it counts by the version it
    /// came from; a new one, not saved anywhere, by none)
    fn members(&self, k: &Key) -> Vec<VersionId>;
}

// an id's check against the view
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    // what it is bound to, and the binding as it is to be kept now
    Same(Bind),
    // nothing there now: refused, not revoked (a prune after the sync decides)
    Unsure,
    // something else at the name, or a case the rule does not name: refused
    // and revoked
    Other,
}

/// The rule, every case of it; any other answers Other.
/// - Nothing at the key: Unsure, or Other once `settled` (a prune).
/// - Pending, a file: Same while it is unsaved; saved, it is a file that came
///   to the name (this device's commit rebinds before the listing shows it).
/// - File(b), a file: Same at b; at the version this device's save went on
///   (`before`, until the space is read again); at a later save of b in
///   own storage (bound on to it). An unsaved file at its name (made here
///   after it went) and any other version are another file.
/// - Folder(w), a folder: with w empty, Same while every saved file under it
///   is one this device made (`ours`), or a later save of one; with w not empty, Same while one of
///   w, or a later save of one, is under it. Bound on to what is under it.
/// - A file bound as a folder or the other way round: Other.
fn verdict(bind: Option<&Bind>, k: &Key, view: &dyn View, settled: bool, before: Option<VersionId>, ours: &std::collections::HashSet<(u64, u64)>) -> Verdict {
    let Some((folder, now)) = view.at(k) else {
        return if settled { Verdict::Other } else { Verdict::Unsure };
    };
    match (bind, folder, now) {
        (Some(Bind::Pending), false, None) => Verdict::Same(Bind::Pending),
        (Some(Bind::Pending), false, Some(_)) => Verdict::Other,
        (Some(Bind::File(_)), false, None) => Verdict::Other,
        (Some(Bind::File(b)), false, Some(n)) => {
            let b = unpair(*b);
            if n == b || before == Some(n) {
                Verdict::Same(Bind::File(pair(b)))
            } else if view.descends(k, n, b) {
                Verdict::Same(Bind::File(pair(n)))
            } else {
                Verdict::Other
            }
        }
        (Some(Bind::Folder(w)), true, _) => {
            let m = view.members(k);
            let same = if w.is_empty() {
                m.iter().all(|v| ours.contains(&pair(*v)) || ours.iter().any(|o| view.descends(k, *v, unpair(*o))))
            } else {
                let here: std::collections::BTreeSet<VersionId> = m.iter().copied().collect();
                w.iter().map(|x| unpair(*x)).any(|x| here.contains(&x) || m.iter().any(|v| view.descends(k, *v, x)))
            };
            if same {
                Verdict::Same(Bind::Folder(witnesses(m)))
            } else {
                Verdict::Other
            }
        }
        _ => Verdict::Other,
    }
}

// whether the id at a name may stay with the file a commit put there
type OwnsId<'a> = dyn Fn(&Docs, &str) -> bool + 'a;

impl Docs {
    /// Read in from what was kept: ready. An id kept with no binding (by an
    /// older version) stands for it is not known what: revoked
    pub fn load(bytes: Option<&[u8]>) -> Docs {
        let mut d: Docs = bytes.and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
        d.by = d.ids.iter().map(|(id, n)| (n.clone(), id.clone())).collect();
        let unbound: Vec<String> = d.ids.keys().filter(|id| !d.binds.contains_key(*id)).cloned().collect();
        d.forget(&unbound);
        d.revoked.extend(unbound);
        d.ready = true;
        d
    }

    // what an id stands for and is bound to, for a test's message
    #[cfg(test)]
    pub fn explain(&self, id: &str) -> String {
        format!("{:?} bound {:?} before {:?} carried {}", self.ids.get(id), self.binds.get(id), self.before.get(id), self.carried.contains(id))
    }

    /// What to keep
    pub fn save(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// A node's document id: made the first time it is asked for, bound to
    /// what is there now (`view`)
    pub fn id(&mut self, k: &Key, view: &dyn View) -> String {
        if fixed(k) {
            return name_of(k);
        }
        let n = name_of(k);
        if let Some(id) = self.by.get(&n).cloned() {
            // the id there stands for what is there now, or it goes and the
            // thing there gets an id of its own
            match self.judge(&id, k, view, false) {
                Verdict::Same(_) | Verdict::Unsure => return id,
                Verdict::Other => {
                    self.forget(std::slice::from_ref(&id));
                    self.revoked.push(id);
                }
            }
        }
        let bind = match view.at(k) {
            Some((true, _)) => Bind::Folder(witnesses(view.members(k))),
            Some((false, Some(v))) => Bind::File(pair(v)),
            _ => Bind::Pending,
        };
        let id = format!("d:{}", hex::encode(commonty_storage::crypto::random_bytes::<16>().unwrap_or([0; 16])));
        self.by.insert(n.clone(), id.clone());
        self.ids.insert(id.clone(), n);
        self.binds.insert(id.clone(), bind);
        self.dirty = true;
        id
    }

    /// What a document id stands for now; None for one never handed out,
    /// gone with its file, or whose name holds something else now (refused
    /// and revoked)
    pub fn key(&mut self, id: &str, view: &dyn View) -> Option<Key> {
        if !id.starts_with("d:") {
            return key_named(id).filter(fixed);
        }
        let k = key_named(self.ids.get(id)?)?;
        match self.judge(id, &k, view, false) {
            Verdict::Same(_) => Some(k),
            Verdict::Unsure => None,
            Verdict::Other => {
                self.forget(&[id.to_string()]);
                self.revoked.push(id.to_string());
                None
            }
        }
    }

    // the rule for one id, its binding kept as the rule says
    fn judge(&mut self, id: &str, k: &Key, view: &dyn View, settled: bool) -> Verdict {
        let ours: std::collections::HashSet<(u64, u64)> = self.ours.iter().copied().collect();
        let v = verdict(self.binds.get(id), k, view, settled, self.before.get(id).copied(), &ours);
        if let Verdict::Same(b) = &v {
            if let Bind::File(x) = b {
                if self.before.get(id).is_some_and(|f| pair(*f) != *x) && view.at(k).and_then(|a| a.1) == Some(unpair(*x)) {
                    self.before.remove(id);
                }
            }
            if self.binds.get(id) != Some(b) {
                self.binds.insert(id.to_string(), b.clone());
                self.dirty = true;
            }
        }
        v
    }

    /// A commit this device made, before the listing after it is checked:
    /// each version made is its own, and the id at its name follows it when
    /// it is that file: a save on the version the id is bound to, the save of
    /// a file made here (its id pending), or the commit of a rename or move
    /// made here that carried the id. Any other id at the name is left to
    /// the rule
    pub fn committed(&mut self, op: &commonty_drive::stage::Op, made: VersionId) {
        use commonty_drive::stage::Op;
        self.made(made);
        let (at, ok): (&Spot, &OwnsId<'_>) = match op {
            Op::Put { at, base, .. } => (at, &move |d: &Docs, id: &str| match (d.binds.get(id), base) {
                // a file made here: the save of it, whatever it went on (a
                // file deleted and made again here saves on the old version)
                (Some(Bind::Pending), _) => true,
                (Some(Bind::File(b)), Some(f)) => *b == pair(*f),
                _ => false,
            }),
            Op::Rename { to, .. } => (to, &|d: &Docs, id: &str| d.carried.contains(id)),
            _ => return,
        };
        let Some(id) = self.by.get(&name_of(&Key::Store(at.clone()))).cloned() else { return };
        if !ok(self, &id) {
            return;
        }
        if let (Op::Put { base: Some(f), .. }, Some(Bind::File(_))) = (op, self.binds.get(&id)) {
            self.before.insert(id.clone(), *f);
        }
        self.carried.remove(&id);
        self.binds.insert(id, Bind::File(pair(made)));
        self.dirty = true;
    }

    /// A version this device's commit made
    pub fn made(&mut self, v: VersionId) {
        if self.ours.len() >= MOST_OURS {
            self.ours.pop_front();
        }
        self.ours.push_back(pair(v));
        self.dirty = true;
    }

    // each id standing for `at` or something in it
    fn under(&self, at: &Spot) -> Vec<(String, Spot)> {
        self.ids.iter().filter_map(|(id, n)| match key_named(n) {
            Some(Key::Store(s)) if s == *at || s.inside(at) => Some((id.clone(), s)),
            _ => None,
        }).collect()
    }

    /// Renamed or moved here: the ids go with the file, a folder's with
    /// everything in it, each carried until the commit binds it. Those that
    /// stood for what was there before are gone, to be revoked
    pub fn moved(&mut self, from: &Spot, to: &Spot) -> Vec<String> {
        let gone = self.gone_under(to);
        for (id, s) in self.under(from) {
            let n = name_of(&Key::Store(if s == *from { to.clone() } else { s.moved(from, to) }));
            self.by.remove(&name_of(&Key::Store(s)));
            self.by.insert(n.clone(), id.clone());
            self.ids.insert(id.clone(), n);
            self.carried.insert(id);
        }
        self.dirty = true;
        gone
    }

    /// Deleted: its ids, and those of everything in it, gone for good
    pub fn gone_under(&mut self, at: &Spot) -> Vec<String> {
        let gone: Vec<String> = self.under(at).into_iter().map(|(id, _)| id).collect();
        self.forget(&gone);
        gone
    }

    fn forget(&mut self, ids: &[String]) {
        for id in ids {
            self.binds.remove(id);
            self.before.remove(id);
            self.carried.remove(id);
            if let Some(n) = self.ids.remove(id) {
                self.by.remove(&n);
                self.dirty = true;
            }
        }
    }

    /// After a sync: every id whose file or folder is no longer there, or
    /// whose name holds something else now, gone
    pub fn prune(&mut self, view: &dyn View) -> Vec<String> {
        let all: Vec<(String, String)> = self.ids.iter().map(|(id, n)| (id.clone(), n.clone())).collect();
        let gone: Vec<String> = all.into_iter().filter(|(id, n)| !key_named(n).is_some_and(|k| matches!(self.judge(id, &k, view, true), Verdict::Same(_)))).map(|(id, _)| id).collect();
        self.forget(&gone);
        gone
    }
}

// the witnesses a folder is bound by: some of its files' versions, the same
// ones whatever order they came in
fn witnesses(mut m: Vec<VersionId>) -> Vec<(u64, u64)> {
    m.sort();
    m.dedup();
    m.into_iter().take(WITNESSES).map(pair).collect()
}

/// The drive as one id's check sees it: the listing and the staged changes,
/// both held for the view's life, so nothing changes between two questions
/// of one check. Taken before the ids (lock order: stage, then ids)
pub(crate) struct FsView<'a> {
    fs: &'a Fs,
    snap: std::sync::Arc<super::local::Snap>,
    stage: std::sync::MutexGuard<'a, commonty_drive::stage::Stage>,
}

impl<'a> FsView<'a> {
    pub fn new(fs: &'a Fs) -> FsView<'a> {
        let stage = fs.stage.lock().unwrap_or_else(|e| e.into_inner());
        FsView { fs, snap: fs.snap(), stage }
    }
}

impl View for FsView<'_> {
    fn at(&self, k: &Key) -> Option<(bool, Option<VersionId>)> {
        self.fs.entry_in(&self.snap, &self.stage, k).map(|e| (e.kind == Kind::Folder, e.version))
    }

    fn descends(&self, k: &Key, from: VersionId, to: VersionId) -> bool {
        matches!(k, Key::Store(Spot { root: Root::Own, .. })) && descends(&self.snap.lineage, from, to)
    }

    fn members(&self, k: &Key) -> Vec<VersionId> {
        let mut out = Vec::new();
        let mut todo = vec![k.clone()];
        while let Some(f) = todo.pop() {
            for (_, c) in self.fs.children_in(&self.snap, &self.stage, &f) {
                match self.fs.entry_in(&self.snap, &self.stage, &c) {
                    Some(e) if e.kind == Kind::Folder => todo.push(c),
                    Some(e) => out.extend(e.version),
                    None => {}
                }
            }
        }
        out
    }
}

// whether `from` was saved on top of `to` through saves and renames alone,
// never through a deletion
fn descends(lineage: &BTreeMap<VersionId, (Option<VersionId>, bool)>, from: VersionId, to: VersionId) -> bool {
    let mut at = from;
    for _ in 0..=lineage.len() {
        let Some(Some(p)) = lineage.get(&at).map(|l| l.0) else { return false };
        match lineage.get(&p) {
            Some((_, false)) if p == to => return true,
            Some((_, false)) => at = p,
            _ => return false,
        }
    }
    false
}

// a version as the kept ids write it
fn pair(v: VersionId) -> (u64, u64) {
    (v.device, v.seq)
}

fn unpair((device, seq): (u64, u64)) -> VersionId {
    VersionId { device, seq }
}

/// A node's document id
pub(crate) fn doc_id(fs: &Fs, k: &Key) -> String {
    let view = FsView::new(fs);
    fs.docs().id(k, &view)
}

/// What a document id stands for now
pub(crate) fn key_of(fs: &Fs, id: &str) -> Option<Key> {
    let view = FsView::new(fs);
    fs.docs().key(id, &view)
}

/// What this device's commit made, before the listing after it is checked
/// (the Android surface's `made`)
pub(crate) fn made_here(d: &mut Docs, r: &commonty_drive::stage::Report) {
    if !d.ready {
        return;
    }
    for (op, made) in r.committed.iter().zip(&r.made) {
        if let Some(m) = made {
            d.committed(op, *m);
        }
    }
}

/// After a sync: the ids gone, for their grants to be revoked
pub(crate) fn prune(fs: &Fs) -> Vec<String> {
    let view = FsView::new(fs);
    fs.docs().prune(&view)
}

/// The folder a document is in: the person's Files hold their folders and
/// the spaces', the top holds Files and Photos
pub(crate) fn parent(k: &Key) -> Option<Key> {
    match k {
        Key::Root => None,
        Key::Photos => Some(Key::Root),
        Key::Photo(_) => Some(Key::Photos),
        Key::Odd(_) => None,
        Key::Store(s) if s.path.is_empty() => match s.root {
            Root::Own => Some(Key::Root),
            Root::Space(_) => Some(Key::Store(Spot::own(""))),
        },
        Key::Store(s) => Some(Key::Store(Spot { root: s.root.clone(), path: s.path.rsplit_once('/').map_or("", |p| p.0).to_string() })),
    }
}

/// One row of a cursor: what a file manager shows, and what it may do
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Row {
    pub id: String,
    pub name: String,
    pub folder: bool,
    pub size: u64,
    /// milliseconds, as Android counts them
    pub modified: i64,
    pub write: bool,
    pub delete: bool,
    pub rename: bool,
    #[serde(rename = "move")]
    pub moves: bool,
    pub create: bool,
    /// a photo's date, camera and size (Photos metadata)
    pub summary: Option<String>,
}

fn row(fs: &Fs, name: String, e: &Entry) -> Row {
    let changes = !e.read_only && !e.fixed && matches!(e.key, Key::Store(_));
    let folder = e.kind == Kind::Folder;
    let summary = e.id.as_ref().and_then(|id| fs.snap().tree.get(id).and_then(|n| n.photo.clone())).map(|p| {
        let mut parts = vec![super::fs::chrono_like(p.taken, p.offset_minutes)[..10].to_string()];
        parts.extend(p.camera);
        parts.push(format!("{} × {}", p.width, p.height));
        parts.join(" · ")
    });
    Row {
        id: doc_id(fs, &e.key),
        name,
        folder,
        size: if folder { 0 } else { e.size },
        modified: e.time.saturating_mul(1000),
        write: changes && !folder,
        delete: changes,
        rename: changes,
        moves: changes,
        // a fixed folder may still take new files (Files, a space at Write)
        create: folder && !e.read_only && matches!(e.key, Key::Store(_)),
        summary,
    }
}

/// A calling app as the mass-change guard counts it: its uid, named by the
/// packages the system gives for that uid, never a name the caller
/// supplies. A uid the system names no package for counts with every other
/// such caller, and an answer settles only the deletions it showed
pub(crate) fn caller(uid: u32, packages: Option<&str>) -> String {
    match packages {
        Some(p) if !p.is_empty() => format!("{p} [uid {uid}]"),
        _ => super::fs::UNKNOWN.to_string(),
    }
}

/// The drive holds a tree and its document ids: the app ran and was
/// unlocked in this process
pub(crate) fn held(fs: Option<&Fs>) -> bool {
    fs.is_some_and(|fs| fs.snap().tree.get(&Id::root()).is_some() && fs.docs().ready)
}

fn held_fs(fs: Option<&Fs>) -> Result<&Fs, Refusal> {
    fs.filter(|f| held(Some(*f))).ok_or(Refusal::Locked)
}

// a document's entry and the name it is shown by
fn entry(fs: &Fs, k: &Key) -> Result<(String, Entry), Refusal> {
    let gone = || Refusal::NotFound(name_of(k));
    let e = fs.entry(k).ok_or_else(gone)?;
    if *k == Key::Root {
        return Ok(("Commonty".into(), e));
    }
    let p = parent(k).ok_or_else(gone)?;
    let name = fs.list(&p).into_iter().find(|(_, c)| c.key == *k).map(|(n, _)| n).ok_or_else(gone)?;
    Ok((name, e))
}

fn key(fs: &Fs, id: &str) -> Result<Key, Refusal> {
    key_of(fs, id).ok_or_else(|| Refusal::NotFound(id.to_string()))
}

/// One document's row
pub(crate) fn document(fs: Option<&Fs>, id: &str) -> Result<Row, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(fs, id)?;
    let (name, e) = entry(fs, &k)?;
    Ok(row(fs, name, &e))
}

/// A folder's rows, from what the device holds: no box is asked. While
/// the drive holds nothing it lists nothing and asks to unlock
pub(crate) fn children(fs: Option<&Fs>, id: &str) -> Result<Vec<Row>, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(fs, id)?;
    let e = fs.entry(&k).ok_or_else(|| Refusal::NotFound(id.to_string()))?;
    if e.kind != Kind::Folder {
        return Err(Refusal::NotFound(id.to_string()));
    }
    Ok(fs.list(&k).into_iter().map(|(n, e)| row(fs, n, &e)).collect())
}

/// Whether `id` is inside `parent`, for the grants of a whole folder
pub(crate) fn is_child(fs: Option<&Fs>, parent_id: &str, id: &str) -> bool {
    let Ok(fs) = held_fs(fs) else { return false };
    let (Some(p), Some(mut k)) = (key_of(fs, parent_id), key_of(fs, id)) else { return false };
    while let Some(up) = parent(&k) {
        if up == p {
            return true;
        }
        k = up;
    }
    false
}

/// A file opened by the mode Android gives ("r", "w", "wt", "rw", "rwt",
/// "wa"): its handle. A read of a file not wholly on this device fails at
/// once while no box answers; a locked drive asks to unlock
pub(crate) fn open(fs: Option<&Fs>, id: &str, mode: &str, caller: u32) -> Result<u64, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(fs, id)?;
    let write = mode.contains('w');
    let truncate = write && (mode == "w" || mode.contains('t'));
    let flags = match (write, mode.contains('r')) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    } | if truncate { O_TRUNC } else { 0 };
    let ino = fs.ino(&k);
    let (fh, _) = fs.open(ino, flags, caller).map_err(|e| refusal(e, id))?;
    if !truncate && fs.backend().offline() && !fs.here(fh).unwrap_or(false) {
        let _ = fs.release(fh);
        let name = match &k {
            Key::Store(s) => s.path.clone(),
            _ => id.to_string(),
        };
        fs.backend().tell(Notice::Offline(name.clone()));
        return Err(Refusal::Offline(name));
    }
    Ok(fh)
}

/// A read of an open file: the bytes, or the errno the reading program gets
pub(crate) fn read(fs: Option<&Fs>, fh: u64, offset: u64, len: u32) -> Result<Vec<u8>, i32> {
    let fs = fs.ok_or(Errno::EBADF.code())?;
    fs.read(fh, offset, len).map_err(|e| e.code())
}

pub(crate) fn write(fs: Option<&Fs>, fh: u64, offset: u64, data: &[u8]) -> Result<u32, i32> {
    let fs = fs.ok_or(Errno::EBADF.code())?;
    fs.write(fh, offset, data).map_err(|e| e.code())
}

pub(crate) fn size(fs: Option<&Fs>, fh: u64) -> Result<u64, i32> {
    let fs = fs.ok_or(Errno::EBADF.code())?;
    fs.size(fh).map_err(|e| e.code())
}

pub(crate) fn fsync(fs: Option<&Fs>, fh: u64) -> Result<(), i32> {
    let fs = fs.ok_or(Errno::EBADF.code())?;
    fs.fsync(fh).map_err(|e| e.code())
}

/// Closed: a file written commits on the version it opened at, once the
/// folder is quiet
pub(crate) fn release(fs: Option<&Fs>, fh: u64) {
    if let Some(fs) = fs {
        let _ = fs.release(fh);
    }
}

// a name not yet in the folder: "report.pdf", else "report (1).pdf" and on,
// as Android asks of a provider
fn unique(fs: &Fs, folder: &Key, name: &str) -> String {
    let taken: Vec<String> = fs.list(folder).into_iter().map(|(n, _)| n).collect();
    if !taken.iter().any(|t| t == name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (1..).map(|i| format!("{stem} ({i}){ext}")).find(|n| !taken.contains(n)).unwrap_or_else(|| name.to_string())
}

fn store_key(k: &Key, what: &str) -> Result<Spot, Refusal> {
    match k {
        Key::Store(s) => Ok(s.clone()),
        _ => Err(Refusal::ReadOnly(what.to_string())),
    }
}

/// A new file or folder: its document id
pub(crate) fn create(fs: Option<&Fs>, parent_id: &str, name: &str, folder: bool, caller: u32) -> Result<String, Refusal> {
    let fs = held_fs(fs)?;
    let pk = key(fs, parent_id)?;
    let dir = store_key(&pk, parent_id)?;
    let name = unique(fs, &pk, name);
    let ino = fs.ino(&pk);
    if folder {
        fs.mkdir(ino, OsStr::new(&name), caller).map_err(|e| refusal(e, &name))?;
    } else {
        let (_, fh) = fs.create(ino, OsStr::new(&name), caller).map_err(|e| refusal(e, &name))?;
        let _ = fs.release(fh);
    }
    Ok(doc_id(fs, &Key::Store(dir.child(&name))))
}

/// Renamed in its folder: its id, the same
pub(crate) fn rename(fs: Option<&Fs>, id: &str, to: &str, caller: u32) -> Result<String, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(fs, id)?;
    let (name, _) = entry(fs, &k)?;
    let pk = parent(&k).ok_or_else(|| Refusal::ReadOnly(id.to_string()))?;
    let dir = store_key(&pk, id)?;
    let p = fs.ino(&pk);
    fs.rename(p, OsStr::new(&name), p, OsStr::new(to), true, false, caller).map_err(|e| refusal(e, id))?;
    Ok(carried(fs, &k, &Key::Store(dir.child(to))))
}

// the ids of what moved go with it; a copy (out of a space the person may
// only view, which keeps its file) is a new document
fn carried(fs: &Fs, from: &Key, to: &Key) -> String {
    if let (Key::Store(a), Key::Store(b)) = (from, to) {
        if fs.entry(from).is_none() {
            fs.docs().moved(a, b);
        }
    }
    doc_id(fs, to)
}

/// Moved from one folder to another, keeping its name: its id, the same
/// unless the move was a copy
pub(crate) fn move_to(fs: Option<&Fs>, id: &str, from_id: &str, to_id: &str, caller: u32) -> Result<String, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(fs, id)?;
    let (from, to) = (key(fs, from_id)?, key(fs, to_id)?);
    if parent(&k).as_ref() != Some(&from) {
        return Err(Refusal::NotFound(id.to_string()));
    }
    let (name, _) = entry(fs, &k)?;
    let dir = store_key(&to, to_id)?;
    fs.rename(fs.ino(&from), OsStr::new(&name), fs.ino(&to), OsStr::new(&name), true, false, caller).map_err(|e| refusal(e, id))?;
    Ok(carried(fs, &k, &Key::Store(dir.child(&name))))
}

/// Deleted, a folder with everything in it: each file a deletion the
/// mass-change guard counts, all restorable from the app. The ids gone
/// with it, for their grants to be revoked
pub(crate) fn delete(fs: Option<&Fs>, id: &str, caller: u32) -> Result<Vec<String>, Refusal> {
    let f = held_fs(fs)?;
    let k = key(f, id)?;
    delete_key(f, &k, id, caller)?;
    Ok(match &k {
        Key::Store(s) => f.docs().gone_under(s),
        _ => Vec::new(),
    })
}

fn delete_key(fs: &Fs, k: &Key, id: &str, caller: u32) -> Result<(), Refusal> {
    let (name, e) = entry(fs, k)?;
    if e.fixed || e.read_only {
        return Err(Refusal::ReadOnly(id.to_string()));
    }
    let pk = parent(k).ok_or_else(|| Refusal::ReadOnly(id.to_string()))?;
    if e.kind == Kind::Folder {
        for (_, c) in fs.list(k) {
            delete_key(fs, &c.key, id, caller)?;
        }
        fs.rmdir(fs.ino(&pk), OsStr::new(&name), caller).map_err(|e| refusal(e, id))
    } else {
        fs.unlink(fs.ino(&pk), OsStr::new(&name), caller).map_err(|e| refusal(e, id))
    }
}

/// The folders whose listings a change touched, for notifyChange
pub(crate) fn touched(fs: Option<&Fs>, keys: &[Option<Key>]) -> Vec<String> {
    let Some(fs) = fs else { return Vec::new() };
    let mut out: Vec<String> = keys.iter().flatten().filter_map(parent).map(|p| doc_id(fs, &p)).collect();
    out.sort();
    out.dedup();
    out
}

/// A photo's EXIF as the Photos records hold it (Android 10's
/// getDocumentMetadata): no byte of the photo read; {} for anything else
pub(crate) fn metadata(fs: Option<&Fs>, id: &str) -> Result<Value, Refusal> {
    let fs = held_fs(fs)?;
    let (_, e) = entry(fs, &key(fs, id)?)?;
    let Some(p) = e.id.and_then(|i| fs.snap().tree.get(&i).and_then(|n| n.photo.clone())) else { return Ok(json!({})) };
    // EXIF's own form, "2026:12:20 10:15:00", in the time it was taken at
    let t = super::fs::chrono_like(p.taken, p.offset_minutes);
    let mut m = json!({ "width": p.width, "height": p.height, "taken": format!("{} {}", t[..10].replace('-', ":"), &t[11..19]) });
    if let Some(c) = p.camera {
        m["camera"] = json!(c);
    }
    if let Some((lat, lon)) = p.place {
        m["latitude"] = json!(lat);
        m["longitude"] = json!(lon);
    }
    Ok(m)
}

/// One call from DriveProvider.kt, its arguments and its answer as JSON:
/// a refusal as {error, why}, and the folders whose listings changed
pub(crate) fn call(fs: Option<&Fs>, op: &str, a: &Value, caller: u32) -> Value {
    let s = |k: &str| a[k].as_str().unwrap_or("");
    // what an id stands for before the call (a rename or a deletion), for
    // the folders it touched
    let was = |id: &str| fs.filter(|f| held(Some(*f))).and_then(|f| key_of(f, id));
    let now = |id: &str| fs.and_then(|f| key_of(f, id));
    let r: Result<Value, Refusal> = match op {
        "root" => Ok(json!({ "held": held(fs), "summary": (!held(fs)).then_some(UNLOCK) })),
        "document" => document(fs, s("id")).map(|r| json!(r)),
        "children" => children(fs, s("id")).map(|r| json!({ "rows": r })),
        "isChild" => Ok(json!({ "child": is_child(fs, s("parent"), s("id")) })),
        "metadata" => metadata(fs, s("id")),
        // the grid's tiles come with the Photos folder's step
        "thumbnail" => Err(Refusal::NotFound(s("id").to_string())),
        "open" => open(fs, s("id"), s("mode"), caller).map(|fh| json!({ "fh": fh })),
        "create" => create(fs, s("parent"), s("name"), a["folder"] == true, caller).map(|id| json!({ "id": id, "changed": touched(fs, &[now(&id)]) })),
        "rename" => {
            let before = was(s("id"));
            rename(fs, s("id"), s("name"), caller).map(|id| json!({ "id": id, "changed": touched(fs, &[before, now(&id)]) }))
        }
        "move" => {
            let before = was(s("id"));
            move_to(fs, s("id"), s("from"), s("to"), caller).map(|id| json!({ "id": id, "changed": touched(fs, &[before, now(&id)]) }))
        }
        "delete" => {
            let before = was(s("id"));
            delete(fs, s("id"), caller).map(|gone| json!({ "changed": touched(fs, &[before]), "revoked": gone }))
        }
        _ => Err(Refusal::Failed(format!("no such call: {op}"))),
    };
    r.unwrap_or_else(|e| json!({ "error": e.kind(), "why": e.why() }))
}
