// What the box serves, made from what owners' devices put in their spaces
// (git/pub/<repo>/ in o/<owner>/): every record checked against the owner's
// account and kept for good, the tips folded from all the box ever kept, the
// packs taken in by git, the Git LFS objects its pointers name checked
// against their oids, and the repository indexed for search.

use crate::names::Names;
use commonty_git::area::{Area, Public};
use commonty_git::gitcli::Git;
use commonty_git::record::{hex, Key, RunRecord};
use commonty_git::repo::Loaded;
use commonty_git_core::name::repo_ok;
use commonty_git_view::search::{Card, Index, RepoIndex};
use commonty_git_view::Repo;
use commonty_storage::account::{Account, ACCOUNT};
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage_net::service::signers_in;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, RwLock};

#[derive(Clone, Debug)]
pub struct Entry {
    pub owner: Key,
    // the bare repository git serves
    pub dir: PathBuf,
    pub card: Card,
    // conflict branch -> the branch it sits beside
    pub conflicts: BTreeMap<String, String>,
    // the Git LFS objects served: each named by a pointer in a served
    // commit, its parts' bytes found to hash to its oid
    pub lfs: Arc<BTreeMap<String, LfsObject>>,
    // the CI runs (docs/design/ci.md, Logs), newest record of each, deleted
    // ones left out; their outputs are among `lfs` once checked
    pub runs: Arc<Vec<RunRecord>>,
    // the releases (docs/design/ci.md, Releases), newest first; their files
    // are among `lfs` once checked
    pub releases: Arc<Vec<commonty_git::releases::Release>>,
    // the packages (docs/design/ci.md, Packages), every live version, newest
    // first; their files are among `lfs` once checked
    pub packages: Arc<Vec<commonty_git::packages::Package>>,
    // the owner's space in the store, where those parts are
    pub space: Space,
    // issues, pull requests and comments taken in (talk.rs), kept in `kept`
    pub rid: Option<[u8; 16]>,
    // the repository's signed record, as served beside its talk: a reader
    // checks whose it is against the names log, not the box's word
    pub meta: Arc<Vec<u8>>,
    // the owner's signed tip records of the branches served, as stored: a
    // reader (a device forking) checks what it fetched against them
    pub tips: Arc<Vec<Vec<u8>>>,
    // the lines of what stays of devices that left, by whose they are (hex):
    // the owner's, and each writer's
    pub left: Arc<BTreeMap<String, Vec<Vec<u8>>>>,
    pub talk: crate::talk::Talk,
    // the usernames of the people in it, and the CI checks of each pull
    // request's newest commit, both as this box checked them
    pub people: Arc<BTreeMap<Key, String>>,
    pub checks: Arc<BTreeMap<String, serde_json::Value>>,
    pub kept: Space,
}

#[derive(Clone)]
pub struct Space(pub Arc<dyn PieceStore>);

impl std::fmt::Debug for Space {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Space")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LfsObject {
    pub size: u64,
    // the parts in order: each full name in the space and the BLAKE3 its
    // bytes must have, checked again as they are served
    pub parts: Vec<(String, String)>,
}

// what the box worked out of a repository's Git LFS objects, kept beside it
#[derive(Default, Serialize, Deserialize)]
struct LfsState {
    // the served refs this was worked out for
    refs: String,
    // oid -> size, from the pointers in served commits
    named: BTreeMap<String, u64>,
    served: BTreeMap<String, LfsObject>,
}

// what is served, by (username, repository)
#[derive(Default)]
pub struct Served {
    pub repos: BTreeMap<(String, String), Entry>,
}

pub struct Shared {
    /// A completed scan makes the service usable; it is not an ownership attestation.
    pub scanned: AtomicBool,
    pub served: RwLock<Served>,
    pub index: RwLock<Index>,
    pub state: PathBuf,
    pub public_url: String,
    // the site's page and its files (packages.git-site), if served here
    pub site: Option<PathBuf>,
    pub files: crate::pages::Files,
}

impl Shared {
    pub fn new(state: &Path, public_url: &str) -> Shared {
        Shared {
            scanned: AtomicBool::new(false),
            served: RwLock::new(Served::default()),
            index: RwLock::new(Index::load(&state.join("index"))),
            state: state.to_path_buf(),
            public_url: public_url.trim_end_matches('/').to_string(),
            site: None,
            files: Default::default(),
        }
    }

