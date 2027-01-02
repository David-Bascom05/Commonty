// The app's side (git.md, API: the window's command `git`): the member's
// own repositories, private ones included, read from copies on this device.
// Each is mirrored from storage (or the boxes, for a public one) into a bare
// repository in the app's folder: packs taken in by git, refs set to the
// signed tips. The answers have the shapes the box's API gives.

use crate::device::Settings;
use crate::gitcli::Git;
use crate::later::{self, Later};
use crate::repo::{self, Fresh, Loaded};
pub use commonty_held::Held;
use commonty_git_view::search::Card;
use commonty_git_view::search::{Index, RepoIndex};
use commonty_git_view::{Error as ViewError, RefInfo, Repo};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    Repos,
    Repo { repo: String },
    // a fresh look: storage synced, then the repository's copy (or every
    // one's) brought up to date. The other reads answer from the copy as it
    // is, at once, so the window asks for this behind them
    Refresh {
        #[serde(default)]
        repo: Option<String>,
    },
    Branches { repo: String },
    Tags { repo: String },
    Tree {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        path: Option<String>,
    },
    Blob {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        path: String,
    },
    /// a file's bytes, for a viewer: base64, its Git LFS object where it is
    /// one, from `from` on and no more than PIECE at once; `shapes`: not the
    /// file, but what its solids look like (`with_shapes`)
    Bytes {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        path: String,
        #[serde(default)]
        from: u64,
        #[serde(default)]
        shapes: bool,
    },
    Commits {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(default)]
        after: Option<String>,
    },
    Commit { repo: String, id: String },
    // a branch's, tag's or commit's files as one file in Downloads
    Archive {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        format: String,
    },
    Readme {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
    },
    Search {
        q: String,
        #[serde(default)]
        page: Option<usize>,
    },
    SearchCode {
        q: String,
        #[serde(default)]
        page: Option<usize>,
        #[serde(default)]
        repo: Option<String>,
    },
    Describe {
        repo: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        topics: Option<Vec<String>>,
        #[serde(default)]
        default_branch: Option<String>,
    },
    Visibility {
        repo: String,
        public: bool,
        /// going private, without what no box gives back
        #[serde(default)]
        lose_missing: bool,
    },
    Last {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        path: Option<String>,
    },
    Paths {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
    },
    /// the days with commits in every repository of the account, as far as this
    /// device has them
    Activity,
    /// What a device that left had signed and only the person can say of;
    /// `keep`: the answer. The app's own (it is asked before the repositories)
    Left {
        #[serde(default)]
        keep: Option<bool>,
    },
    /// its code by language, and who wrote it
    About {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
    },
    Create {
        repo: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        public: bool,
    },
    Rename {
        repo: String,
        to: String,
        #[serde(default)]
        lose_missing: bool,
    },
    /// `both`: an earlier repository of the same name goes too
    Delete {
        repo: String,
        #[serde(default)]
        both: bool,
    },
    NewBranch { repo: String, name: String, from: String },
    DeleteBranch { repo: String, name: String },
    // CI runs, releases and caches (docs/design/ci.md)
    Runs { repo: String },
    /// the workflows of a branch or tag that can be started by hand
    Workflows {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
    },
    /// starts one with its inputs
    RunWorkflow {
        repo: String,
        workflow: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        inputs: std::collections::BTreeMap<String, String>,
    },
    /// the earlier repository of a deleted name, still on a box that was away;
    /// nothing where the name is in use again
    DeleteEarlier { repo: String },
    RunDelete { repo: String, run: String },
    // a run's output, or a release's file, saved to the computer's Downloads
    RunSave { repo: String, run: String, name: String },
    // a run's summary.md, to show
    RunSummary { repo: String, run: String },
    // the repository's CI secrets (values are set, never read back) and what
    // a failed job does to the others (ci.md, Failing at once)
    Secrets { repo: String },
    SecretSet {
        repo: String,
        name: String,
        value: String,
        #[serde(default)]
        branches: Vec<String>,
        #[serde(default)]
        workflows: Vec<String>,
        /// an environment's secret: its rules are the environment's
        #[serde(default)]
        environment: Option<String>,
    },
    SecretDelete {
        repo: String,
        name: String,
        #[serde(default)]
        environment: Option<String>,
    },
    // the repository's environments (git.md, Environments), and the queued
    // runs waiting for the owner to approve them
    Environments { repo: String },
    EnvironmentSet {
        repo: String,
        name: String,
        #[serde(default)]
        branches: Vec<String>,
        #[serde(default)]
        approve: bool,
    },
    EnvironmentDelete { repo: String, name: String },
    EnvironmentWaiting { repo: String },
    EnvironmentApprove { repo: String, run: String, environment: String },
    OnFailure {
        repo: String,
        #[serde(default)]
        choice: Option<String>,
    },
    Releases { repo: String },
    ReleaseNew {
        repo: String,
        tag: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        notes: String,
        #[serde(default)]
        prerelease: bool,
        #[serde(default)]
        draft: bool,
    },
    ReleaseDelete { repo: String, tag: String },
    /// files for a release that is there. Never named by the window: the app
    /// asks the person which, in the system's dialog, and `files` are those;
    /// `stored`, the ones already kept as the repository's objects
    ReleaseAdd {
        repo: String,
        tag: String,
        #[serde(skip)]
        files: Vec<(String, PathBuf)>,
        #[serde(skip)]
        stored: Vec<crate::releases::Asset>,
    },
    ReleaseRemove { repo: String, tag: String, name: String },
    ReleaseSave { repo: String, tag: String, name: String },
    Packages { repo: String },
    // the image library (docs/design/images.md, images.rs)
    Images {
        repo: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
    },
    Library,
    LibraryPicker,
    LibraryAdd {
        repo: String,
        path: String,
        #[serde(rename = "ref")]
        reference: String,
        #[serde(default)]
        follow: Option<String>,
        visibility: commonty_ci_workflow::library::Visibility,
    },
    LibraryUpdate {
        name: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
    },
    LibrarySave {
        definition: String,
        #[serde(default)]
        visibility: Option<commonty_ci_workflow::library::Visibility>,
        #[serde(default)]
        note: String,
    },
    LibraryChange { name: String, change: Value },
    LibraryDefinition { id: String, version: u64 },
    PackageDelete { repo: String, kind: String, name: String, version: String },
    PackageSave { repo: String, kind: String, name: String, version: String, file: String },
    Caches { repo: String },
    CacheDelete {
        repo: String,
        #[serde(default)]
        key: Option<String>,
    },
    // the actions the repository's workflows use, pinned (actions.rs)
    Actions { repo: String },
    ActionUpdates { repo: String },
    // the person took the update of `uses` to `to`, the commit shown
    ActionUpdate { repo: String, uses: String, to: String },
    ActionAdd { repo: String, uses: String },
    // issues and pull requests (git.md, Collaboration). `owner`: whose
    // repository; the member's own when left out
    Issues {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        state: Option<String>,
    },
    // for an app that links to them (records.rs), never the window's: every
    // repository of the member's, and what those with these ids hold
    Records { ids: Vec<String> },
    // the opaque id of one, made if it has none yet
    Identify { repo: String },
    Issue {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
    },
    NewIssue {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        title: String,
        #[serde(default)]
        body: String,
    },
    NewPull {
        repo: String,
        title: String,
        #[serde(default)]
        body: String,
        base: String,
        head: String,
        #[serde(default)]
        draft: bool,
    },
    Comment {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
        text: String,
    },
    // a change to an issue or pull request: its state, title, text, a label,
    // locking; on the repository (number 0) a label's definition
    SetIssue {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
        field: String,
        #[serde(default)]
        key: String,
        value: String,
    },
    Review {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
        verdict: String,
        #[serde(default)]
        text: String,
    },
    Merge { repo: String, number: u64, method: String },
    // a comment on a line of a pull request's change, or a reply in such a
    // conversation (`reply`, its first comment's id; path and line unused)
    LineComment {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
        #[serde(default)]
        path: String,
        #[serde(default)]
        line: u32,
        #[serde(default)]
        start: Option<u32>,
        #[serde(default)]
        old: bool,
        text: String,
        #[serde(default)]
        reply: Option<String>,
    },
    // a pull request's change as a diff, from the member's own copy
    PullDiff { repo: String, number: u64 },
    // the merge queue (git.md, Merge queue): a pull request in or out, one
    // pass of it, and its setting (the depth; left out, off)
    Queue { repo: String, number: u64, on: bool },
    QueuePass { repo: String },
    QueueSetting {
        repo: String,
        #[serde(default)]
        depth: Option<u8>,
        #[serde(default)]
        checks: Vec<String>,
    },
    // the branch and tag rules (rulesets.rs)
    Rulesets { repo: String },
    RulesetSave { repo: String, set: crate::rulesets::Set },
    RulesetDelete { repo: String, name: String },
    // a pull request from this fork's `head` into its original's `base`
    // (git.md, Pull requests: from a branch, or from a fork)
    NewForkPull {
        repo: String,
        title: String,
        #[serde(default)]
        body: String,
        base: String,
        head: String,
        #[serde(default)]
        draft: bool,
    },
    // what the member hears of (git.md, Notifications), newest first
    Notifications {
        #[serde(default)]
        most: Option<usize>,
    },
    // read up to `upto` (seconds)
    NotificationsRead { upto: u64 },
    // how a repository is watched: "all", "participating" or "ignore";
    // asked when `level` is left out
    Watch {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        #[serde(default)]
        level: Option<String>,
    },
    // a repository's stars, and this member's given (`on`) or taken back
    // (stars.rs); asked when `on` is left out
    Star {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        #[serde(default)]
        on: Option<bool>,
    },
    // what this member starred; `show` puts the list on their page or takes
    // it off, `tell` has this device say when someone stars a repository
    Stars {
        #[serde(default)]
        show: Option<bool>,
        #[serde(default)]
        tell: Option<bool>,
    },
    // another member's public repository, forked under this member's name
    // (`name`, the original's when left out; git.md, Forks)
    Fork {
        owner: String,
        repo: String,
        #[serde(default)]
        name: Option<String>,
    },
    // a pull request's branch moved: record a new revision
    Revise { repo: String, number: u64 },
    // a GET of the site's API, made by the app for the page
    Public {
        path: String,
        #[serde(default)]
        query: BTreeMap<String, String>,
    },
    // a file of anyone's public repository, saved where the person says: the
    // app asks, then reads it with `public_file`
    PublicSave { owner: String, repo: String, oid: String, name: String },
}

// The most of a file a viewer is given (app/web/shared/preview/read/bytes.js),
// and of it at once: the window's page stands still while it takes an answer in
const MOST_SHOWN: u64 = 64 << 20;
const NO_FILE: &str = "no such file here";
const PIECE: usize = 3 << 20;
const TOO_LARGE: &str = "it is too large to be shown here";

/// The file being handed over in pieces, so that the later ones are not read
/// from the repository anew
#[derive(Clone)]
pub struct Handed {
    which: String,
    // which bytes these are: the page puts no two versions together
    id: String,
    bytes: std::sync::Arc<Vec<u8>>,
    // `ANEW` when it was read
    since: u64,
}

impl Handed {
    pub fn read(which: &str, all: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Handed, String> {
        use sha2::Digest;
        let since = ANEW.load(std::sync::atomic::Ordering::SeqCst);
        let b = all()?;
        if b.len() as u64 > MOST_SHOWN {
            return Err(TOO_LARGE.into());
        }
        Ok(Handed { which: which.into(), id: crate::record::hex(&sha2::Sha256::digest(&b)[..16]), bytes: std::sync::Arc::new(b), since })
    }

    // no repository moved since
    fn stands(&self) -> bool {
        self.since == ANEW.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Another file of the same commit, by its path: none where there is no such
/// file, a link among them. Of a folder ("parts/") the names of its files, one
/// on each line
pub type Beside<'a> = &'a mut dyn FnMut(&str) -> Result<Option<Vec<u8>>, String>;
type Shapes = dyn Fn(&str, Vec<u8>, Beside) -> Result<Vec<u8>, String> + Send + Sync;

/// Where it is held between them, one at a time: whoever runs `Local` says
/// for how long, and lets go of it at a lock
pub trait Pieces: Send + Sync {
    fn held(&self) -> Option<Handed>;
    fn hold(&self, file: Option<Handed>);
}

// how often some repository moved, was renamed or deleted: what was read
// before is not handed on
static ANEW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn hand_over_anew() {
    ANEW.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

// What the mirror does to its bare repository: by git where git is
// installed, by gitoxide on phones, which have none and only read
struct Ops {
    dir: PathBuf,
}

impl Ops {
    fn at(dir: &Path) -> Ops {
        Ops { dir: dir.to_path_buf() }
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn init(&self) -> Result<(), String> {
        let o = std::process::Command::new("git")
            .args(["init", "-q", "--bare"])
            .arg(&self.dir)
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).into_owned());
        }
        Ok(())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn init(&self) -> Result<(), String> {
        crate::gixops::init_bare(&self.dir)
    }

    fn index_pack(&self, pack: &[u8]) -> Result<(), String> {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            crate::gixops::index_pack(&self.dir, pack)
        } else {
            Git::at(&self.dir).index_pack(pack)
        }
    }

    fn has(&self, oid: &str) -> bool {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            crate::gixops::has(&self.dir, oid)
        } else {
            Git::at(&self.dir).has(oid)
        }
    }

    fn set_refs(&self, want: &BTreeMap<String, String>) -> Result<bool, String> {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            crate::gixops::set_refs(&self.dir, want)
        } else {
            Git::at(&self.dir).set_refs(want)
        }
    }
}

// each repository's card and conflict branches as last mirrored, by its
// copy's folder: reads answer from the copy at once (`known`), and the
// window asks for `Refresh` behind them
type Mirrored = (Card, BTreeMap<String, String>, u64);
type CopyRead<'a> = dyn Fn(&Card, &BTreeMap<String, String>) -> Result<Value, String> + 'a;
// Held for a sitting: a lock clears them, and none comes back after it
static MIRRORED: Held<BTreeMap<PathBuf, Mirrored>> = Held::new(BTreeMap::new());
// pushes made in this process, by owner and repository
static PUSHES: std::sync::Mutex<BTreeMap<(crate::record::Key, String), u64>> = std::sync::Mutex::new(BTreeMap::new());

// a push to the repository went through this process: its kept card is old
pub fn moved(owner: &crate::record::Key, repo: &str) {
    *PUSHES.lock().unwrap_or_else(|e| e.into_inner()).entry((*owner, commonty_git_core::name::repo_key(repo))).or_insert(0) += 1;
    tell_moved(repo);
}

// what a change left is read the usual way once more before the kept card
// answers again: a mirror beside the change may have put an older one there
pub fn changed_here(repo: &str) {
    let mut m = MOVED.lock().unwrap_or_else(|e| e.into_inner());
    m.0 += 1;
    let n = m.0;
    m.1.insert(commonty_git_core::name::repo_key(repo), n);
    drop(m);
    hand_over_anew();
}

// the window told the repository moved (a push through another process
// tells it too: the walk's stock git)
pub fn tell_moved(repo: &str) {
    crate::changes::tell();
    let mut m = MOVED.lock().unwrap_or_else(|e| e.into_inner());
    m.0 += 1;
    let n = m.0;
    m.1.insert(commonty_git_core::name::repo_key(repo), n);
    drop(m);
    hand_over_anew();
    if let Some(tell) = MOVED_TOLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        tell(repo);
    }
}

// a count of moves, and each repository's last since its copy was mirrored:
// `quick` leaves those to the usual read, which mirrors first
type Moves = (u64, BTreeMap<String, u64>);
static MOVED: std::sync::Mutex<Moves> = std::sync::Mutex::new((0, BTreeMap::new()));

// every copy's card forgotten in memory, as after a restart (the UI walk's
// cold start); the cards kept on the device stay
pub fn forget_all(ended: u64) {
    let mut listed = LISTED.lock().unwrap_or_else(|e| e.into_inner());
    listed.0 += 1;
    listed.1.clear();
    MIRRORED.forget(ended);
}

// The git folders whose copies' cards in MIRRORED are every repository the
// member has: a list read whole since the last `forget_all` (its count, so a
// list read across one does not count). Until then the list is read whole,
// never drawn from the few copies opened since
static LISTED: std::sync::Mutex<(u64, BTreeSet<PathBuf>)> = std::sync::Mutex::new((0, BTreeSet::new()));

// newest first, as the list shows them
fn sort(cards: &mut [Card]) {
    cards.sort_by(|a, b| b.updated.cmp(&a.updated).then(a.name.cmp(&b.name)));
}

// a card and its conflict branches, as kept beside a copy
#[derive(Serialize, Deserialize)]
struct Kept {
    card: Card,
    conflicts: BTreeMap<String, String>,
}

// the images a repository defines, from the copy in `bare`
fn images_in(bare: &Path, reference: Option<&str>, default_branch: &str) -> Result<Value, String> {
    let commit = crate::images::commit_of(bare, reference.unwrap_or(default_branch))?;
    let mut found = crate::images::repo_images(bare, &commit, commonty_ci_workflow::DEFAULT_FOLDER)?;
    found["entries"] = Value::Null;
    Ok(found)
}

/// The repository of a read that its first copy answers before it is whole:
/// what its front page and the tabs beside it draw
pub fn front(a: &Action) -> Option<&str> {
    match a {
        Action::Repo { repo }
        | Action::Branches { repo }
        | Action::Tags { repo }
        | Action::Tree { repo, .. }
        | Action::Blob { repo, .. }
        | Action::Commits { repo, .. }
        | Action::Readme { repo, .. }
        | Action::Last { repo, .. }
        | Action::Paths { repo, .. }
        | Action::Commit { repo, .. }
        | Action::About { repo, .. }
        | Action::Images { repo, .. } => Some(repo),
        _ => None,
    }
}

// how long a mirror took, and where: said when it was slow
#[derive(Default)]
struct Took {
    records: u128,
    packs: usize,
    fetch: u128,
    index: u128,
    refs: u128,
    search: u128,
    first: u128,
    // what of its packs is here (whole.rs)
    held: String,
}

type Told = Box<dyn Fn(&str) + Send>;
static MOVED_TOLD: std::sync::Mutex<Option<Told>> = std::sync::Mutex::new(None);

// who is told of a push through this process at once (the app's window,
// whose kept pages of the repository are then read again)
pub fn on_moved(tell: Told) {
    *MOVED_TOLD.lock().unwrap_or_else(|e| e.into_inner()) = Some(tell);
}

// What says the copy may be behind, without asking any box: this device's
// own list of the repository's files (a push by git through another
// process lands there) and the pushes made in this process
fn stamp(c: &dyn Storage, repo: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let key = commonty_git_core::name::repo_key(repo);
    let prefix = format!("git/{key}/");
    for l in c.list() {
        if l.path.starts_with(&prefix) {
            (&l.path, l.size, l.time).hash(&mut h);
        }
    }
    PUSHES.lock().unwrap_or_else(|e| e.into_inner()).get(&(c.owner(), key)).hash(&mut h);
    h.finish()
}

// Another member's public repository's branches as its owner signed them:
// the box serves the owner's tip records and account chain, and each record
// counts only as signed by a device of that account, for this repository
fn signed_tips(site: &str, owner: &str, repo: &str, owner_key: &crate::record::Key) -> Result<BTreeMap<String, String>, String> {
    let v = crate::collabapp::site_get(site, &format!("repos/{owner}/{repo}/tips"))?;
    let unhex = |h: &str| (h.len() % 2 == 0).then(|| (0..h.len() / 2).map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>()).flatten();
    let account = v["account"].as_str().and_then(unhex).and_then(|b| commonty_storage::account::Account::decode(&b).ok())
        .filter(|a| a.owner == *owner_key && a.valid())
        .ok_or("the original's owner's account did not check out")?;
    let signers = account.signers();
    let mut out = BTreeMap::new();
    for t in v["tips"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).filter_map(unhex) {
        if let Some(r) = crate::record::TipRecord::decode(&t).filter(|r| r.valid(owner_key, repo, &signers)) {
            if let Some(target) = r.target.clone() {
                out.insert(r.refname.clone(), target);
            }
        }
    }
    Ok(out)
}

// the app's git folder: repos/<repo>.git, kept/<repo>/, index/
pub struct Local {
    pub dir: PathBuf,
    pub username: String,
    // the git site, for other members' public repositories (fleet gitUrl)
    pub site: Option<String>,
    // where GitHub's actions are copied from (https://github.com; a test's
    // own folder)
    pub github: String,
    // GitHub's API, asked (signed out) whether a repository is public
    pub github_api: String,
    // the number counter (the users Worker) and the key its tickets are
    // signed with (fleet.json usersNamesKey): issues and pull requests
    pub counter: Option<std::sync::Arc<dyn crate::talk::Counter + Send + Sync>>,
    pub names_key: Option<crate::record::Key>,
    // usernames and their keys as the names log has them: whose another
    // member's repository is, and who wrote what
    pub names: Option<std::sync::Arc<dyn crate::collabapp::Names + Send + Sync>>,
    // the number of the sitting this is for while it stands (the app's); a command's
    // own process has none, and holds what it holds until it ends
    still: std::sync::Arc<dyn Fn() -> Option<u64> + Send + Sync>,
    pieces: Option<std::sync::Arc<dyn Pieces>>,
    shapes: Option<std::sync::Arc<Shapes>>,
}

// A file name in the computer's Downloads folder, not one already there:
// "name", then "name (2)", ... Only the last part of `name` is used.
/// The most of a run's summary shown
const MOST_SUMMARY: u64 = 256 << 10;

fn downloads(name: &str) -> Result<PathBuf, String> {
    free_name(&downloads_dir()?, name)
}

fn downloads_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).ok_or("no home folder to save into")?;
    Ok(PathBuf::from(home).join("Downloads"))
}

fn free_name(dir: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let base = name.rsplit('/').next().filter(|b| !b.is_empty() && *b != "." && *b != "..").ok_or("not a file name")?;
    let (stem, ext) = match base.rfind('.') {
        Some(i) if i > 0 => (&base[..i], &base[i..]),
        _ => (base, ""),
    };
    for n in 1..1000 {
        let candidate = if n == 1 { dir.join(base) } else { dir.join(format!("{stem} ({n}){ext}")) };
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err("too many files of that name in Downloads".into())
}

// The files at a branch, tag or commit under one folder, as git packs them
// and git.commonty.org hands them out (box/src/public.rs), in `to` under
// their name once they are whole
fn archive(dir: &Path, card: &Card, reference: Option<&str>, format: &str, to: &Path) -> Result<Value, String> {
    if !matches!(format, "zip" | "tar.gz") {
        return Err("an archive is zip or tar.gz".into());
    }
    let (_, commit) = Repo::open(dir).map_err(view)?.resolve(reference, &card.default_branch).map_err(view)?;
    let of = reference.filter(|r| !r.is_empty()).unwrap_or(&card.default_branch);
    let plain: String = format!("{}-{of}", card.name).chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' }).collect();
    let part = free_name(to, &format!("{plain}.{format}.part"))?;
    let file = std::fs::File::create_new(&part).map_err(|e| e.to_string())?;
    let made = Git::at(dir)
        .cmd()
        .args(["archive", &format!("--format={format}"), &format!("--prefix={plain}/"), &commit.to_string()])
        .stdout(file)
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| format!("git: {e}"))
        .and_then(|o| if o.status.success() { Ok(()) } else { Err(format!("git archive: {}", String::from_utf8_lossy(&o.stderr).trim())) })
        .and_then(|()| free_name(to, &format!("{plain}.{format}")))
        .and_then(|dest| std::fs::rename(&part, &dest).map_err(|e| e.to_string()).map(|()| dest));
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    Ok(serde_json::json!({ "path": made? }))
}

fn view(e: ViewError) -> String {
    e.to_string()
}

fn to_json<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

// A public repository's record with its id, which issues, pull requests and
// stars need and only its owner gives (talk::ensure_rid). It is public by
// now, so one not given here is no failure: the next look gives it
fn with_id(c: &mut dyn Storage, m: crate::record::Meta, fresh: &Fresh) -> crate::record::Meta {
    if !m.public || m.rid.is_some() {
        return m;
    }
    if let Err(e) = crate::talk::ensure_rid(c, &m.repo, fresh) {
        eprintln!("git: {}: no id for issues and stars yet: {e}", m.repo);
        return m;
    }
    repo::locate(c, &m.repo).0.map_or(m, |(_, new)| new)
}

impl Local {
    // a piece of the file `which` names, whose bytes `all` reads
    fn piece(&self, which: String, from: u64, all: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Value, String> {
        use base64::Engine;
        let held = || self.pieces.as_ref().and_then(|p| p.held()).filter(|h| h.which == which);
        let h = match held().filter(|h| from > 0 && h.stands()) {
            Some(h) => h,
            None => Handed::read(&which, all)?,
        };
        let at = usize::try_from(from).unwrap_or(usize::MAX).min(h.bytes.len());
        let end = h.bytes.len().min(at + PIECE);
        let answer = json!({ "size": h.bytes.len(), "id": h.id, "data": base64::engine::general_purpose::STANDARD.encode(&h.bytes[at..end]) });
        if let Some(p) = &self.pieces {
            // its last piece taken; one that moved while it was read is not kept
            if end < h.bytes.len() && h.stands() {
                p.hold(Some(h));
            } else if held().is_some() {
                p.hold(None);
            }
        }
        Ok(answer)
    }

    pub fn new(dir: &Path, username: &str) -> Local {
        Local {
            dir: dir.to_path_buf(),
            username: username.to_string(),
            site: None,
            github: "https://github.com".into(),
            github_api: "https://api.github.com".into(),
            counter: None,
            names_key: None,
            names: None,
            still: std::sync::Arc::new(|| Some(0)),
            pieces: None,
            shapes: None,
        }
    }

    /// what draws the shapes of a file (its path, its bytes and the way to
    /// those beside it), or says in words why it can't
    pub fn with_shapes(mut self, draw: impl Fn(&str, Vec<u8>, Beside) -> Result<Vec<u8>, String> + Send + Sync + 'static) -> Local {
        self.shapes = Some(std::sync::Arc::new(draw));
        self
    }

    /// where a file in pieces is held; without it each piece reads the file anew
    pub fn with_pieces(mut self, pieces: std::sync::Arc<dyn Pieces>) -> Local {
        self.pieces = Some(pieces);
        self
    }

    // for one sitting of the app: nothing is held in memory past it
    pub fn within(mut self, still: impl Fn() -> Option<u64> + Send + Sync + 'static) -> Local {
        self.still = std::sync::Arc::new(still);
        self
    }

    fn cards<R>(&self, f: impl FnOnce(&mut BTreeMap<PathBuf, Mirrored>) -> R) -> Option<R> {
        MIRRORED.with(|| (self.still)(), f)
    }

    pub fn with_github(mut self, url: &str, api: &str) -> Local {
        self.github = url.trim_end_matches('/').to_string();
        self.github_api = api.trim_end_matches('/').to_string();
        self
    }

    pub fn with_counter(mut self, counter: std::sync::Arc<dyn crate::talk::Counter + Send + Sync>, names_key: Option<crate::record::Key>) -> Local {
        self.counter = Some(counter);
        self.names_key = names_key;
        self
    }

    pub fn with_names(mut self, names: std::sync::Arc<dyn crate::collabapp::Names + Send + Sync>) -> Local {
        self.names = Some(names);
        self
    }

    pub fn with_site(mut self, url: &str) -> Local {
        self.site = Some(url.trim_end_matches('/').to_string());
        self
    }

    pub fn bare(&self, repo: &str) -> PathBuf {
        // one folder whatever case the name is asked in
        self.dir.join("repos").join(format!("{}.git", commonty_git_core::name::repo_key(repo)))
    }

    // the folder of what this device kept of a repository: its records,
    // the packs taken in, the tips seen
    pub fn kept(&self, repo: &str) -> PathBuf {
        self.dir.join("kept").join(commonty_git_core::name::repo_key(repo))
    }

    // What the kept counts of `cards` say of the last year. Never fetches: a
    // repository not on this device is one of `elsewhere`
    fn activity(&self, cards: &[Card]) -> Value {
        let (mut repos, mut elsewhere) = (Vec::new(), 0);
        for card in cards {
            // from the copy as it is, pushed to since or not
            let dir = self.bare(&card.name);
            let here = dir.join("HEAD").exists().then(|| crate::about::about(&dir, &self.kept(&card.name), None, &card.default_branch).ok()).flatten();
            match here {
                Some(a) => repos.push(json!({ "name": card.name, "days": a["days"], "counting": a["counting"] })),
                // one with no commits yet has none to count
                None if card.branches == 0 => {}
                None => elsewhere += 1,
            }
        }
        json!({ "repos": repos, "elsewhere": elsewhere })
    }

    /// The count behind a front page that answered `counting` (about.rs)
    pub fn count_about(&self, repo: &str, reference: Option<&str>) -> Result<(), String> {
        let (card, _) = self.quick_card(repo).ok_or("no copy of it here")?;
        crate::about::count(&self.bare(repo), &self.kept(repo), reference, &card.default_branch)
    }

    /// The repositories of the kept list with no copy here yet
    pub fn uncopied(&self) -> Vec<String> {
        self.saved_cards().unwrap_or_default().into_iter().map(|c| c.name).filter(|r| self.cold(r)).collect()
    }

    // The repository brought up to date from storage or the boxes, as far
    // as they answer; offline, the copy as it was. Its card.
    pub fn mirror(&self, c: &mut dyn Storage, repo: &str) -> Result<(Card, BTreeMap<String, String>), String> {
        // one at a time a repository, each from the newest there is: one begun
        // on an older copy never puts its copy back
        let one = self.one_at_a_time(repo);
        let _one = one.lock().unwrap_or_else(|e| e.into_inner());
        c.renew();
        let began = std::time::Instant::now();
        let dir = self.bare(repo);
        let key = commonty_git_core::name::repo_key(repo);
        let moves = MOVED.lock().unwrap_or_else(|e| e.into_inner()).1.get(&key).copied();
        let stamped = stamp(c, repo);
        let mut took = Took::default();
        // the first copy here: its pages are read before it is whole (early.rs)
        let first = self.cold(repo).then(|| crate::early::begin(dir.clone()));
        let got = self.fill_timed(c, repo, &mut took).and_then(|(l, want)| {
            let meta = l.meta.clone().map(|(_, m)| m).ok_or("no such repository")?;
            let t = std::time::Instant::now();
            let card = self.card(repo, &dir, &l, &want, meta, &took.held);
            took.search = t.elapsed().as_millis();
            card
        });
        self.mirrored(repo, &got, stamped, moves);
        if first.is_some() {
            let _ = std::fs::remove_dir_all(self.first_dir(repo));
        }
        drop(first);
        let all = began.elapsed().as_millis();
        if all >= 150 {
            eprintln!(
                "git: {repo} mirrored in {all} ms: records {} ms, first look {} ms, {} packs fetched in {} ms and indexed in {} ms, refs {} ms, search {} ms",
                took.records, took.first, took.packs, took.fetch, took.index, took.refs, took.search
            );
        }
        got
    }

    // What writes a repository's copy here takes this first. The turns are
    // told apart by a number made anew at each start, and only those somebody
    // holds or waits for are there: no name of a repository stays
    fn one_at_a_time(&self, repo: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
        use std::hash::{BuildHasher, RandomState};
        type Turns = BTreeMap<u64, std::sync::Arc<std::sync::Mutex<()>>>;
        static LOCKS: std::sync::Mutex<Option<(RandomState, Turns)>> = std::sync::Mutex::new(None);
        let mut locks = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
        let (by, turns) = locks.get_or_insert_with(Default::default);
        turns.retain(|_, t| std::sync::Arc::strong_count(t) > 1);
        turns.entry(by.hash_one(self.bare(repo))).or_default().clone()
    }

    // What a mirror found, remembered in memory and beside the copy. The
    // card goes to the disk (flushed, so slow on a busy one) after the lock
    // every cold read takes is let go: a page opened while the list's fresh
    // look mirrors other repositories never waits on their writes
    // (GitRepoColdNew, 111 ms on a CI runner). Mirrors of one
    // repository run one at a time, so its files are written in their order
    fn mirrored(&self, repo: &str, got: &Result<(Card, BTreeMap<String, String>), String>, stamped: u64, moves: Option<u64>) {
        let dir = self.bare(repo);
        let key = commonty_git_core::name::repo_key(repo);
        self.cards(|m| match got {
            Ok((card, conflicts)) => {
                m.insert(dir, (card.clone(), conflicts.clone(), stamped));
                let mut moved = MOVED.lock().unwrap_or_else(|e| e.into_inner());
                if moved.1.get(&key).copied() == moves {
                    moved.1.remove(&key);
                }
            }
            Err(_) => {
                m.remove(&dir);
            }
        });
        match got {
            Ok((card, conflicts)) => self.keep_card(repo, card, conflicts),
            Err(_) => {
                let _ = std::fs::remove_file(self.kept(repo).join("card.json"));
            }
        }
    }

    // the card and conflict branches as mirrored, kept beside the copy for
    // `quick` after a restart
    fn keep_card(&self, repo: &str, card: &Card, conflicts: &BTreeMap<String, String>) {
        #[cfg(test)]
        tests::keeping(&self.kept(repo));
        if let Ok(b) = serde_json::to_vec(&json!({ "card": card, "conflicts": conflicts })) {
            let _ = commonty_storage::boxes::atomic_write(&self.kept(repo), "card.json", &b, None);
        }
    }

    // The card a repository's page draws from, as this device last mirrored
    // it: in memory, kept beside the copy, or in the kept list; none for a
    // copy not mirrored yet or moved since
    fn quick_card(&self, repo: &str) -> Option<(Card, BTreeMap<String, String>)> {
        if !commonty_git_core::name::repo_ok(repo.as_bytes()) {
            return None;
        }
        let dir = self.bare(repo);
        if !dir.join("HEAD").exists() || MOVED.lock().unwrap_or_else(|e| e.into_inner()).1.contains_key(&commonty_git_core::name::repo_key(repo)) {
            return None;
        }
        if let Some((card, conflicts, _)) = self.cards(|m| m.get(&dir).cloned()).flatten() {
            return Some((card, conflicts));
        }
        if let Some(k) = std::fs::read(self.kept(repo).join("card.json")).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok()) {
            return Some((k.card, k.conflicts));
        }
        // mirrored before cards were kept beside the copies: the list's
        let b = std::fs::read(self.dir.join("cards.json")).ok()?;
        let cards: Vec<Card> = serde_json::from_slice(&b).ok()?;
        let key = commonty_git_core::name::repo_key(repo);
        cards.into_iter().find(|c| commonty_git_core::name::repo_key(&c.name) == key).map(|c| (c, BTreeMap::new()))
    }