    pub fn with_site(mut self, site: Option<PathBuf>) -> Result<Shared, String> {
        if let Some(s) = &site {
            self.files = crate::pages::Files::of(s).map_err(|e| format!("the site's files in {}: {e}", s.display()))?;
        }
        self.site = site;
        Ok(self)
    }

    pub fn entry(&self, owner: &str, repo: &str) -> Option<Entry> {
        let s = self.served.read().unwrap_or_else(|e| e.into_inner());
        // a name in any case finds its repository
        s.repos.get(&(owner.to_string(), commonty_git_core::name::repo_key(repo))).cloned()
    }
}

// each owner's space in the piece store: o/<owner>/, and a directory box's
// own top (its account names the owner)
fn spaces(data: &Path) -> Vec<(Key, Arc<dyn PieceStore>)> {
    let mut out = Vec::new();
    let Ok(root) = DirStore::reading(data) else { return out };
    let root: Arc<dyn PieceStore> = Arc::new(root);
    let names: std::collections::BTreeSet<_> = root.list("o/").unwrap_or_default().into_iter()
        .filter_map(|name| name.strip_prefix("o/").and_then(|rest| rest.split('/').next()).map(str::to_owned)).collect();
    for name in names {
        if let Some(k) = commonty_git::record::unhex32(&name) {
            out.push((k, Arc::new(Scoped::new(root.clone(), &k)) as Arc<dyn PieceStore>));
        }
    }
    if root.list("git/pub/").is_ok_and(|names| !names.is_empty()) {
        if let Some(a) = root.get(ACCOUNT).ok().and_then(|b| Account::decode(&b).ok()) {
            out.push((a.owner, root.clone()));
        }
    }
    out
}

fn repos_in(space: &dyn PieceStore) -> BTreeSet<String> {
    space
        .list("git/pub/")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|n| n.strip_prefix("git/pub/").and_then(|r| r.split('/').next()).map(str::to_string))
        // kept only under its key: a folder spelled otherwise (written by
        // hand or by an old device) is no repository, so two spellings are
        // never two repositories with their own records
        .filter(|r| repo_ok(r.as_bytes()) && *r == commonty_git_core::name::repo_key(r))
        .collect()
}

// Git LFS checking per owner per pass, at most: what one owner's
// repositories can make a box read (a 5 GB object a few times over); the
// rest waits for the next pass. Owners are taken in turn, from a different
// one each pass
pub const MOST_CHECK_BYTES: u64 = 16_000_000_000;
// seconds an object whose parts did not check out is left alone
const BAD_FOR: u64 = 600;
// and for all owners together, per pass
pub const MOST_PASS_BYTES: u64 = 32_000_000_000;

pub struct Scanner {
    pub data: PathBuf,
    pub shared: Arc<Shared>,
    pub names: Box<dyn Names>,
    kept: Arc<DirStore>,
    // Git LFS objects whose listed parts did not hash to their oid, not
    // read again for a while
    bad: BTreeMap<String, std::time::Instant>,
    // bytes of Git LFS parts the owner being scanned may still have read
    // this pass to check them; each owner's share, per pass
    budget: u64,
    pub check_bytes: u64,
    // passes so far: owners are taken in turn from a different one each pass
    pass: usize,
    // this pass's spaces, and other members' batches found in them (talk.rs)
    spaces: BTreeMap<Key, Arc<dyn PieceStore>>,
    found: BTreeMap<(Key, String), Vec<(Key, String)>>,
}

impl Scanner {
    pub fn new(data: &Path, shared: Arc<Shared>, names: Box<dyn Names>) -> std::io::Result<Scanner> {
        let kept = Arc::new(DirStore::create(&shared.state.join("kept"))?);
        Ok(Scanner {
            data: data.to_path_buf(),
            shared,
            names,
            kept,
            bad: BTreeMap::new(),
            budget: 0,
            check_bytes: MOST_CHECK_BYTES,
            pass: 0,
            spaces: BTreeMap::new(),
            found: BTreeMap::new(),
        })
    }

    // one pass over every owner's public repositories
    // a fork's record names an original: shown as one only when the names
    // log gives that username the key it names, and that repository is one of
    // theirs served here (otherwise anyone could claim anyone's)
    fn fork_holds(&self, f: &commonty_git::record::ForkOf) -> bool {
        self.names.root_of(&f.username) == Some(f.owner)
            && self
                .shared
                .served
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .repos
                .get(&(f.username.clone(), commonty_git_core::name::repo_key(&f.repo)))
                .is_some_and(|e| e.owner == f.owner)
    }