    // What a repository's pages read, answered from this device's copy as
    // last mirrored, with no storage, no box and no wait for the client
    // (which a fresh look may have out on the network): a repository opens
    // at once, cold too, and the window's fresh look behind it brings the
    // copy up to date and draws again what changed. None when the copy has
    // no card yet, moved since, or cannot answer (a branch pushed since):
    // then the read goes the usual way
    pub fn quick(&self, a: &Action) -> Option<Result<Value, String>> {
        let repo = match a {
            Action::Repo { repo }
            | Action::Branches { repo }
            | Action::Tags { repo }
            | Action::Tree { repo, .. }
            | Action::Blob { repo, .. }
            | Action::Bytes { repo, .. }
            | Action::Commits { repo, .. }
            | Action::Commit { repo, .. }
            | Action::Readme { repo, .. }
            | Action::Last { repo, .. }
            | Action::Paths { repo, .. }
            | Action::Archive { repo, .. }
            | Action::About { repo, .. } => repo,
            _ => return None,
        };
        let began = std::time::Instant::now();
        let _use = crate::mirrors::using();
        let found = self.quick_card(repo);
        let carded = began.elapsed().as_millis();
        let (card, conflicts) = found?;
        // a file with no shapes to it: it has none the usual way either
        let refused = std::cell::RefCell::new(None);
        let out = self.read_from(a, repo, &self.bare(repo), &card, &conflicts, &refused);
        let out = out.ok().map(Ok).or_else(|| refused.take().map(Err));
        if out.is_some() {
            crate::mirrors::used(&self.kept(repo));
        }
        let all = began.elapsed().as_millis();
        if all >= 50 {
            eprintln!("git: {repo} read from its copy in {all} ms, {carded} ms of it for the card");
        }
        out
    }

    // one of `quick`'s reads, from the copy in `dir`. `refused`: why a file has
    // no shapes, where that is the file's own fault
    fn read_from(&self, a: &Action, repo: &str, dir: &Path, card: &Card, conflicts: &BTreeMap<String, String>, refused: &std::cell::RefCell<Option<String>>) -> Result<Value, String> {
        let open = || Repo::open(dir).map_err(view);
        let d = &card.default_branch;
        match a {
            Action::Repo { .. } => to_json(card),
            Action::Branches { .. } => self.refs_in(dir, "refs/heads/", conflicts),
            Action::Tags { .. } => self.refs_in(dir, "refs/tags/", conflicts),
            Action::Tree { reference, path, .. } => to_json(open()?.tree(reference.as_deref(), d, path.as_deref().unwrap_or("")).map_err(view)?),
            Action::Blob { reference, path, .. } => to_json(open()?.blob(reference.as_deref(), d, path).map_err(view)?),
            Action::Bytes { repo, reference, path, from, shapes } => self.piece(self.piece_of(repo, reference, path, *shapes), *from, || {
                // a Git LFS object is in storage: read the usual way
                let here = |b: Vec<u8>| if commonty_git_core::lfs::pointer(&b).is_some() { Err("kept in storage".to_string()) } else { Ok(b) };
                if !*shapes {
                    return here(open()?.raw(reference.as_deref(), d, path).map_err(view)?);
                }
                let (all, mut stored) = (open()?, false);
                let all = all.beside(reference.as_deref(), d).map_err(view)?;
                let file = here(all.get(path, MOST_SHOWN).map_err(view)?.ok_or(NO_FILE)?)?;
                let out = self.drawn(path, file, &mut |p| {
                    all.get(p, MOST_SHOWN).map_err(view)?.map(here).transpose().inspect_err(|_| stored = true)
                });
                out.inspect_err(|e| if !stored { *refused.borrow_mut() = Some(e.clone()) })
            }),
            Action::Commits { reference, path, limit, after, .. } => {
                to_json(open()?.commits(reference.as_deref(), d, path.as_deref().unwrap_or(""), *limit, after.as_deref()).map_err(view)?)
            }
            Action::Commit { id, .. } => to_json(open()?.commit_diff(id).map_err(view)?),
            Action::Archive { reference, format, .. } => archive(dir, card, reference.as_deref(), format, &downloads_dir()?),
            Action::Readme { reference, .. } => to_json(open()?.readme(reference.as_deref(), d).map_err(view)?),
            Action::Last { reference, path, .. } => to_json(open()?.last(reference.as_deref(), d, path.as_deref().unwrap_or("")).map_err(view)?),
            Action::Paths { reference, .. } => to_json(open()?.paths(reference.as_deref(), d).map_err(view)?),
            Action::About { reference, .. } => crate::about::about(dir, &self.kept(repo), reference.as_deref(), d),
            Action::Images { reference, .. } => images_in(dir, reference.as_deref(), d),
            _ => Err("not a read".into()),
        }
    }

    // The list of the member's repositories as last drawn, kept on the
    // device (`cards.json`): Git's home page draws from it at once, with no
    // storage, no box and no network, and a fresh look rewrites it
    pub fn kept_cards(&self) -> Option<Value> {
        to_json(self.saved_cards()?).ok()
    }

    // written only from a list read whole (`Repos`, `Refresh`), so it is
    // always the complete list as of then; a change here drops it
    fn saved_cards(&self) -> Option<Vec<Card>> {
        let b = std::fs::read(self.dir.join("cards.json")).ok()?;
        serde_json::from_slice(&b).ok()
    }

    fn keep_cards(&self, cards: &[Card]) {
        if let Ok(b) = serde_json::to_vec(cards) {
            let _ = std::fs::create_dir_all(&self.dir);
            let _ = commonty_storage::boxes::atomic_write(&self.dir, "cards.json", &b, None);
        }
    }

    // a repository made, renamed, deleted or changed here: the kept list is
    // read again from the copies before it is drawn next
    pub fn forget_cards(&self) {
        let _ = std::fs::remove_file(self.dir.join("cards.json"));
    }

    // The card and conflict branches as the copy last had them, without
    // asking storage; mirrored first only when this app has not yet
    pub fn known(&self, c: &mut dyn Storage, repo: &str) -> Result<(Card, BTreeMap<String, String>), String> {
        let dir = self.bare(repo);
        let hit = self.cards(|m| m.get(&dir).cloned()).flatten();
        match hit {
            Some((card, conflicts, s)) if dir.join("HEAD").exists() && s == stamp(c, repo) => Ok((card, conflicts)),
            _ => self.mirror(c, repo),
        }
    }

    // A read from the copy as it is; if the copy cannot answer (a branch
    // pushed since by git, say) it is brought up to date and asked again
    fn read_copy(&self, c: &mut dyn Storage, repo: &str, read: &CopyRead) -> Result<Value, String> {
        let dir = self.bare(repo);
        let cached = self.cards(|m| m.contains_key(&dir)) == Some(true);
        let (card, conflicts) = self.known(c, repo)?;
        match read(&card, &conflicts) {
            Err(_) if cached => {
                let (card, conflicts) = self.mirror(c, repo)?;
                read(&card, &conflicts)
            }
            r => r,
        }
    }

    // What this device kept of a repository deleted since, on any device: its
    // records and its copy, so one made again under the name starts empty.
    // `since` says which delete the copy is from after
    fn drop_deleted(&self, c: &dyn Storage, repo: &str) -> Result<(), String> {
        let gone = repo::deleted_at(c, repo);
        if gone == 0 {
            return Ok(());
        }
        let kept = self.kept(repo);
        let at = kept.join("since");
        let since = commonty_storage::kept::read(&at).map_err(|e| e.to_string())?;
        if since != Some(gone.to_string().into_bytes()) {
            self.forget(repo);
            for dir in [&kept, &self.bare(repo)] {
                if let Err(e) = std::fs::remove_dir_all(dir).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) {
                    return Err(format!("{}: {e}", dir.display()));
                }
            }
            std::fs::create_dir_all(&kept).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(&kept, "since", gone.to_string().as_bytes(), None).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn forget(&self, repo: &str) {
        self.cards(|m| m.remove(&self.bare(repo)));
        hand_over_anew();
        let _ = std::fs::remove_file(self.kept(repo).join("card.json"));
    }

    // The copy brought up to date, a repository with no record yet
    // included: what checked out, and the refs the copy has the commits of
    pub fn fill(&self, c: &mut dyn Storage, repo: &str) -> Result<(Loaded, BTreeMap<String, String>), String> {
        let one = self.one_at_a_time(repo);
        let _one = one.lock().unwrap_or_else(|e| e.into_inner());
        c.renew();
        let (before, mut took) = (crate::whole::held(&self.kept(repo))?, Took::default());
        let got = self.fill_timed(c, repo, &mut took)?;
        // more of one that was not whole: its card is made again before it is read
        if before.is_some_and(|b| b != crate::whole::WHOLE && b != took.held) {
            self.cards(|m| m.remove(&self.bare(repo)));
        }
        Ok(got)
    }

    fn fill_timed(&self, c: &mut dyn Storage, repo: &str, took: &mut Took) -> Result<(Loaded, BTreeMap<String, String>), String> {
        let t = std::time::Instant::now();
        if !commonty_git_core::name::repo_ok(repo.as_bytes()) {
            return Err("not a repository name".into());
        }
        let owner = c.owner();
        let signers = c.signers();
        let kept = self.kept(repo);
        self.drop_deleted(c, repo)?;
        let (_, public) = repo::locate_seen(c, repo, Some(&kept));
        std::fs::create_dir_all(&kept).map_err(|e| e.to_string())?;
        let dir = self.bare(repo);
        let git = Ops::at(&dir);
        if !dir.join("HEAD").exists() {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            git.init()?;
        }
        let mut area = repo::area(c, repo, public);
        let l = Loaded::load_seen(area.as_mut(), &owner, repo, &signers, Some(&kept)).with_kept(&kept, &owner, repo, &signers);
        if let Some((_, m)) = &l.meta {
            let _ = Settings::remember(&self.dir, repo, m.seq);
        }
        took.records = t.elapsed().as_millis();
        let done_file = kept.join("packs");
        let mut done: BTreeSet<String> = std::fs::read_to_string(&done_file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let listed = area.packs();
        let had = done.len();
        let missing: Vec<String> = listed.iter().filter(|p| !done.contains(*p)).cloned().collect();
        let first = crate::early::stage(&dir).is_some() && self.cold(repo);
        let sizes = if missing.is_empty() { BTreeMap::new() } else { area.pack_sizes() };
        let size = |p: &String| sizes.get(p).map_or(u64::MAX, |s| s.0);
        // the small ones first, many side by side; then the others four at a
        // time, each lot taken in before the next is held in memory
        let (small, mut big): (Vec<String>, Vec<String>) = missing.into_iter().partition(|p| size(p) <= crate::early::SMALL);
        big.sort_by_key(|p| std::cmp::Reverse(sizes.get(p).map_or(0, |s| s.1)));
        let lots = small.chunks(16).chain(std::iter::once(&[][..])).chain(big.chunks(4));
        // the page is read before the copy is whole: it is shown more as it comes
        let mut looking = false;
        for four in lots {
            if four.is_empty() {
                if first && !big.is_empty() {
                    let t = std::time::Instant::now();
                    match self.first_look(area.as_ref(), repo, &l, &big) {
                        Ok(()) => looking = true,
                        Err(e) => eprintln!("git: {repo} shown only once it is whole: {e}"),
                    }
                    took.first = t.elapsed().as_millis();
                }
                continue;
            }
            let t = std::time::Instant::now();
            let got = if looking && four.iter().any(|p| size(p) > crate::early::SMALL * 2) {
                four.iter().map(|p| self.pack_coming(area.as_mut(), repo, &l, p)).collect()
            } else {
                area.get_packs(four)
            };
            took.fetch += t.elapsed().as_millis();
            for (p, got) in four.iter().zip(got) {
                match got {
                    Ok(bytes) => {
                        took.packs += 1;
                        let t = std::time::Instant::now();
                        let indexed = git.index_pack(&bytes);
                        took.index += t.elapsed().as_millis();
                        // bytes a box made up under a pack's name (their hash
                        // matches it) that git refuses are passed over: one
                        // box's junk stops no read
                        match indexed {
                            Ok(()) => {
                                done.insert(p.clone());
                            }
                            Err(e) => eprintln!("commonty: {repo}: pack {} passed over: {e}", &p[..p.len().min(12)]),
                        }
                    }
                    // offline: what is here already is shown
                    Err(_) => continue,
                }
            }
            if looking {
                let _ = self.look(repo, &l); // what came is shown with the next, or whole
            }
        }
        drop(area);
        // none listed says no box was reached, not that all are here
        let whole = listed.iter().all(|p| done.contains(p)) && (done.is_empty() || !listed.is_empty());
        took.held = crate::whole::took_in(&kept, whole, done.len(), done.len() > had)?;
        let text: String = done.iter().map(|p| format!("{p}\n")).collect();
        commonty_storage::boxes::atomic_write(&kept, "packs", text.as_bytes(), None).map_err(|e| e.to_string())?;
        let t = std::time::Instant::now();
        let want: BTreeMap<String, String> = l.listing().into_iter().filter(|(_, o)| git.has(o)).collect();
        git.set_refs(&want)?;
        took.refs = t.elapsed().as_millis();
        crate::mirrors::used(&kept);
        Ok((l, want))
    }

    fn card(
        &self,
        repo: &str,
        dir: &Path,
        l: &Loaded,
        want: &BTreeMap<String, String>,
        meta: crate::record::Meta,
        held: &str,
    ) -> Result<(Card, BTreeMap<String, String>), String> {
        let (card, conflicts) = self.plain_card(l, want, meta);
        // private repositories are searched here, on the device
        let head = want.get(&format!("refs/heads/{}", card.default_branch)).cloned();
        let ixdir = self.dir.join("index");
        let kept = self.kept(repo);
        // one made while a pack was missing is made again once more is here
        let current = if crate::whole::stands(&kept, held)? { Index::load_one(&ixdir, &card.owner, repo) } else { None };
        let card = match (current, head) {
            (Some(r), Some(h)) if r.commit == h && r.card.same_base(&card) => r.card,
            (_, Some(h)) => {
                let r = Repo::open(dir).map_err(view)?;
                let id = gix::ObjectId::from_hex(h.as_bytes()).map_err(|e| e.to_string())?;
                let ix = RepoIndex::build(&r, card, id).map_err(view)?;
                crate::whole::made(&kept, held, || Index::save(&ix, &ixdir).map_err(|e| e.to_string()))?;
                ix.card
            }
            (_, None) => card,
        };
        Ok((card, conflicts))
    }

    // the card as the records alone say it: no commit counted, no language
    fn plain_card(&self, l: &Loaded, want: &BTreeMap<String, String>, meta: crate::record::Meta) -> (Card, BTreeMap<String, String>) {
        let mut conflicts = BTreeMap::new();
        for r in l.refs.keys() {
            for (id, _) in l.conflicts(r) {
                let n = Loaded::conflict_name(r, id);
                if want.contains_key(&n) {
                    conflicts.insert(
                        n.trim_start_matches("refs/heads/").to_string(),
                        r.trim_start_matches("refs/heads/").to_string(),
                    );
                }
            }
        }
        let default_branch = l
            .default_branch()
            .filter(|d| want.contains_key(d))
            .map(|d| d.trim_start_matches("refs/heads/").to_string())
            .unwrap_or(meta.default_branch.clone());
        let mut card = Card {
            owner: self.username.clone(),
            // as its owner typed it, whatever case it was asked in
            name: meta.repo.clone(),
            description: meta.description.clone(),
            topics: meta.topics.clone(),
            default_branch,
            public: meta.public,
            updated: l.refs.keys().filter_map(|r| l.head(r)).map(|(_, t)| t.time as i64).max().unwrap_or(meta.time as i64),
            branches: want.keys().filter(|r| r.starts_with("refs/heads/")).count(),
            tags: want.keys().filter(|r| r.starts_with("refs/tags/")).count(),
            clone_url: format!("commonty://{}/{}", self.username, meta.repo),
            conflicts: conflicts.keys().cloned().collect(),
            language: None,
            commits: 0,
            fork_of: meta.fork_of.as_ref().map(|f| format!("{}/{}", f.username, f.repo)),
            stars: 0,
            coming: None,
        };
        later::shown(&self.dir, &mut card);
        (card, conflicts)
    }

    /// What an action says otherwise than what waits (later.rs), forgotten
    /// before the action waits for anything itself
    pub fn replaced(&self, a: &Action) -> Result<(), String> {
        match a {
            Action::Rename { repo, to, .. } => later::replaced(self, repo, &Later { name: Some(to.clone()), ..Default::default() }),
            Action::Visibility { repo, public, .. } => later::replaced(self, repo, &Later { public: Some(*public), ..Default::default() }),
            Action::Delete { repo, .. } => later::ended(&self.dir, repo),
            _ => Ok(()),
        }
    }

    pub(crate) fn renamed(&self, c: &mut dyn Storage, repo: &str, to: &str, fresh: &Fresh, lose_missing: bool) -> Result<(), String> {
        let m = repo::rename_with(c, repo, to, fresh, lose_missing)?;
        self.forget(repo);
        crate::dispatch::Queue::at(&self.dir).runs().gone(repo);
        Settings::remember(&self.dir, to, m.seq)
    }

    pub(crate) fn moved(&self, c: &mut dyn Storage, repo: &str, public: bool, fresh: &Fresh, lose_missing: bool) -> Result<crate::record::Meta, String> {
        let m = repo::move_to_with(c, repo, public, fresh, lose_missing)?;
        let m = with_id(c, m, fresh);
        Settings::remember(&self.dir, repo, m.seq)?;
        Ok(m)
    }

    pub(crate) fn shown_branch(&self, repo: &str) -> Option<String> {
        self.quick_card(repo).map(|(card, _)| card.default_branch)
    }

    /// Whether this device has no whole copy of it yet
    pub fn cold(&self, repo: &str) -> bool {
        !self.kept(repo).join("packs").exists() || !self.bare(repo).join("HEAD").exists()
    }

    fn first_dir(&self, repo: &str) -> PathBuf {
        self.kept(repo).join("first.git")
    }

    // What the front page draws, from the starts of the packs still to come
    // (early.rs), told each time there is more; until its README is there,
    // or as far as is worth reading twice
    fn first_look(&self, area: &dyn crate::area::Area, repo: &str, l: &Loaded, packs: &[String]) -> Result<(), String> {
        use crate::early::{Start, CUT, MOST};
        let (bare, dir) = (self.bare(repo), self.first_dir(repo));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let git = Ops::at(&dir);
        git.init()?;
        // the small packs are in the copy already
        let objects = std::path::absolute(bare.join("objects")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir.join("objects/info")).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("objects/info/alternates"), format!("{}\n", objects.display())).map_err(|e| e.to_string())?;
        let packs = &packs[..packs.len().min(8)];
        let mut starts = Vec::new();
        for p in packs {
            starts.push(Start::new(area.pack_start(p)?)?);
        }
        let mut to = CUT;
        loop {
            for s in &mut starts {
                s.read_to(to / packs.len())?;
                s.cut(|cut| git.index_pack(cut)).unwrap_or(Ok(()))?;
            }
            if self.look(repo, l)? || to >= MOST || starts.iter().all(Start::whole) {
                return Ok(());
            }
            to *= 2;
        }
    }

    // A large pack fetched whole, and shown on the way: cut where it has
    // come to each time that is twice as far, unless cutting takes longer
    // than it is worth. The newest two cuts are kept: one may be being read
    fn pack_coming(&self, area: &mut dyn crate::area::Area, repo: &str, l: &Loaded, id: &str) -> Result<Vec<u8>, String> {
        use crate::early::{Start, CUT};
        let dir = self.first_dir(repo);
        let packs = || -> Result<BTreeSet<PathBuf>, String> {
            let l = std::fs::read_dir(dir.join("objects/pack")).map_err(|e| e.to_string())?;
            l.map(|e| e.map(|e| e.path()).map_err(|e| e.to_string())).collect()
        };
        let git = Ops::at(&dir);
        let mut start: Option<Start> = None;
        let mut failed = None;
        let mut cuts: Vec<Vec<PathBuf>> = Vec::new();
        let (mut next, mut at, mut took) = (2 * CUT, std::time::Instant::now(), std::time::Duration::ZERO);
        let got = area.pack_in_order(id, &mut |part| {
            let s = match start.as_mut() {
                Some(s) => { s.feed(&part); s }
                None => match Start::of(part) {
                    Ok(s) => start.insert(s),
                    Err(e) => { failed.get_or_insert(e); return }
                },
            };
            if s.came() < next || at.elapsed() < 2 * took {
                return;
            }
            let began = std::time::Instant::now();
            let shown = packs().and_then(|had| {
                s.read_to(s.came())?;
                s.cut(|cut| git.index_pack(cut)).unwrap_or(Ok(()))?;
                cuts.push(packs()?.difference(&had).cloned().collect());
                self.look(repo, l)
            });
            if let Err(e) = shown {
                eprintln!("git: {repo}: what has come of a pack is not shown: {e}");
            }
            if cuts.len() > 2 {
                for old in cuts.remove(0) {
                    let _ = std::fs::remove_file(old); // gone with the folder at the end
                }
            }
            (next, at, took) = (2 * s.came(), std::time::Instant::now(), began.elapsed());
        });
        match (got, failed, start) {
            (Ok(()), None, Some(s)) => Ok(s.bytes()),
            // the usual way, which looks at every box's own
            _ => area.get_pack(id),
        }
    }

    // What has come of a first copy, told to the reads that wait for it;
    // whether its README is there
    fn look(&self, repo: &str, l: &Loaded) -> Result<bool, String> {
        let Some((_, meta)) = l.meta.clone() else { return Ok(true) };
        let dir = self.first_dir(repo);
        let git = Ops::at(&dir);
        let want: BTreeMap<String, String> = l.listing().into_iter().filter(|(_, o)| git.has(o)).collect();
        git.set_refs(&want)?;
        let (mut card, conflicts) = self.plain_card(l, &l.listing().into_iter().collect(), meta);
        let r = Repo::open(&dir).map_err(view)?;
        if r.tree(None, &card.default_branch, "").is_err() {
            return Ok(false);
        }
        if let Some(h) = want.get(&format!("refs/heads/{}", card.default_branch)) {
            let id = gix::ObjectId::from_hex(h.as_bytes()).map_err(|e| e.to_string())?;
            card.commits = r.commit_count(id).unwrap_or(0);
        }
        let b = serde_json::to_vec(&Kept { card: card.clone(), conflicts }).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(&dir, "card.json", &b, None).map_err(|e| e.to_string())?;
        crate::early::more(&self.bare(repo));
        Ok(r.readme(None, &card.default_branch).is_ok())
    }

    /// Marks its first copy as being made, before what makes it has begun:
    /// a read that waits for it (`early`) then waits
    pub fn beginning(&self, repo: &str) -> impl Send + 'static {
        crate::early::begin(self.bare(repo))
    }

    /// A front page's read while the first copy is made, as soon as what has
    /// come can answer it; None when that never could, or the copy is there:
    /// then the read goes the usual way
    pub fn early(&self, a: &Action) -> Option<Result<Value, String>> {
        let repo = front(a)?;
        let bare = self.bare(repo);
        loop {
            let seen = crate::early::stage(&bare)?;
            // a lock ends the wait
            self.cards(|_| ())?;
            if seen > 0 {
                let dir = self.first_dir(repo);
                let kept = commonty_storage::kept::read(&dir.join("card.json")).ok().flatten().and_then(|b| serde_json::from_slice::<Kept>(&b).ok());
                // with commits missing, who changed a file last is not known
                let kept = kept.filter(|k| k.card.commits > 0 || !matches!(a, Action::Last { .. }));
                let said = kept.and_then(|k| match a {
                    // those known so far, and that there are more
                    Action::Paths { reference, .. } => {
                        let (paths, more) = Repo::open(&dir).ok()?.paths_here(reference.as_deref(), &k.card.default_branch).ok()?;
                        Some(if more { serde_json::json!({ "paths": paths, "more": true }) } else { serde_json::json!(paths) })
                    }
                    _ => self.read_from(a, repo, &dir, &k.card, &k.conflicts, &Default::default()).ok(),
                });
                // an image that cannot be read may have files still to come
                let said = said.filter(|v| !matches!(a, Action::Images { .. }) || v["images"].as_array().is_some_and(|l| l.iter().all(|i| i.get("error").is_none())));
                if let Some(v) = said {
                    return Some(Ok(v));
                }
            }
            crate::early::wait(&bare, seen);
        }
    }

    // a repository's card for the list, before this device has its copy
    fn listed_card(&self, c: &mut dyn Storage, m: &crate::record::Meta) -> Card {
        let (owner, signers, kept) = (c.owner(), c.signers(), self.kept(&m.repo));
        let mut area = repo::area(c, &m.repo, m.public);
        let l = Loaded::load_seen(area.as_mut(), &owner, &m.repo, &signers, Some(&kept)).with_kept(&kept, &owner, &m.repo, &signers);
        self.plain_card(&l, &l.listing().into_iter().collect(), m.clone()).0
    }