    pub fn scan(&mut self) {
        self.names.refresh();
        self.bad.retain(|_, t| t.elapsed().as_secs() < BAD_FOR);
        let mut seen = BTreeSet::new();
        let mut all = spaces(&self.data);
        self.spaces = all.iter().cloned().collect();
        self.found = crate::talk::found(&all);
        if !all.is_empty() {
            let n = self.pass % all.len();
            all.rotate_left(n);
        }
        self.pass = self.pass.wrapping_add(1);
        let mut pass_left = MOST_PASS_BYTES;
        for (owner, space) in all {
            // each owner's share, out of what the pass has left
            self.budget = self.check_bytes.min(pass_left);
            let had = self.budget;
            let signers = signers_in(space.as_ref(), &owner);
            let kept: Arc<dyn PieceStore> = Arc::new(Scoped::new(self.kept.clone(), &owner));
            for repo in repos_in(space.as_ref()) {
                match self.repo(&owner, &space, &kept, &signers, &repo) {
                    Ok(Some(key)) => {
                        seen.insert(key);
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("commonty-git-box: {}/{repo}: {e}", &hex(&owner)[..8]),
                }
            }
            pass_left -= had - self.budget;
        }
        // what is no longer there stops being served and is no longer found
        let gone: BTreeSet<(String, String)> = {
            let sv = self.shared.served.read().unwrap_or_else(|e| e.into_inner());
            let ix = self.shared.index.read().unwrap_or_else(|e| e.into_inner());
            sv.repos
                .keys()
                .chain(ix.repos.keys())
                .filter(|k| !seen.contains(*k))
                .cloned()
                .collect()
        };
        for (u, r) in gone {
            self.unserve(None, &u, &r, None);
        }
        self.shared.scanned.store(true, Ordering::Release);
    }

    // Stops serving username/repo. With `owner`, only if that owner's is
    // what is served under the name: a record naming someone else's
    // username takes down nothing of theirs. `dir`, the writer's own copy,
    // goes either way.
    fn unserve(&self, owner: Option<&Key>, username: &str, repo: &str, dir: Option<&Path>) {
        let key = (username.to_string(), commonty_git_core::name::repo_key(repo));
        let (theirs, removed) = {
            let mut s = self.shared.served.write().unwrap_or_else(|e| e.into_inner());
            let theirs = match (owner, s.repos.get(&key)) {
                (Some(o), Some(e)) => e.owner == *o,
                (Some(_), None) => false,
                (None, _) => true,
            };
            let removed = if theirs { s.repos.remove(&key).map(|e| e.dir) } else { None };
            (theirs, removed)
        };
        if theirs {
            self.shared
                .index
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .remove(username, repo);
            Index::forget(username, repo, &self.shared.state.join("index"));
        }
        // the box's own plain copies go with it
        for d in [dir.map(Path::to_path_buf), removed].into_iter().flatten() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    // The repository's access record: what this box kept of it before,
    // extended by what its devices put beside it (access.rs, extend_record);
    // only changes that check are kept, for good. None for a repository
    // without one; an error for one that is not this space's.
    fn access_of(
        &self,
        live: &mut Public,
        kept: &Arc<dyn PieceStore>,
        owner: &Key,
        repo: &str,
    ) -> Result<Option<commonty_accounts_core::access::Access>, String> {
        type Stored = commonty_accounts::worker::orgs::Stored;
        // (its name, the change, its bytes)
        let read = |area: &mut Public| -> Vec<(String, Stored, Vec<u8>)> {
            let mut out = Vec::new();
            for n in area.names("access") {
                let Ok(b) = area.get(&format!("access/{n}")) else { continue };
                if hex(&commonty_git::record::id_of(&b)) != n {
                    continue;
                }
                if let Ok(s) = serde_json::from_slice::<Stored>(&b) {
                    out.push((n, s, b));
                }
            }
            out
        };
        let had_all = read(&mut Public::new(vec![kept.clone()], repo));
        let brought_all = read(live);
        let had: Vec<Stored> = had_all.iter().map(|x| x.1.clone()).collect();
        let brought: Vec<Stored> = brought_all.iter().map(|x| x.1.clone()).collect();
        if had.is_empty() && brought.is_empty() {
            return Ok(None);
        }
        let Some(log) = self.names.log() else {
            return Err("an access record, and no names log to check it against".into());
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let (access, taken, aside) = match crate::access::extend_record(log, &had, &brought, owner, now) {
            crate::access::Record::Checked { access, taken, aside } => (*access, taken, aside),
            crate::access::Record::Stopped(i) => return Err(format!("its access record does not check at change {i} (or not yet): nothing served from less of it")),
            crate::access::Record::Fork(i) => return Err(format!("the users Worker signed two histories of its access record at change {i}: not served")),
            crate::access::Record::None => return Err("its access record is not this space's, or does not check out".into()),
        };
        let base = format!("git/pub/{repo}/");
        for s in taken {
            let Some((n, _, b)) = brought_all.iter().find(|x| x.1 == s) else { continue };
            let name = format!("{base}access/{n}");
            if !kept.exists(&name).unwrap_or(false) {
                kept.put(&name, b).map_err(|e| e.to_string())?;
            }
        }
        // kept changes that never check move aside, out of the record
        for s in aside {
            for (n, _, b) in had_all.iter().filter(|x| x.1 == s) {
                kept.put(&format!("{base}access-aside/{n}"), b).map_err(|e| e.to_string())?;
                kept.delete(&format!("{base}access/{n}")).map_err(|e| e.to_string())?;
            }
        }
        Ok(Some(access))
    }

    fn repo(
        &mut self,
        owner: &Key,
        space: &Arc<dyn PieceStore>,
        kept: &Arc<dyn PieceStore>,
        signers: &commonty_storage::keys::Signers,
        repo: &str,
    ) -> Result<Option<(String, String)>, String> {
        // with what stays of the owner's devices that left
        let lines = commonty_git::left_public::lines(space.as_ref(), &format!("git/pub/{repo}/"), signers);
        let signers = &commonty_git::left_public::with(signers, lines.values());
        let mut live = Public::new(vec![space.clone()], repo);
        // an organisation's or sharing person's repository: who may push
        // comes from its access record, each tip judged on its ref
        let access = self.access_of(&mut live, kept, owner, repo)?;
        let si = self.names.log().map(|l| l.state.signin.clone());
        use commonty_accounts_core::access::Rung;
        let theirs = match (&access, &si) {
            (Some(a), Some(si)) => Some((
                crate::access::repo_signers(a, si, owner, repo, Rung::Write),
                crate::access::repo_signers(a, si, owner, repo, Rung::Manage),
            )),
            _ => None,
        };
        // tips from those who may write, each then judged on its ref; the
        // repository's own record from those who manage it
        let load = |area: &mut Public| -> Loaded {
            match &theirs {
                Some((write, manage)) => {
                    let mut l = Loaded::load(area, owner, repo, write);
                    l.meta = Loaded::load(area, owner, repo, manage).meta;
                    if let (Some(a), Some(si)) = (&access, &si) {
                        crate::access::keep_counted(&mut l, a, si, owner, repo);
                    }
                    l
                }
                None => Loaded::load(area, owner, repo, signers),
            }
        };
        let now = load(&mut live);
        // every record that checked out is kept here for good: one taken
        // away, or an older one put back, changes nothing served
        let base = format!("git/pub/{repo}/");
        for (id, t) in now.refs.values().flatten() {
            let name = format!("{base}tips/{}", hex(id));
            if !kept.exists(&name).unwrap_or(false) {
                kept.put(&name, &t.encode()).map_err(|e| e.to_string())?;
            }
        }
        if let Some((id, m)) = &now.meta {
            let name = format!("{base}meta/{}", hex(id));
            if !kept.exists(&name).unwrap_or(false) {
                kept.put(&name, &m.encode()).map_err(|e| e.to_string())?;
            }
        }
        // a record signed by a device since revoked counts no more
        let l = load(&mut Public::new(vec![kept.clone()], repo));
        let dir = self.shared.state.join("repos").join(hex(owner)).join(format!("{repo}.git"));
        let Some((_, meta)) = l.meta.clone() else { return Ok(None) };
        let meta = &meta;
        if !meta.public {
            // gone private: nothing of it stays here in the clear
            self.unserve(Some(owner), &meta.username, repo, Some(&dir));
            let mut k = Public::new(vec![kept.clone()], repo);
            for n in k.names("tips") {
                let _ = kept.delete(&format!("{base}tips/{n}"));
            }
            return Ok(None);
        }
        // the names log gives a username's account its storage name, which a
        // replaced recovery key leaves as it was, so serving never waits on
        // the users service and the boxes agreeing on the root in force; a
        // box with no valid chain for the owner serves nothing of it
        if signers.root.is_none() || self.names.root_of(&meta.username) != Some(*owner) {
            self.unserve(Some(owner), &meta.username, repo, Some(&dir));
            return Err(format!("{} is not the name of this owner in the names log", meta.username));
        }
        let git = Git::at(&dir);
        if !dir.join("HEAD").exists() {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let o = std::process::Command::new("git")
                .args(["init", "-q", "--bare"])
                .arg(&dir)
                .output()
                .map_err(|e| e.to_string())?;
            if !o.status.success() {
                return Err(String::from_utf8_lossy(&o.stderr).into_owned());
            }
        }
        // packs not taken in yet; git checks every object
        let done_file = dir.join("commonty-packs");
        let mut done: BTreeSet<String> = std::fs::read_to_string(&done_file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let mut took = false;
        for p in live.packs() {
            if done.contains(&p) {
                continue;
            }
            took = true;
            let bytes = live.get_pack(&p)?;
            git.index_pack(&bytes)?;
            done.insert(p);
            let text: String = done.iter().map(|p| format!("{p}\n")).collect();
            std::fs::write(&done_file, text).map_err(|e| e.to_string())?;
        }
        // issues, pull requests and comments: once the repository has an id
        let talk = match meta.rid {
            Some(rid) => {
                let others = self.found.get(&(*owner, repo.to_string())).cloned().unwrap_or_default();
                crate::talk::intake(signers, repo, &rid, space, &others, &self.spaces, kept, self.names.names_key().as_ref())
            }
            None => crate::talk::Talk::default(),
        };
        // branch protection: a tip counts only as its rules allow (git.md,
        // Branch protection); judged once, when first seen, then kept judged
        let mut l = l;
        if !talk.recs.is_empty() {
            let acc = commonty_git::talk::access(owner, true);
            let fold = commonty_git_core::collab::fold(&acc, &talk.recs);
            let rules = commonty_git::protect::rules_of(&acc, &talk.recs, &fold);
            let names = &self.names;
            let who = |u: &str| names.root_of(u);
            // the run checks the owner's devices assigned (ci.md, Checks)
            let held = commonty_git::checks::Held::from_area(&mut live, signers, format!("{}/{repo}", meta.username));
            let judged = format!("{base}tips-judged/");
            // The rules this box held before this pass: a tip first seen now
            // must name each of them (a device that pushed after them saw
            // them, or pushed past them). Rules first seen in this pass bind
            // only tips seen after it, so tips older than them are not
            // refused for not naming them.
            let seen = format!("{base}rules-seen/");
            let key = |r: &commonty_git_core::collab::Ref| format!("{seen}{}.{}", hex(&r.batch), r.index);
            let before: Vec<commonty_git_core::collab::Ref> = rules.current.values().filter(|r| kept.exists(&key(r)).unwrap_or(false)).copied().collect();
            let mut drop: Vec<commonty_git_core::tips::Id> = Vec::new();
            for (id, rec) in l.refs.values().flatten() {
                let mark = format!("{judged}{}", hex(id));
                let ok = match kept.get(&mark) {
                    Ok(v) => v == b"ok",
                    Err(_) => {
                        let fresh = before.iter().all(|r| rec.protection.rules.contains(r));
                        let ok = fresh && commonty_git::protect::counts(&l, &git, &rules, &fold, &acc, id, rec, &who, &held);
                        let _ = kept.put(&mark, if ok { b"ok" } else { b"no" });
                        ok
                    }
                };
                if !ok {
                    drop.push(*id);
                }
            }
            for r in rules.current.values() {
                let _ = kept.put(&key(r), b"");
            }
            for v in l.refs.values_mut() {
                v.retain(|(id, _)| !drop.contains(id));
            }
            for id in drop {
                l.refused.push(format!("tips/{}: refused by branch protection", hex(&id)));
            }
        }
        // the refs: each signed tip whose commit is here
        let want: BTreeMap<String, String> = l.listing().into_iter().filter(|(_, oid)| git.has(oid)).collect();
        // a branch forced back or deleted, or packs holding what no tip
        // reaches: what nothing served reaches is dropped, so it is never
        // served by id
        if git.set_refs(&want)? || took {
            for args in [&["repack", "-a", "-d", "-q"][..], &["prune", "--expire=now"][..]] {
                let o = git.cmd().args(args).output().map_err(|e| e.to_string())?;
                if !o.status.success() {
                    return Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&o.stderr).trim()));
                }
            }
        }
        // a Git LFS failure serves no objects of the repository until a
        // pass works them out again (its refs may have moved off some), and
        // takes nothing else of it down
        // the CI runs, from those who may write: their logs and artifacts are
        // served as the repository's Git LFS objects are
        let run_signers = match &theirs {
            Some((write, _)) => write,
            None => signers,
        };
        let runs = ci_runs(&mut live, owner, repo, run_signers);
        let mut releases: Vec<commonty_git::releases::Release> =
            commonty_git::signed::newest_of(&mut live, owner, repo, run_signers, MOST_RUN_RECORDS)
                .into_values()
                .filter(|r: &commonty_git::releases::Release| !r.deleted && !r.draft)
                .collect();
        releases.sort_by(|a, b| b.created.cmp(&a.created).then(a.tag.cmp(&b.tag)));
        let mut packages: Vec<commonty_git::packages::Package> =
            commonty_git::signed::newest_of(&mut live, owner, repo, run_signers, MOST_RUN_RECORDS)
                .into_values()
                .filter(|p: &commonty_git::packages::Package| !p.deleted)
                .collect();
        commonty_git::packages::sort(&mut packages);
        let outputs: BTreeMap<String, u64> = runs
            .iter()
            .flat_map(|r| r.outputs.iter().map(|o| (o.oid.clone(), o.size)))
            .chain(releases.iter().flat_map(|r| r.assets.iter().map(|a| (a.oid.clone(), a.size))))
            .chain(packages.iter().flat_map(|p| p.files.iter().map(|f| (f.oid.clone(), f.size))))
            .collect();
        let lfs = match self.lfs(&dir, &git, &live, &want, &outputs) {
            Ok(m) => Arc::new(m),
            Err(e) => {
                eprintln!("commonty-git-box: {repo}: Git LFS: {e}");
                Arc::default()
            }
        };
        let default = l.default_branch().filter(|d| want.contains_key(d));
        if let Some(d) = &default {
            let _ = git.cmd().args(["symbolic-ref", "HEAD", d]).output();
        }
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
        let updated = l
            .refs
            .keys()
            .filter_map(|r| l.head(r))
            .map(|(_, t)| t.time as i64)
            .max()
            .unwrap_or(meta.time as i64);
        let default_branch = default
            .as_deref()
            .map(|d| d.trim_start_matches("refs/heads/").to_string())
            .unwrap_or_else(|| meta.default_branch.clone());
        let card = Card {
            owner: meta.username.clone(),
            // as its owner typed it; served under the name without case
            name: meta.repo.clone(),
            description: meta.description.clone(),
            topics: meta.topics.clone(),
            default_branch: default_branch.clone(),
            public: true,
            updated,
            branches: want.keys().filter(|r| r.starts_with("refs/heads/")).count(),
            tags: want.keys().filter(|r| r.starts_with("refs/tags/")).count(),
            clone_url: format!("{}/{}/{}.git", self.shared.public_url, meta.username, meta.repo),
            conflicts: conflicts.keys().cloned().collect(),
            language: None,
            commits: 0,
            // shown only as a fork of what it names: that username's account
            // in the names log, and a public repository of theirs served here
            fork_of: meta.fork_of.as_ref().filter(|f| self.fork_holds(f)).map(|f| format!("{}/{}", f.username, f.repo)),
            // members' only, as an app counts them
            stars: talk.shown.stars.iter().filter(|s| self.names.name_of(&s.who).is_some()).count(),
        };
        let stars = card.stars;
        let people: BTreeMap<Key, String> = crate::talk::people(&talk.shown).into_iter().filter_map(|k| Some((k, self.names.name_of(&k)?))).collect();
        let heads: BTreeSet<String> = talk.shown.threads.iter().filter_map(|t| t.revisions.last()).map(|r| hex(&r.head)).collect();
        let checks: BTreeMap<String, serde_json::Value> = if heads.is_empty() {
            BTreeMap::new()
        } else {
            let held = commonty_git::checks::Held::from_area(&mut live, signers, format!("{}/{repo}", meta.username));
            heads.into_iter().map(|h| (h.clone(), commonty_git::collabapp::checks_json(&held.checks, &h))).collect()
        };
        let mut left = BTreeMap::clone(&talk.left);
        if !lines.is_empty() {
            left.insert(hex(owner), lines.into_values().collect());
        }
        let key = (meta.username.clone(), commonty_git_core::name::repo_key(repo));
        // the search index, again when the default branch or the card moved;
        // it adds the card's language and commit count
        let head = want.get(&format!("refs/heads/{default_branch}")).cloned();
        let indexed = {
            let ix = self.shared.index.read().unwrap_or_else(|e| e.into_inner());
            ix.repos
                .get(&key)
                .filter(|r| Some(&r.commit) == head.as_ref() && r.card.same_base(&card))
                .map(|r| r.card.clone())
        };
        let card = match (indexed, head) {
            (Some(mut c), _) => {
                // only its stars moved: the search has them too
                if c.stars != stars {
                    c.stars = stars;
                    if let Some(r) = self.shared.index.write().unwrap_or_else(|e| e.into_inner()).repos.get_mut(&key) {
                        r.card.stars = stars;
                    }
                }
                c
            }
            (None, Some(h)) => {
                let r = Repo::open(&dir).map_err(|e| e.to_string())?;
                let id = gix::ObjectId::from_hex(h.as_bytes()).map_err(|e| e.to_string())?;
                let ix = RepoIndex::build(&r, card, id).map_err(|e| e.to_string())?;
                let _ = Index::save(&ix, &self.shared.state.join("index"));
                let c = ix.card.clone();
                self.shared.index.write().unwrap_or_else(|e| e.into_inner()).put(ix);
                c
            }
            (None, None) => card,
        };
        let mut s = self.shared.served.write().unwrap_or_else(|e| e.into_inner());
        // one name, one owner: another owner's claim to it was refused above
        s.repos.insert(
            key.clone(),
            Entry {
                owner: *owner,
                dir: dir.clone(),
                card,
                conflicts,
                lfs,
                runs: Arc::new(runs),
                releases: Arc::new(releases),
                packages: Arc::new(packages),
                space: Space(space.clone()),
                rid: meta.rid,
                meta: Arc::new(meta.encode()),
                tips: Arc::new(want.keys().filter_map(|r| l.head(r)).map(|(_, t)| t.encode()).collect()),
                left: Arc::new(left),
                talk,
                people: Arc::new(people),
                checks: Arc::new(checks),
                kept: Space(kept.clone()),
            },
        );
        drop(s);
        Ok(Some(key))
    }

    // The Git LFS objects to serve for a repository whose refs are `want`:
    // those a pointer in a served commit names, whose parts in the owner's
    // space hash, whole, to the oid and come to the pointer's size. Worked
    // out again when the refs move; an object's parts are read once.
    fn lfs(
        &mut self,
        dir: &Path,
        git: &Git,
        live: &Public,
        want: &BTreeMap<String, String>,
        outputs: &BTreeMap<String, u64>,
    ) -> Result<BTreeMap<String, LfsObject>, String> {
        let file = dir.join("commonty-lfs.json");
        let mut st: LfsState = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let refs: String = want.iter().map(|(r, o)| format!("{o} {r}\n")).collect();
        let mut changed = false;
        if st.refs != refs || (st.refs.is_empty() && !want.is_empty()) {
            let tips: Vec<String> = want.values().cloned().collect::<BTreeSet<_>>().into_iter().collect();
            let blobs = git.blobs(&tips, &[])?;
            st.named = git.pointers(&blobs)?.into_iter().map(|(_, oid, n)| (oid, n)).collect();
            st.refs = refs;
            changed = true;
        }
        let space = live.stores.first().cloned();
        let Some(space) = space else { return Ok(BTreeMap::new()) };
        // what may be served: objects a served pointer names, and the
        // outputs of the repository's signed CI runs
        let mut named = st.named.clone();
        for (oid, size) in outputs {
            named.entry(oid.clone()).or_insert(*size);
        }
        // an object nothing names, or whose parts went, is not served
        let before = st.served.len();
        st.served.retain(|oid, o| {
            named.get(oid) == Some(&o.size) && o.parts.iter().all(|(n, _)| space.exists(n).unwrap_or(false))
        });
        changed |= st.served.len() != before;
        let sets = live.parts("lfs");
        for (oid, size) in &named {
            if st.served.contains_key(oid) {
                continue;
            }
            for ((id, total), have) in sets.range((oid.clone(), 0)..=(oid.clone(), u32::MAX)) {
                if id != oid || commonty_git::area::parts_for(*size) != *total as u64 {
                    continue;
                }
                // by the set listed: parts put back are read again; the
                // pass's budget bounds what new listings can cost
                // the repository's own (its folder names owner and repository)
                let key = format!(
                    "{} {oid} {}",
                    dir.display(),
                    commonty_git::record::hex(blake3::hash(format!("{total} {have:?}").as_bytes()).as_bytes())
                );
                if self.bad.contains_key(&key) {
                    continue;
                }
                // at least one whole read of the object must fit
                if self.budget < *size {
                    break;
                }
                match check_lfs(space.as_ref(), live.base(), oid, *size, *total, have, &mut self.budget) {
                    Check::Served(o) => {
                        st.served.insert(oid.clone(), o);
                        changed = true;
                        break;
                    }
                    Check::Bad => {
                        self.bad.insert(key, std::time::Instant::now());
                    }
                    // the owner's share ran out: the next pass goes on
                    Check::Later => break,
                }
            }
        }
        if changed {
            let b = serde_json::to_vec(&st).map_err(|e| e.to_string())?;
            std::fs::write(&file, b).map_err(|e| e.to_string())?;
        }
        Ok(st.served)
    }
}

// A repository's CI runs in the owner's space: valid records only, the
// newest of each run, deleted ones left out, newest run first
fn ci_runs(live: &mut Public, owner: &Key, repo: &str, signers: &commonty_storage::keys::Signers) -> Vec<RunRecord> {
    let all: Vec<_> = live
        .names("ci")
        .into_iter()
        .take(MOST_RUN_RECORDS)
        .filter_map(|n| {
            let b = live.get(&format!("ci/{n}")).ok()?;
            let id = commonty_git::record::id_of(&b);
            (hex(&id) == n).then_some(())?;
            let r = RunRecord::decode(&b)?;
            r.valid(owner, repo, signers).then_some((id, r))
        })
        .collect();
    let mut runs: Vec<RunRecord> = commonty_git::record::newest_runs(all)
        .into_values()
        .map(|(_, r)| r)
        .filter(|r| !r.deleted)
        .collect();
    runs.sort_by(|a, b| (b.started, &b.run).cmp(&(a.started, &a.run)));
    runs
}

// records read for one repository's runs in a pass, at most
const MOST_RUN_RECORDS: usize = 4096;

// One set of an object's parts, read part by part: each part's bytes must
// hash to the BLAKE3 its name carries, and the whole to the oid and the size.
fn check_lfs(
    space: &dyn PieceStore,
    base: &str,
    oid: &str,
    size: u64,
    total: u32,
    have: &BTreeMap<u32, BTreeSet<String>>,
    budget: &mut u64,
) -> Check {
    if have.len() != total as usize {
        return Check::Bad;
    }
    let ran_out = std::cell::Cell::new(false);
    // where a part has more than one listed hash (one made up), each read
    // and kept only if its bytes match its name; each choice of those
    // each part at exactly its length, counted against the owner's share
    let read = |name: &str, i: u64, budget: &mut u64| -> Option<Vec<u8>> {
        let len = commonty_git::area::part_len(size, i);
        if *budget < len + 1 {
            ran_out.set(true);
            return None;
        }
        *budget -= len + 1;
        commonty_git::area::get_part(space, name, len)
    };
    let mut ok = |i: u32, ph: &str| {
        let name = format!("{base}lfs/{oid}.{total}.{i}.{ph}");
        read(&name, i as u64, budget).is_some_and(|b| commonty_git::record::hex(blake3::hash(&b).as_bytes()) == ph)
    };
    let choices = match commonty_git::area::combos(have, &mut ok) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("commonty-git-box: {oid}: {e}");
            return Check::Bad;
        }
    };
    'choices: for choice in choices {
        let mut h = Sha256::new();
        let mut n = 0u64;
        let mut parts = Vec::new();
        for (i, ph) in choice.iter().enumerate() {
            let name = format!("{base}lfs/{oid}.{total}.{i}.{ph}");
            let Some(b) = read(&name, i as u64, budget) else { continue 'choices };
            if commonty_git::record::hex(blake3::hash(&b).as_bytes()) != *ph {
                continue 'choices;
            }
            h.update(&b);
            n += b.len() as u64;
            parts.push((name, ph.clone()));
        }
        if commonty_git::record::hex(&h.finalize()) == oid && n == size {
            return Check::Served(LfsObject { size, parts });
        }
    }
    if ran_out.get() {
        Check::Later
    } else {
        Check::Bad
    }
}

enum Check {
    Served(LfsObject),
    // the parts listed are not the object
    Bad,
    // not read through: the owner's share of this pass ran out
    Later,
}