    pub fn run(&self, c: &mut dyn Storage, a: Action) -> Result<Value, String> {
        // no copy is taken away while it is read (mirrors.rs)
        let _use = crate::mirrors::using();
        self.replaced(&a)?;
        // written in someone else's repository: replies there are heard
        let wrote_in = match &a {
            Action::NewIssue { owner: Some(o), repo, .. }
            | Action::Comment { owner: Some(o), repo, .. }
            | Action::LineComment { owner: Some(o), repo, .. }
            | Action::Review { owner: Some(o), repo, .. }
            | Action::SetIssue { owner: Some(o), repo, .. } => Some((o.clone(), repo.clone())),
            _ => None,
        };
        let out = self.run_one(c, a);
        if let (Ok(_), Some((o, r))) = (&out, wrote_in) {
            crate::notify::took_part(self, &o, &r);
        }
        out
    }

    fn run_one(&self, c: &mut dyn Storage, a: Action) -> Result<Value, String> {
        let open = |repo: &str| Repo::open(&self.bare(repo)).map_err(view);
        match a {
            Action::Repos | Action::Refresh { repo: None } => {
                let fresh = matches!(a, Action::Refresh { .. });
                let repos = self.dir.join("repos");
                let (forgets, whole) = {
                    let l = LISTED.lock().unwrap_or_else(|e| e.into_inner());
                    (l.0, l.1.contains(&repos))
                };
                // a lock or restart since the list was last read whole: the
                // last complete list, kept on the device, answers at once (never
                // a few copies opened since, never a wait on the boxes); the
                // window's fresh look behind it reads the list again. Only a
                // device that never read its list whole waits for it, once
                if !fresh && !whole {
                    if let Some(saved) = self.saved_cards() {
                        return to_json(saved);
                    }
                }
                let mut cards: Vec<Card> = if fresh || !whole {
                    Vec::new()
                } else {
                    // the cards of the copies this app has, at once
                    self.cards(|m| m.iter().filter(|(d, _)| d.parent() == Some(repos.as_path())).map(|(_, (card, _, _))| card.clone()).collect()).unwrap_or_default()
                };
                if cards.is_empty() {
                    let listed = repo::list_seen(c, Some(&self.dir.join("kept")));
                    let mut cold = false;
                    for m in &listed {
                        // one with no copy here yet is listed by its records:
                        // its first copy, long for a large one, is made behind
                        // the list (`uncopied`), or as it is opened
                        if self.cold(&m.repo) {
                            cold = true;
                            cards.push(self.listed_card(c, m));
                            continue;
                        }
                        let got = if fresh { self.mirror(c, &m.repo) } else { self.known(c, &m.repo) };
                        if let Ok((card, _)) = got {
                            cards.push(card);
                        }
                    }
                    // a repository gone since (deleted on another device) leaves the list
                    let names: BTreeSet<PathBuf> = listed.iter().map(|m| self.bare(&m.repo)).collect();
                    self.cards(|m| m.retain(|d, _| d.parent() != Some(repos.as_path()) || names.contains(d)));
                    // every one read: the cards are the whole list from now on
                    if cold {
                        // nor are the copies here the whole list any more
                        LISTED.lock().unwrap_or_else(|e| e.into_inner()).1.remove(&repos);
                        sort(&mut cards);
                        if fresh {
                            self.order_all(c)?;
                            self.keep_cards(&cards);
                        }
                        return to_json(cards);
                    }
                    if cards.len() == listed.len() {
                        let mut l = LISTED.lock().unwrap_or_else(|e| e.into_inner());
                        if l.0 == forgets {
                            l.1.insert(repos.clone());
                        }
                    }
                }
                sort(&mut cards);
                if fresh {
                    self.order_all(c)?;
                }
                // not over the list of a fresh look that found more meanwhile
                let l = LISTED.lock().unwrap_or_else(|e| e.into_inner());
                if fresh || !whole || l.1.contains(&repos) {
                    self.keep_cards(&cards);
                }
                drop(l);
                to_json(cards)
            }
            Action::Repo { repo } => to_json(self.known(c, &repo)?.0),
            Action::Refresh { repo: Some(repo) } => {
                // read beside a sync, the rest is the device's to do behind
                // the answer (`tidy`): it asks the boxes
                if !c.renews() {
                    repo::retry_purges(c, &|r| Settings::seen(&self.dir, r));
                }
                let card = self.mirror(c, &repo)?.0;
                if !c.renews() {
                    self.catch_up(c, &repo, card.public)?;
                }
                to_json(card)
            }
            Action::Branches { repo } => self.refs(c, &repo, "refs/heads/"),
            Action::Tags { repo } => self.refs(c, &repo, "refs/tags/"),
            Action::Tree { repo, reference, path } => self.read_copy(c, &repo, &|card, _| {
                to_json(open(&repo)?.tree(reference.as_deref(), &card.default_branch, path.as_deref().unwrap_or("")).map_err(view)?)
            }),
            Action::Blob { repo, reference, path } => self.read_copy(c, &repo, &|card, _| {
                to_json(open(&repo)?.blob(reference.as_deref(), &card.default_branch, &path).map_err(view)?)
            }),
            Action::Bytes { repo, reference, path, from, shapes } => {
                self.piece(self.piece_of(&repo, &reference, &path, shapes), from, || {
                    if !shapes {
                        return self.whole(c, &repo, reference.as_deref(), &path);
                    }
                    // all of them of one commit, whatever is pushed meanwhile
                    let at = self.read_copy(c, &repo, &|card, _| to_json(open(&repo)?.beside(reference.as_deref(), &card.default_branch).map_err(view)?.commit))?;
                    let at = at.as_str().ok_or(NO_FILE)?;
                    let file = self.whole(c, &repo, Some(at), &path)?;
                    let copy = open(&repo)?;
                    let all = copy.beside(Some(at), "").map_err(view)?;
                    self.drawn(&path, file, &mut |p| match all.get(p, MOST_SHOWN).map_err(view)? {
                        Some(b) if commonty_git_core::lfs::pointer(&b).is_some() => self.whole(c, &repo, Some(at), p).map(Some),
                        b => Ok(b),
                    })
                })
            }
            Action::Commits { repo, reference, path, limit, after } => self.read_copy(c, &repo, &|card, _| {
                to_json(
                    open(&repo)?
                        .commits(reference.as_deref(), &card.default_branch, path.as_deref().unwrap_or(""), limit, after.as_deref())
                        .map_err(view)?,
                )
            }),
            Action::Commit { repo, id } => self.read_copy(c, &repo, &|_, _| to_json(open(&repo)?.commit_diff(&id).map_err(view)?)),
            Action::Archive { repo, reference, format } => self.read_copy(c, &repo, &|card, _| archive(&self.bare(&repo), card, reference.as_deref(), &format, &downloads_dir()?)),
            Action::Readme { repo, reference } => self.read_copy(c, &repo, &|card, _| {
                to_json(open(&repo)?.readme(reference.as_deref(), &card.default_branch).map_err(view)?)
            }),
            Action::Search { q, page } => {
                let ix = Index::load(&self.dir.join("index"));
                to_json(ix.repos(&q, page.unwrap_or(1), repo::now() as i64))
            }
            Action::SearchCode { q, page, repo } => {
                let ix = Index::load(&self.dir.join("index"));
                let q = match repo {
                    Some(r) if commonty_git_core::name::repo_ok(r.as_bytes()) => format!("{q} repo:{r}"),
                    _ => q,
                };
                let opener = |_: &str, r: &str| Repo::open(&self.bare(r)).ok();
                to_json(ix.code(&q, page.unwrap_or(1), &opener))
            }
            Action::Describe { repo, description, topics, default_branch } => {
                let what = Later { description: description.clone(), topics: topics.clone(), default_branch: default_branch.clone(), ..Default::default() };
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                if later::keep(c, self, &repo, what)? {
                    return to_json(self.mirror(c, &repo)?.0);
                }
                let m = repo::describe(c, &repo, description, topics, default_branch, &fresh)?;
                Settings::remember(&self.dir, &repo, m.seq)?;
                to_json(self.mirror(c, &repo)?.0)
            }
            Action::Last { repo, reference, path } => self.read_copy(c, &repo, &|card, _| {
                to_json(open(&repo)?.last(reference.as_deref(), &card.default_branch, path.as_deref().unwrap_or("")).map_err(view)?)
            }),
            Action::Paths { repo, reference } => self.read_copy(c, &repo, &|card, _| {
                to_json(open(&repo)?.paths(reference.as_deref(), &card.default_branch).map_err(view)?)
            }),
            // a change here dropped the kept list: read again, as Git's home does
            Action::Activity => {
                let cards = match self.saved_cards() {
                    Some(cards) => cards,
                    None => serde_json::from_value(self.run(c, Action::Repos)?).map_err(|e| e.to_string())?,
                };
                Ok(self.activity(&cards))
            }
            Action::About { repo, reference } => self.read_copy(c, &repo, &|card, _| {
                crate::about::about(&self.bare(&repo), &self.kept(&repo), reference.as_deref(), &card.default_branch)
            }),
            Action::Create { repo, description, public } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                let m = repo::create(c, &repo, &self.username, &description, public, &fresh)?;
                let m = with_id(c, m, &fresh);
                Settings::remember(&self.dir, &repo, m.seq)?;
                to_json(self.mirror(c, &repo)?.0)
            }
            Action::Rename { repo, to, lose_missing } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                if later::keep(c, self, &repo, Later { name: Some(to.clone()), ..Default::default() })? {
                    return to_json(self.mirror(c, &repo)?.0);
                }
                self.renamed(c, &repo, &to, &fresh, lose_missing)?;
                to_json(self.mirror(c, &to)?.0)
            }
            Action::Delete { repo, both } => {
                // filed under its id, which no later repository of the name has.
                // Not inside `delete`: a rename deletes the old name too
                let rid = repo::locate(c, &repo).0.and_then(|(_, m)| m.rid);
                let deleted = repo::delete_with(c, &repo, both)?;
                self.forget(&repo);
                if let Some(rid) = rid {
                    if let Err(e) = crate::environments::forget(c, &rid) {
                        eprintln!("git {repo}: its environments are not removed: {e}");
                    }
                }
                crate::dispatch::Queue::at(&self.dir).runs().gone(&repo);
                Index::forget(&self.username, &repo, &self.dir.join("index"));
                Ok(json!({ "waiting": deleted.waiting, "boxes": c.boxes().len(), "finished": deleted.finished }))
            }
            Action::DeleteEarlier { repo } => {
                let deleted = repo::delete_earlier(c, &repo)?;
                Ok(json!({ "waiting": deleted.waiting, "boxes": c.boxes().len(), "finished": deleted.finished }))
            }
            Action::NewBranch { repo, name, from } => self.branch(c, &repo, &name, Some(&from)),
            Action::DeleteBranch { repo, name } => self.branch(c, &repo, &name, None),
            Action::Public { path, query } => self.public(&path, &query),
            Action::PublicSave { .. } => Err("only the app's window saves this".into()),
            Action::Records { ids } => crate::records::read(c, self, &ids),
            Action::Identify { repo } => {
                let h = crate::collabapp::held(c, self, &self.username, &repo, true)?.ok_or("no such repository")?;
                Ok(json!({ "id": crate::record::hex(&h.rid) }))
            }
            Action::Issues { owner, repo, kind, state } => {
                let owner = owner.unwrap_or_else(|| self.username.clone());
                match crate::collabapp::held(c, self, &owner, &repo, false)? {
                    Some(h) => {
                        let names = crate::collabapp::names(c, self, Some(&h));
                        Ok(crate::collabapp::list(&h, kind.as_deref().unwrap_or("issue"), state.as_deref().unwrap_or("open"), &names))
                    }
                    None => Ok(json!({ "open": 0, "closed": 0, "items": [] })),
                }
            }
            Action::Issue { owner, repo, number } => {
                let owner = owner.unwrap_or_else(|| self.username.clone());
                let mut h = crate::collabapp::held(c, self, &owner, &repo, false)?.ok_or("no such issue or pull request")?;
                // a pull request whose branch moved gets its new revision
                // (the author's own fork's, too, on the original's page)
                if !cfg!(any(target_os = "android", target_os = "ios")) && crate::collabapp::revise(c, self, &h, &repo, number).unwrap_or(false) {
                    h = crate::collabapp::held(c, self, &owner, &repo, false)?.ok_or("no such issue or pull request")?;
                }
                let names = crate::collabapp::names(c, self, Some(&h));
                crate::collabapp::thread(c, self, &h, &repo, number, &names)
            }
            Action::NewIssue { owner, repo, title, body } => {
                let owner = owner.unwrap_or_else(|| self.username.clone());
                let h = crate::collabapp::held(c, self, &owner, &repo, true)?.ok_or("this repository takes no issues yet")?;
                h.writable()?;
                let counter = self.counter.clone().ok_or("this app cannot reach the number counter")?;
                let me = c.owner();
                let op = crate::talk::numbered(counter.as_ref(), &h.rid, &me, commonty_git_core::collab::Kind::Issue, title.trim(), &body, None)?;
                let n = op.number;
                crate::collabapp::write(c, &h, &repo, &[commonty_git_core::collab::Body::Open(op)])?;
                Ok(json!({ "number": n }))
            }
            Action::NewForkPull { repo, title, body, base, head, draft } => self.fork_pull(c, &repo, &title, &body, &base, &head, draft),
            Action::NewPull { repo, title, body, base, head, draft } => {
                let h = crate::collabapp::held(c, self, &self.username.clone(), &repo, true)?.ok_or("no such repository")?;
                let (l, _) = self.fill(c, &repo)?;
                let git = Git::at(&self.bare(&repo));
                let base_tip = l.target(&format!("refs/heads/{base}")).ok_or("no such base branch")?;
                let head_tip = l.target(&format!("refs/heads/{head}")).ok_or("no such branch")?;
                if base == head || base_tip == head_tip {
                    return Err("there is nothing to compare: the branches are the same".into());
                }
                let counter = self.counter.clone().ok_or("this app cannot reach the number counter")?;
                let me = c.owner();
                let pr = commonty_git_core::collab::Head { base: base.clone().into_bytes(), branch: head.clone().into_bytes(), fork: None, draft };
                let op = crate::talk::numbered(counter.as_ref(), &h.rid, &me, commonty_git_core::collab::Kind::Pull, title.trim(), &body, Some(pr))?;
                let n = op.number;
                let patch = crate::collabapp::patch_id(&git, &base_tip, &head_tip)?;
                let hexb = |s: &str| (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect::<Vec<u8>>();
                let rev = commonty_git_core::collab::Body::Revision { thread: n, n: 1, head: hexb(&head_tip), base: hexb(&base_tip), patch };
                crate::collabapp::write(c, &h, &repo, &[commonty_git_core::collab::Body::Open(op), rev])?;
                Ok(json!({ "number": n }))
            }
            Action::Comment { owner, repo, number, text } => {
                let owner = owner.unwrap_or_else(|| self.username.clone());
                let h = crate::collabapp::held(c, self, &owner, &repo, false)?.ok_or("no such issue or pull request")?;
                let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such issue or pull request")?;
                if t.locked != 0 && !h.mine {
                    return Err("this conversation is locked".into());
                }
                crate::collabapp::write(c, &h, &repo, &[commonty_git_core::collab::Body::Comment { thread: number, text: text.into_bytes() }])?;
                Ok(Value::Null)
            }
            Action::LineComment { owner, repo, number, path, line, start, old, text, reply } => {
                use commonty_git_core::collab::{Body, Place};
                let owner = owner.unwrap_or_else(|| self.username.clone());
                let h = crate::collabapp::held(c, self, &owner, &repo, false)?.ok_or("no such pull request")?;
                let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?;
                if t.locked != 0 && !h.mine {
                    return Err("this conversation is locked".into());
                }
                let rev = t.revisions.len() as u64;
                if rev == 0 {
                    return Err("not a pull request with a revision".into());
                }
                let (at, reply) = match reply {
                    Some(id) => (None, Some(crate::collabapp::ref_of(&id)?)),
                    None => (Some(Place { path: path.into_bytes(), line, start: start.unwrap_or(line), new_side: !old }), None),
                };
                if reply.is_some_and(|r| !t.comments.iter().any(|c| c.at == r && c.line.is_some())) {
                    return Err("no such conversation on a line".into());
                }
                let body = Body::Line { thread: number, rev, at, reply, text: text.into_bytes() };
                if !body.shape_ok() {
                    return Err("not a comment on a line: the line range or text is not one it takes".into());
                }
                crate::collabapp::write(c, &h, &repo, &[body])?;
                Ok(Value::Null)
            }
            Action::PullDiff { repo, number } => {
                let h = crate::collabapp::held(c, self, &self.username.clone(), &repo, false)?.ok_or("no such pull request")?;
                let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?;
                let rev = t.revisions.last().ok_or("not a pull request with a revision")?;
                self.fill(c, &repo)?;
                let out = Git::at(&self.bare(&repo))
                    .cmd()
                    .args(["diff", "--no-color", "--no-ext-diff", "--no-textconv", &format!("{}...{}", crate::record::hex(&rev.base), crate::record::hex(&rev.head))])
                    .output()
                    .map_err(|e| format!("git: {e}"))?;
                if !out.status.success() {
                    return Err(format!("git diff: {}", String::from_utf8_lossy(&out.stderr).trim()));
                }
                const MOST: usize = 4 << 20;
                // the same change file by file, as a commit's page has it
                let (base, head) = (crate::record::hex(&rev.base), crate::record::hex(&rev.head));
                let from = Git::at(&self.bare(&repo)).cmd().args(["merge-base", &base, &head]).output().map_err(|e| format!("git: {e}"))?;
                let from = String::from_utf8_lossy(&from.stdout).trim().to_string();
                let (files, more) = Repo::open(&self.bare(&repo)).and_then(|r| r.between(&from, &head)).map_err(view)?;
                Ok(json!({
                    "from": from,
                    "head": head,
                    "files": files,
                    "more": more,
                    "rev": rev.n,
                    "diff": String::from_utf8_lossy(&out.stdout[..out.stdout.len().min(MOST)]),
                    "truncated": out.stdout.len() > MOST,
                }))
            }
            Action::SetIssue { owner, repo, number, field, key, value } => {
                use commonty_git_core::collab::Field;
                let owner = owner.unwrap_or_else(|| self.username.clone());
                let h = crate::collabapp::held(c, self, &owner, &repo, number == 0)?.ok_or("no such issue or pull request")?;
                let me = c.owner();
                let (f, k, v) = match field.as_str() {
                    "state" => (Field::State, vec![], vec![match value.as_str() { "open" => 0, "done" => 1, "notPlanned" => 2, "duplicate" => 3, _ => return Err("a state is open, done, notPlanned or duplicate".into()) }]),
                    "title" => (Field::Title, vec![], value.into_bytes()),
                    "body" => (Field::Body, vec![], value.into_bytes()),
                    "label" => (Field::Label, key.into_bytes(), vec![(value == "on") as u8]),
                    "lock" => (Field::Locked, vec![], vec![(value == "on") as u8]),
                    "draft" => (Field::Draft, vec![], vec![(value == "on") as u8]),
                    "labelDef" => (Field::LabelDef, key.into_bytes(), {
                        let mut v = vec![0x6e, 0x75, 0x8e];
                        v.extend(value.into_bytes());
                        v
                    }),
                    "edit" | "hide" | "delete" | "resolve" => {
                        let target = crate::collabapp::ref_of(&key)?;
                        let k = commonty_git_core::collab::key_of(&target);
                        match field.as_str() {
                            "edit" => (Field::Edit, k, value.into_bytes()),
                            "hide" => (Field::Hidden, k, vec![1]),
                            "delete" => (Field::Hidden, k, vec![2]),
                            _ => (Field::Resolved, k, vec![1]),
                        }
                    }
                    _ => return Err("not something this changes".into()),
                };
                let b = crate::collabapp::set(&h, number, f, k, v, &me)?;
                crate::collabapp::write(c, &h, &repo, &[b])?;
                Ok(Value::Null)
            }
            Action::Review { owner, repo, number, verdict, text } => {
                let owner = owner.unwrap_or_else(|| self.username.clone());
                let h = crate::collabapp::held(c, self, &owner, &repo, false)?.ok_or("no such pull request")?;
                let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?;
                let rev = t.revisions.len() as u64;
                if rev == 0 {
                    return Err("not a pull request with a revision".into());
                }
                if t.author == c.owner() {
                    return Err("you cannot review your own pull request".into());
                }
                let v = crate::collabapp::verdict(&verdict)?;
                crate::collabapp::write(c, &h, &repo, &[commonty_git_core::collab::Body::Review { thread: number, rev, verdict: v, text: text.into_bytes() }])?;
                Ok(Value::Null)
            }
            Action::Merge { repo, number, method } => {
                let h = crate::collabapp::held(c, self, &self.username.clone(), &repo, false)?.ok_or("no such pull request")?;
                let m = crate::collabapp::method(&method)?;
                crate::collabapp::merge(c, self, &h, &repo, number, m)
            }
            Action::Queue { repo, number, on } => crate::queue::set_queued(c, self, &repo, number, on),
            Action::QueuePass { repo } => crate::queue::run(c, self, &repo),
            Action::QueueSetting { repo, depth, checks } => crate::queue::set_depth(c, self, &repo, depth, &checks),
            Action::Rulesets { repo } => crate::rulesets::list(c, self, &repo),
            Action::RulesetSave { repo, set } => crate::rulesets::save(c, self, &repo, &set),
            Action::RulesetDelete { repo, name } => crate::rulesets::delete(c, self, &repo, &name),
            Action::Fork { owner, repo, name } => self.fork(c, &owner, &repo, name),
            Action::Notifications { most } => Ok(crate::notify::list(c, self, most.unwrap_or(100).min(500))),
            Action::NotificationsRead { upto } => crate::notify::read_up_to(self, upto).map(|_| Value::Null),
            Action::Watch { owner, repo, level } => {
                let owner = owner.unwrap_or_else(|| self.username.clone());
                if let Some(l) = level {
                    let w: crate::notify::Watch = serde_json::from_value(json!(l)).map_err(|_| "watch all, participating or ignore".to_string())?;
                    crate::notify::set_watch(self, &owner, &repo, w)?;
                }
                Ok(json!({ "level": crate::notify::watch_of(self, &owner, &repo) }))
            }
            Action::Star { owner, repo, on } => {
                let owner = owner.unwrap_or_else(|| self.username.clone());
                crate::stars::star(c, self, &owner, &repo, on)
            }
            Action::Stars { show, tell } => {
                if let Some(s) = show {
                    crate::stars::list_shown(c, self, s)?;
                }
                if let Some(t) = tell {
                    crate::notify::set_stars(self, t)?;
                }
                let names: Vec<Value> = crate::stars::mine(c).into_iter().map(|(o, r)| json!({ "owner": o, "name": r })).collect();
                Ok(json!({ "shown": !crate::stars::hidden(c), "tell": crate::notify::stars_told(self), "left": crate::stars::left(self)?.len(), "repos": names }))
            }
            Action::Revise { repo, number } => {
                let h = crate::collabapp::held(c, self, &self.username.clone(), &repo, false)?.ok_or("no such pull request")?;
                Ok(json!({ "revised": crate::collabapp::revise(c, self, &h, &repo, number)? }))
            }
            Action::Runs { repo } => {
                let runs = crate::ci::runs(c, &repo)?;
                let mut list: Vec<Value> = runs
                    .values()
                    .filter(|r| !r.deleted)
                    .map(|r| {
                        serde_json::json!({
                            "run": r.run, "commit": r.commit, "workflow": r.workflow, "job": r.job,
                            "conclusion": r.conclusion, "started": r.started, "finished": r.finished,
                            "outputs": r.outputs.iter().map(|o| serde_json::json!({
                                "name": o.name, "size": o.size,
                                "kind": if o.kind == crate::record::OutputKind::Log { "log" } else { "artifact" },
                            })).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                list.sort_by_key(|r| std::cmp::Reverse(r["started"].as_u64().unwrap_or(0)));
                // first the runs still going, as the command line's list has them
                let mut going = crate::runs::cards(&self.dir, &repo);
                going.append(&mut list);
                Ok(Value::Array(going))
            }
            Action::Workflows { repo, reference } => crate::manual::workflows(c, self, &repo, reference.as_deref()),
            Action::RunWorkflow { repo, workflow, reference, inputs } => crate::manual::start(c, self, &repo, &workflow, reference.as_deref(), &inputs),
            Action::RunDelete { repo, run } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                crate::ci::delete(c, &repo, &run, &fresh)?;
                Ok(Value::Null)
            }
            Action::RunSave { repo, run, name } => {
                let dest = downloads(&name)?;
                crate::ci::read(c, &repo, &run, &name, &dest)?;
                Ok(serde_json::json!({ "path": dest }))
            }
            Action::RunSummary { repo, run } => {
                let dest = self.dir.join(format!("summary-{}.tmp", std::process::id()));
                let read = crate::ci::read(c, &repo, &run, "summary.md", &dest);
                let text = read.and_then(|_| {
                    use std::io::Read as _;
                    let mut text = Vec::new();
                    let file = std::fs::File::open(&dest).map_err(|e| e.to_string())?;
                    file.take(MOST_SUMMARY).read_to_end(&mut text).map_err(|e| e.to_string())?;
                    Ok(String::from_utf8_lossy(&text).into_owned())
                });
                let _ = std::fs::remove_file(&dest);
                Ok(serde_json::json!({ "text": text? }))
            }
            Action::Secrets { repo } => to_json(crate::secrets::list(c, &repo)?),
            Action::SecretSet { repo, name, value, branches, workflows, environment } => {
                let value = zeroize::Zeroizing::new(value);
                match environment {
                    None => crate::secrets::set(c, &repo, &name, &value, &branches, &workflows, repo::now())?,
                    Some(e) => crate::secrets::set_in(c, &repo, &e, &name, &value, repo::now())?,
                }
                Ok(Value::Null)
            }
            Action::SecretDelete { repo, name, environment } => {
                match environment {
                    None => crate::secrets::delete(c, &repo, &name)?,
                    Some(e) => crate::secrets::delete_in(c, &repo, &e, &name)?,
                }
                Ok(Value::Null)
            }
            Action::Environments { repo } => {
                let mut all = Vec::new();
                for e in crate::environments::list(c, &repo)? {
                    let secrets: Vec<String> = crate::secrets::list_in(c, &repo, &e.name)?.into_iter().map(|s| s.name).collect();
                    all.push(json!({ "name": e.name, "branches": e.branches, "approve": e.approve, "secrets": secrets }));
                }
                Ok(Value::Array(all))
            }
            Action::EnvironmentSet { repo, name, branches, approve } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                crate::environments::set(c, &repo, crate::environments::Environment { name, branches, approve }, &fresh)?;
                Ok(Value::Null)
            }
            Action::EnvironmentDelete { repo, name } => {
                crate::environments::delete(c, &repo, &name)?;
                Ok(Value::Null)
            }
            Action::EnvironmentWaiting { repo } => to_json(crate::environments::waiting(c, &crate::dispatch::Queue::at(&self.dir), &repo)?),
            Action::EnvironmentApprove { repo, run, environment } => {
                crate::environments::approve(c, &crate::dispatch::Queue::at(&self.dir), &repo, &run, &environment)?;
                Ok(Value::Null)
            }
            Action::OnFailure { repo, choice } => {
                if let Some(choice) = &choice {
                    crate::secrets::set_on_failure(c, &repo, crate::secrets::choice(choice))?;
                }
                Ok(json!({ "onFailure": crate::secrets::on_failure(c, &repo) }))
            }
            Action::Releases { repo } => to_json(crate::releases::list(c, &repo)?),
            Action::ReleaseNew { repo, tag, name, notes, prerelease, draft } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                let keep = crate::releases::list(c, &repo)?.into_iter().find(|r| r.tag == tag).map(|r| r.assets).unwrap_or_default();
                let r = crate::releases::publish(
                    c,
                    &repo,
                    crate::releases::New { name: if name.is_empty() { tag.clone() } else { name }, tag, notes, draft, prerelease, assets: keep, now: repo::now() },
                    &fresh,
                )?;
                to_json(r)
            }
            Action::ReleaseAdd { repo, tag, files, mut stored } => {
                for (name, path) in &files {
                    stored.push(crate::releases::upload_to(c, &repo, &tag, name, path)?);
                }
                if stored.is_empty() {
                    return Err("only the app's window adds files".into());
                }
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                to_json(crate::releases::add(c, &repo, &tag, stored, repo::now(), &fresh)?)
            }
            Action::ReleaseRemove { repo, tag, name } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                to_json(crate::releases::remove(c, &repo, &tag, &name, repo::now(), &fresh)?)
            }
            Action::ReleaseDelete { repo, tag } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                crate::releases::delete(c, &repo, &tag, &fresh)?;
                Ok(Value::Null)
            }
            Action::ReleaseSave { repo, tag, name } => {
                let dest = downloads(&name)?;
                crate::releases::asset(c, &repo, &tag, &name, &dest)?;
                Ok(serde_json::json!({ "path": dest }))
            }
            Action::Packages { repo } => to_json(crate::packages::list(c, &repo)?),
            Action::Images { repo, reference } => self.read_copy(c, &repo, &|card, _| images_in(&self.bare(&repo), reference.as_deref(), &card.default_branch))
            .map(|mut found| {
                // the library entries made from this repository's files, and
                // whether the branch shown has moved past their pin
                let id = format!("{}/{repo}", self.username);
                let mine: Vec<Value> = crate::images::entries(c, &self.username)
                    .iter()
                    .filter(|e| !e.deleted && matches!(&e.source, commonty_ci_workflow::library::Source::Git { repo: r, .. } if *r == id))
                    .map(crate::images::shown)
                    .collect();
                found["entries"] = Value::Array(mine);
                found
            }),
            Action::Left { .. } => Err("only the app answers this".into()),
            Action::Library => {
                let all = crate::images::usable(c, &self.username);
                Ok(serde_json::json!({ "images": all.iter().map(crate::images::shown).collect::<Vec<_>>() }))
            }
            Action::LibraryPicker => to_json(commonty_ci_workflow::library::picker(
                &crate::images::usable(c, &self.username),
                commonty_ci_workflow::library::FLEET_NIXOS,
            )),
            Action::LibraryAdd { repo, path, reference, follow, visibility } => {
                let (card, _) = self.known(c, &repo)?;
                let bare = self.bare(&repo);
                let commit = crate::images::commit_of(&bare, &reference)?;
                let e = crate::images::add_git(c, &self.username, &bare, &repo, card.public, &path, &commit, follow, visibility, repo::now())?;
                Ok(crate::images::shown(&e))
            }
            Action::LibraryUpdate { name, reference } => {
                let e = crate::images::entries(c, &self.username).into_iter().find(|e| e.name == name && !e.deleted).ok_or("no such image")?;
                let commonty_ci_workflow::library::Source::Git { repo: full, follow, .. } = &e.source else {
                    return Err("only an image from Git is updated from a commit".into());
                };
                let repo = full.split_once('/').map(|(_, r)| r.to_string()).ok_or("not a repository")?;
                let (card, _) = self.mirror(c, &repo)?;
                let bare = self.bare(&repo);
                let at = reference.or(follow.clone()).unwrap_or(card.default_branch.clone());
                let commit = crate::images::commit_of(&bare, &at)?;
                Ok(crate::images::shown(&crate::images::update_git(c, &self.username, &name, &bare, card.public, &commit, repo::now())?))
            }
            Action::LibrarySave { definition, visibility, note } => {
                Ok(crate::images::shown(&crate::images::save(c, &self.username, &definition, visibility, &note, repo::now())?))
            }
            Action::LibraryChange { name, change } => {
                Ok(crate::images::shown(&crate::images::change(c, &self.username, &name, &change, false)?))
            }
            Action::LibraryDefinition { id, version } => {
                if let Some(f) = commonty_ci_workflow::library::FLEET.iter().find(|(n, _)| format!("{}/{n}", commonty_ci_workflow::library::FLEET_OWNER) == id) {
                    return Ok(serde_json::json!({ "definition": f.1 }));
                }
                let e = crate::images::entries(c, &self.username).into_iter().find(|e| e.id() == id).ok_or("no such image")?;
                let v = e.versions.iter().find(|v| v.n == version).ok_or("no such version")?;
                let b = crate::images::bundle(c, &v.definition)?;
                Ok(serde_json::json!({ "definition": b.definition, "files": b.files.keys().collect::<Vec<_>>() }))
            }
            Action::PackageDelete { repo, kind, name, version } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                crate::packages::delete(c, &repo, &kind, &name, &version, &fresh)?;
                Ok(Value::Null)
            }
            Action::PackageSave { repo, kind, name, version, file } => {
                let dest = downloads(&file)?;
                crate::packages::file(c, &repo, &kind, &name, &version, &file, &dest)?;
                Ok(serde_json::json!({ "path": dest }))
            }
            Action::Caches { repo } => to_json(crate::caches::list(c, &repo)?),
            Action::CacheDelete { repo, key } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                let n = crate::caches::delete(c, &repo, &|e| key.as_ref().is_none_or(|k| &e.key == k), &fresh)?;
                Ok(serde_json::json!({ "deleted": n }))
            }
            Action::Actions { repo } => to_json(json!({ "pins": crate::actions::list(c, &repo)?, "core": crate::actions::core() })),
            Action::ActionUpdates { repo } => to_json(crate::actions::updates(c, self, &repo)?),
            Action::ActionUpdate { repo, uses, to } => to_json(crate::actions::take(c, self, &repo, &uses, &to)?),
            Action::ActionAdd { repo, uses } => to_json(crate::actions::add(c, self, &repo, &uses)?),
            Action::Visibility { repo, public, lose_missing } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo)?);
                if later::keep(c, self, &repo, Later { public: Some(public), ..Default::default() })? {
                    return to_json(self.mirror(c, &repo)?.0);
                }
                self.moved(c, &repo, public, &fresh, lose_missing)?;
                to_json(self.mirror(c, &repo)?.0)
            }
        }
    }

    // a branch made or deleted: a signed tip record, as a push writes one
    // A pull request from this member's fork into its original: the records
    // go into the original's talk as any member's do; its first revision is
    // the fork's branch against the original's base as the site serves it
    #[allow(clippy::too_many_arguments)]
    fn fork_pull(&self, c: &mut dyn Storage, fork: &str, title: &str, body: &str, base: &str, head: &str, draft: bool) -> Result<Value, String> {
        use commonty_git_core::collab::{Body, Head, Kind};
        let (meta, _) = repo::locate(c, fork);
        let (_, m) = meta.ok_or("no such repository")?;
        let from = m.fork_of.ok_or("this repository is not a fork")?;
        let (l, _) = self.fill(c, fork)?;
        let head_tip = l.target(&format!("refs/heads/{head}")).ok_or("no such branch")?;
        let h = crate::collabapp::held(c, self, &from.username, &from.repo, false)?.ok_or("the original takes no pull requests yet")?;
        h.writable()?;
        if h.owner != from.owner {
            return Err("the original's owner is not the one this fork names".into());
        }
        let git = Git::at(&self.bare(fork));
        let base_tip = crate::collabapp::fetch_branch(self, &git, &from.username, &from.repo, base, "refs/forking/base")?;
        if base_tip == head_tip {
            return Err("there is nothing to compare: the branches are the same".into());
        }
        let counter = self.counter.clone().ok_or("this app cannot reach the number counter")?;
        let me = c.owner();
        let pr = Head { base: base.as_bytes().to_vec(), branch: head.as_bytes().to_vec(), fork: Some((me, m.repo.clone().into_bytes())), draft };
        let op = crate::talk::numbered(counter.as_ref(), &h.rid, &me, Kind::Pull, title.trim(), body, Some(pr))?;
        let n = op.number;
        let patch = crate::collabapp::patch_id(&git, &base_tip, &head_tip)?;
        let hexb = |s: &str| (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect::<Vec<u8>>();
        let rev = Body::Revision { thread: n, n: 1, head: hexb(&head_tip), base: hexb(&base_tip), patch };
        crate::collabapp::write(c, &h, &from.repo, &[Body::Open(op), rev])?;
        crate::notify::took_part(self, &from.username, &from.repo);
        Ok(json!({ "number": n, "owner": from.username, "repo": from.repo }))
    }

    // A fork: the original is another member's, public on the site, and
    // its owner's key is the one the names log gives (never the site's
    // word). The fork's record names it; its branches are the original's as
    // they are now, fetched over HTTPS and pushed as this member's own
    fn fork(&self, c: &mut dyn Storage, owner: &str, repo: &str, name: Option<String>) -> Result<Value, String> {
        if owner == self.username {
            return Err("a fork is of another member's repository".into());
        }
        let site = self.site.as_ref().ok_or("this app knows no git site")?;
        let names = self.names.as_ref().ok_or("the names log cannot be read now: try again")?;
        let owner_key = names.key_of(owner).ok_or_else(|| format!("{owner} is not a member"))?;
        let original: Card = serde_json::from_value(crate::collabapp::site_get(site, &format!("repos/{owner}/{repo}"))?)
            .map_err(|_| "the site answered something else".to_string())?;
        if !original.public || original.owner != owner || !commonty_git_core::name::same_repo(&original.name, repo) {
            return Err("only another member's public repository is forked".into());
        }
        let name = name.unwrap_or_else(|| original.name.clone());
        let fresh = Fresh::sync(c, Settings::seen(&self.dir, &name)?);
        let from = crate::record::ForkOf { owner: owner_key, username: owner.to_string(), repo: original.name.clone() };
        let m = repo::create_fork(c, &name, &self.username, &original.description, &original.default_branch, from, &fresh)?;
        Settings::remember(&self.dir, &name, m.seq)?;
        // the original's branches, into this copy, then pushed as the fork's
        self.fill(c, &name)?;
        let git = Git::at(&self.bare(&name));
        let url = format!("{site}/{owner}/{}.git", original.name);
        let o = git.cmd().args(["fetch", "--quiet", "--no-tags", &url, "+refs/heads/*:refs/forking/*"]).output().map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(format!("the original did not come: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        // each branch only at the commit its owner signed: the site's word is
        // checked against the owner's tip records, under the owner's account
        // as the names log gives it
        let signed = signed_tips(site, owner, &original.name, &owner_key)?;
        let listed = git.cmd().args(["for-each-ref", "--format=%(objectname) %(refname)", "refs/forking/"]).output().map_err(|e| format!("git: {e}"))?;
        let mut updates = Vec::new();
        for line in String::from_utf8_lossy(&listed.stdout).lines() {
            let Some((id, r)) = line.split_once(' ') else { continue };
            let Some(b) = r.strip_prefix("refs/forking/") else { continue };
            let dst = format!("refs/heads/{b}");
            if commonty_git_core::name::ref_ok(dst.as_bytes()) && signed.get(&dst).is_some_and(|t| t == id) {
                updates.push(repo::Update { src: Some(id.to_string()), dst, force: false });
            }
        }
        if updates.is_empty() {
            return Err("none of the original's branches is as its owner signed it".into());
        }
        let kept = self.kept(&name);
        let (answers, _) = repo::push(c, &git, &name, &self.username, &updates, &BTreeMap::new(), &fresh, &kept, &|_, _: Option<u64>| true);
        let _ = git.cmd().args(["for-each-ref", "--format=delete %(refname)", "refs/forking/"]).output().and_then(|o| {
            let mut del = git.cmd();
            del.args(["update-ref", "--stdin"]).stdin(std::process::Stdio::piped());
            let mut child = del.spawn()?;
            std::io::Write::write_all(child.stdin.as_mut().ok_or_else(|| std::io::Error::other("no stdin"))?, &o.stdout)?;
            child.wait()
        });
        for (_, a) in answers {
            a?;
        }
        serde_json::to_value(self.mirror(c, &name)?.0).map_err(|e| e.to_string())
    }

    fn branch(&self, c: &mut dyn Storage, repo: &str, name: &str, from: Option<&str>) -> Result<Value, String> {
        let (card, _) = self.mirror(c, repo)?;
        let dst = format!("refs/heads/{name}");
        if !commonty_git_core::name::ref_ok(dst.as_bytes()) {
            return Err("not a branch name git allows".into());
        }
        if from.is_none() && name == card.default_branch {
            return Err("the default branch is not deleted".into());
        }
        let r = Repo::open(&self.bare(repo)).map_err(view)?;
        let src = match from {
            Some(f) => Some(r.resolve(Some(f), &card.default_branch).map_err(view)?.1.to_string()),
            None => None,
        };
        let owner = c.owner();
        let signers = c.signers();
        let kept = self.kept(repo);
        let (_, public) = repo::locate(c, repo);
        let l = Loaded::load(repo::area(c, repo, public).as_mut(), &owner, repo, &signers).with_kept(&kept, &owner, repo, &signers);
        let listed: BTreeMap<String, String> = l.listing().into_iter().collect();
        if from.is_some() && listed.contains_key(&dst) {
            return Err(format!("{name} is there already"));
        }
        let fresh = Fresh::sync(c, Settings::seen(&self.dir, repo)?);
        let git = Git::at(&self.bare(repo));
        let updates = [repo::Update { src, dst: dst.clone(), force: false }];
        // the person asked for it in the app's own window
        let (answers, _) = repo::push(c, &git, repo, &self.username, &updates, &listed, &fresh, &kept, &|_, _: Option<u64>| true);
        for (_, a) in answers {
            a?;
        }
        if from.is_none() {
            return Ok(Value::Null);
        }
        self.mirror(c, repo)?;
        let refs = self.refs(c, repo, "refs/heads/")?;
        Ok(refs
            .as_array()
            .and_then(|a| a.iter().find(|r| r["name"] == name).cloned())
            .unwrap_or(Value::Null))
    }

    /// What a fresh look finishes at the boxes behind its answer: purges and
    /// deletes a box has not taken yet, a public copy a box lacks
    pub fn tidy(&self, c: &mut dyn Storage, repo: &str) -> Result<(), String> {
        repo::retry_purges(c, &|r| Settings::seen(&self.dir, r));
        later::finish(c, self);
        match repo::locate(c, repo).0 {
            Some((_, m)) => self.catch_up(c, repo, m.public),
            None => Ok(()),
        }
    }

    fn catch_up(&self, c: &mut dyn Storage, repo: &str, public: bool) -> Result<(), String> {
        let fresh = Fresh::with(repo::reached_all(c), Settings::seen(&self.dir, repo)?, crate::order::get(&c.owner()));
        // a box that was away when it was pushed catches up now
        if public {
            if let Err(e) = crate::talk::ensure_rid(c, repo, &fresh) {
                eprintln!("git: {repo}: no id for issues and stars yet: {e}");
            }
            if let Err(e) = repo::say_again(c, repo, &fresh) {
                eprintln!("git: {repo}: what a device that left had signed is not signed again yet: {e}");
            }
            match repo::repair_public(c, repo, &fresh, &self.bare(repo)) {
                Ok(0) => {}
                Ok(n) => eprintln!("git: {repo}: {n} files copied to boxes that were away"),
                Err(e) => eprintln!("git: {repo}: boxes that were away not caught up: {e}"),
            }
        } else if let Some((_, m)) = repo::locate(c, repo).0.filter(|(_, m)| !m.public) {
            // a box that was away when it went private purges its public copy now
            if let Err(e) = repo::clean_public(c, repo, &m, &fresh) {
                eprintln!("git: {repo}: the public copy left on a box not purged: {e}");
            }
        }
        Ok(())
    }

    /// Whether something is still done only on a whole view of the boxes:
    /// repositories whose records no users service orders, or not all yet
    pub fn wants_whole(&self, owner: &[u8; 32]) -> bool {
        crate::order::get(owner).is_none() || !Settings::read(&self.dir).is_ok_and(|s| s.migrated)
    }

    // Once, from a view just synced with every box answering: every
    // repository's record ordered (repo::migrate)
    pub fn order_all(&self, c: &mut dyn Storage) -> Result<(), String> {
        later::finish(c, self);
        let Some(order) = crate::order::get(&c.owner()) else { return Ok(()) };
        if Settings::read(&self.dir)?.migrated || !repo::reached_all(c) {
            return Ok(());
        }
        match repo::migrate(c, &Fresh::with(true, 0, Some(order))) {
            Ok(()) => {
                let _ = Settings::change(&self.dir, |s| !std::mem::replace(&mut s.migrated, true));
            }
            Err(e) => eprintln!("git: repositories' records not all ordered yet: {e}"),
        }
        Ok(())
    }

    fn piece_of(&self, repo: &str, reference: &Option<String>, path: &str, shapes: bool) -> String {
        format!("{shapes}\0{}\0{}\0{path}", self.bare(repo).display(), reference.as_deref().unwrap_or_default())
    }

    fn drawn(&self, path: &str, file: Vec<u8>, beside: Beside) -> Result<Vec<u8>, String> {
        self.shapes.as_ref().ok_or("nothing here draws shapes")?(path, file, beside)
    }

    // a file's bytes for a viewer, its Git LFS object where it is one
    fn whole(&self, c: &mut dyn Storage, repo: &str, reference: Option<&str>, path: &str) -> Result<Vec<u8>, String> {
        // the bytes themselves, not a JSON answer, out of the read
        let found = std::cell::RefCell::new(Vec::new());
        self.read_copy(c, repo, &|card, _| {
            *found.borrow_mut() = Repo::open(&self.bare(repo)).map_err(view)?.raw(reference, &card.default_branch, path).map_err(view)?;
            Ok(Value::Null)
        })?;
        let b = found.into_inner();
        let Some((at, size)) = commonty_git_core::lfs::pointer(&b) else { return Ok(b) };
        if size > MOST_SHOWN {
            return Err(TOO_LARGE.into());
        }
        let oid = String::from_utf8_lossy(&b[at..at + 64]).into_owned();
        // written here only while it is read
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let file = self.kept(repo).join(format!("shown-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(self.kept(repo)).map_err(|e| e.to_string())?;
        let got = crate::lfs::fetch(c, repo, &oid, size, &file).and_then(|()| std::fs::read(&file).map_err(|e| e.to_string()));
        let gone = std::fs::remove_file(&file);
        let got = got?;
        gone.map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(got)
    }

    // the site's API, read for the page: only its GETs, nothing else
    pub fn public(&self, path: &str, query: &BTreeMap<String, String>) -> Result<Value, String> {
        let site = self.site.as_ref().ok_or("this app knows no git site")?;
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let plain = |p: &str| !p.is_empty() && p.len() <= 100 && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        let ok = parts.iter().all(|p| plain(p))
            && matches!(
                parts.as_slice(),
                ["repos", _, _]
                    | ["repos", _, _, "branches" | "tags" | "tree" | "blob" | "readme" | "commits" | "last" | "paths" | "runs" | "releases" | "packages" | "contributors"]
                    | ["repos", _, _, "commit", _]
                    | ["repos", _, _, "issues", _, "diff"]
                    | ["users", _, "repos" | "stars"]
                    | ["search", "repos" | "code"]
            );
        if !ok {
            return Err("not one of the site's reads".into());
        }
        let mut url = format!("{site}/api/v1/{}", parts.join("/"));
        let known = ["ref", "path", "limit", "after", "q", "page", "owner", "repo", "sort"];
        let mut sep = '?';
        for (k, v) in query {
            if !known.contains(&k.as_str()) {
                return Err(format!("{k} is not a question the site takes"));
            }
            url.push(sep);
            sep = '&';
            url.push_str(k);
            url.push('=');
            for b in v.bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    url.push(b as char);
                } else {
                    url.push_str(&format!("%{b:02X}"));
                }
            }
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .into();
        crate::may_reach(&url)?;
        let mut r = agent.get(&url).call().map_err(|e| commonty_accounts::away::asking("the site did not answer", &e))?;
        let body = r.body_mut().with_config().limit(32 << 20).read_to_string().map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&body).map_err(|_| "the site answered something else".to_string())?;
        if r.status().as_u16() != 200 {
            return Err(v["error"].as_str().unwrap_or("the site refused").to_string());
        }
        Ok(v)
    }

    /// A file of a public repository, from the site, written to `out` as it
    /// comes: Err unless it is the one with that SHA-256
    pub fn public_file(&self, owner: &str, repo: &str, oid: &str, out: &mut dyn std::io::Write) -> Result<(), String> {
        use sha2::Digest;
        use std::time::Duration;
        let site = self.site.as_ref().ok_or("this app knows no git site")?;
        let url = format!("{site}/{owner}/{repo}.git/info/lfs/objects/{oid}");
        crate::may_reach(&url)?;
        // no limit on the whole: a large file takes as long as it takes
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .build()
            .into();
        let mut r = agent.get(&url).call().map_err(|e| e.to_string())?;
        match r.status().as_u16() {
            200 => {}
            404 => return Err("This file is not there any more".into()),
            503 => return Err("The server is busy right now".into()),
            n => return Err(format!("The server answered {n}")),
        }
        let mut body = r.body_mut().as_reader();
        let (mut hash, mut piece) = (sha2::Sha256::new(), vec![0u8; 64 << 10]);
        loop {
            let n = std::io::Read::read(&mut body, &mut piece).map_err(|e| format!("The file stopped coming: {e}"))?;
            if n == 0 { break; }
            hash.update(&piece[..n]);
            out.write_all(&piece[..n]).map_err(|e| e.to_string())?;
        }
        if format!("{:x}", hash.finalize()) != oid { return Err("The file did not arrive whole".into()); }
        Ok(())
    }

    fn refs(&self, c: &mut dyn Storage, repo: &str, prefix: &str) -> Result<Value, String> {
        self.read_copy(c, repo, &|_, conflicts| self.refs_in(&self.bare(repo), prefix, conflicts))
    }

    fn refs_in(&self, dir: &Path, prefix: &str, conflicts: &BTreeMap<String, String>) -> Result<Value, String> {
        let r = Repo::open(dir).map_err(view)?;
        let mut out = Vec::new();
        for (name, id) in r.refs(prefix).map_err(view)? {
            out.push(RefInfo {
                conflict_of: conflicts.get(&name).cloned(),
                commit: r.summary(id).map_err(view)?,
                name,
            });
        }
        Ok(json!(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    type Hold = (PathBuf, mpsc::Sender<()>, mpsc::Receiver<()>);
    // a card being kept for this folder waits here: told it began, then
    // held until let go (a slow disk under the list's fresh look)
    static HOLD: std::sync::Mutex<Option<Hold>> = std::sync::Mutex::new(None);

    pub(super) fn keeping(kept: &Path) {
        let mut h = HOLD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, began, go)) = h.as_ref() {
            if at == kept {
                let _ = began.send(());
                let _ = go.recv();
                *h = None;
            }
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let o = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
            .env("GIT_AUTHOR_NAME", "david")
            .env("GIT_AUTHOR_EMAIL", "david@commonty.org")
            .env("GIT_COMMITTER_NAME", "david")
            .env("GIT_COMMITTER_EMAIL", "david@commonty.org")
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }

    // a copy as the list's fresh look leaves it: the bare repository and
    // its card kept beside it
    fn copy(local: &Local, repo: &str) -> Card {
        let work = local.dir.join(format!("work-{repo}"));
        std::fs::create_dir_all(work.join("src")).unwrap();
        git(&work, &["init", "-q", "--initial-branch=main"]);
        std::fs::write(work.join("README.md"), "# Garden planner\n").unwrap();
        std::fs::write(work.join("src/main.rs"), "fn main() {}\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-q", "-m", "First planting"]);
        let bare = local.bare(repo);
        git(&local.dir, &["init", "-q", "--bare", bare.to_str().unwrap()]);
        git(&work, &["push", "-q", bare.to_str().unwrap(), "main"]);
        let card: Card = serde_json::from_value(json!({ "owner": "david", "name": repo, "description": "", "topics": [],
            "defaultBranch": "main", "public": false, "updated": 0, "branches": 1, "tags": 0,
            "cloneUrl": format!("commonty://david/{repo}"), "conflicts": [] })).unwrap();
        local.keep_card(repo, &card, &BTreeMap::new());
        card
    }

    // The app locks while a repository is brought up to date: its card is on
    // the disk for the next sitting, and not in memory after the lock
    #[test]
    fn a_card_that_comes_after_a_lock_is_not_held() {
        let tmp = tempfile::tempdir().unwrap();
        let open = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let still = open.clone();
        let local = Local::new(tmp.path(), "david").within(move || still.load(std::sync::atomic::Ordering::SeqCst).then_some(7));
        let card = copy(&local, "late-orchard");
        let held = |l: &Local| MIRRORED.with(|| Some(7), |m| m.contains_key(&l.bare("late-orchard"))).unwrap();
        let got = Ok((card, BTreeMap::new()));
        local.mirrored("late-orchard", &got, 0, None);
        assert!(held(&local), "held while the sitting stands");
        open.store(false, std::sync::atomic::Ordering::SeqCst);
        MIRRORED.with(|| Some(7), |m| m.remove(&local.bare("late-orchard")));
        local.mirrored("late-orchard", &got, 0, None);
        assert!(!held(&local));
        assert!(local.kept("late-orchard").join("card.json").exists());
    }

    #[test]
    fn a_branchs_files_are_saved_whole_beside_what_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        let local = Local::new(tmp.path(), "david");
        let card = copy(&local, "orchard");
        let (dir, to) = (local.bare("orchard"), tmp.path().join("Downloads"));
        let git = |args: &[&str]| assert!(Git::at(&dir).cmd().args(args).status().unwrap().success(), "{args:?}");
        git(&["update-ref", "refs/heads/dry/beds", &format!("refs/heads/{}", card.default_branch)]);
        let named = |v: Value| PathBuf::from(v["path"].as_str().unwrap()).file_name().unwrap().to_str().unwrap().to_string();
        let save = |r: Option<&str>, f: &str| archive(&dir, &card, r, f, &to);
        assert_eq!(named(save(None, "zip").unwrap()), format!("orchard-{}.zip", card.default_branch));
        assert_eq!(named(save(None, "zip").unwrap()), format!("orchard-{} (2).zip", card.default_branch));
        assert!(std::fs::read(to.join(format!("orchard-{}.zip", card.default_branch))).unwrap().starts_with(b"PK"));
        assert_eq!(named(save(Some("dry/beds"), "tar.gz").unwrap()), "orchard-dry-beds.tar.gz");
        let list = std::process::Command::new("tar").arg("-tzf").arg(to.join("orchard-dry-beds.tar.gz")).output().unwrap();
        let list = String::from_utf8(list.stdout).unwrap();
        assert!(list.lines().count() > 1 && list.lines().all(|l| l.starts_with("orchard-dry-beds/")), "{list}");
        // what cannot be made leaves nothing behind
        let before = std::fs::read_dir(&to).unwrap().count();
        for (r, f) in [(Some("nothing"), "zip"), (Some("--output=x"), "zip"), (None, "rar")] {
            assert!(save(r, f).is_err(), "{r:?} {f}");
        }
        assert_eq!((before, std::fs::read_dir(&to).unwrap().count()), (3, 3));
    }

    // A file in pieces is read once for all of them, and let go of with its
    // last piece or once its repository moved
    #[test]
    fn a_file_in_pieces_is_read_once_and_let_go() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        #[derive(Default)]
        struct One(std::sync::Mutex<Option<Handed>>);
        impl Pieces for One {
            fn held(&self) -> Option<Handed> {
                self.0.lock().unwrap().clone()
            }
            fn hold(&self, file: Option<Handed>) {
                *self.0.lock().unwrap() = file;
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let one = std::sync::Arc::new(One::default());
        let local = Local::new(tmp.path(), "david").with_pieces(one.clone());
        let read = AtomicUsize::new(0);
        let whole: Vec<u8> = (0..PIECE * 2 + 5).map(|i| (i % 251) as u8).collect();
        let ask = |l: &Local, from: usize| {
            l.piece("large".into(), from as u64, || {
                read.fetch_add(1, Ordering::SeqCst);
                Ok(whole.clone())
            })
            .unwrap()
        };
        let data = |v: &Value| {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap()).unwrap()
        };
        // another test's repository may move at any moment, and that has it
        // read again too: until none did
        let once = || {
            for _ in 0..1000 {
                let (before, moves) = (read.load(Ordering::SeqCst), ANEW.load(Ordering::SeqCst));
                let got: Vec<Value> = (0..3).map(|i| ask(&local, PIECE * i)).collect();
                if ANEW.load(Ordering::SeqCst) == moves {
                    return (got, read.load(Ordering::SeqCst) - before);
                }
            }
            panic!("some repository moves all the time");
        };
        let (got, reads) = once();
        assert_eq!(got.iter().flat_map(data).collect::<Vec<u8>>(), whole);
        assert_eq!((reads, got[0]["id"] == got[2]["id"]), (1, true));
        assert!(one.held().is_none(), "its last piece taken");
        // a repository moved, was renamed or deleted: read again
        for gone in [&(|| tell_moved("orchard")) as &dyn Fn(), &|| changed_here("orchard"), &|| local.forget("orchard")] {
            ask(&local, 0);
            let before = read.load(Ordering::SeqCst);
            gone();
            ask(&local, PIECE);
            assert_eq!(read.load(Ordering::SeqCst), before + 1);
        }
        // it moved while it was read: not kept
        one.hold(None);
        local.piece("large".into(), 0, || {
            changed_here("orchard");
            Ok(whole.clone())
        })
        .unwrap();
        assert!(one.held().is_none());
        // held nowhere: each piece is the file read anew, and the same
        let bare = Local::new(tmp.path(), "david");
        assert_eq!((0..3).flat_map(|i| data(&ask(&bare, PIECE * i))).collect::<Vec<u8>>(), whole);
    }

    // Git's home takes its fresh look after a restart (GitColdRestartNew)
    // and the person opens a repository at once (GitRepoColdNew, 111 ms
    // on a CI runner where 12-21 ms is usual): the page answers from the
    // copy while the fresh look writes another repository's card to a slow
    // disk, waiting on nothing of it
    #[test]
    fn a_cold_repository_opens_while_the_list_keeps_another_card() {
        let tmp = tempfile::tempdir().unwrap();
        let local = Local::new(tmp.path(), "david");
        copy(&local, "cold-meadow");
        let hedge = copy(&local, "cold-hedge");
        let (began_tx, began) = mpsc::channel();
        let (go, go_rx) = mpsc::channel();
        *HOLD.lock().unwrap() = Some((local.kept("cold-hedge"), began_tx, go_rx));
        let refresh = {
            let dir = local.dir.clone();
            std::thread::spawn(move || Local::new(&dir, "david").mirrored("cold-hedge", &Ok((hedge, BTreeMap::new())), 0, None))
        };
        began.recv_timeout(Duration::from_secs(30)).expect("the fresh look did not reach the card");
        let (tx, opened) = mpsc::channel();
        let dir = local.dir.clone();
        std::thread::spawn(move || {
            let local = Local::new(&dir, "david");
            for a in [
                Action::Repo { repo: "cold-meadow".into() },
                Action::Tree { repo: "cold-meadow".into(), reference: None, path: None },
                Action::Commits { repo: "cold-meadow".into(), reference: None, path: None, limit: Some(1), after: None },
            ] {
                let _ = tx.send(local.quick(&a));
            }
        });
        let mut got = Vec::new();
        for _ in 0..3 {
            match opened.recv_timeout(Duration::from_secs(5)) {
                Ok(answer) => got.push(answer.expect("answered from the copy").unwrap()),
                Err(_) => {
                    let _ = go.send(());
                    refresh.join().unwrap();
                    panic!("the page waited on the fresh look keeping another repository's card");
                }
            }
        }
        let _ = go.send(());
        refresh.join().unwrap();
        assert_eq!(got[0]["name"], "cold-meadow");
        let names: Vec<&str> = got[1]["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["src", "README.md"]);
        assert_eq!(got[2]["commits"][0]["summary"], "First planting");
    }
}
