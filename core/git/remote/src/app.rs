// The app's side (git.md, API: the window's command `git`): the member's
// own repositories, private ones included, read from copies on this device.
// Each is mirrored from storage (or the boxes, for a public one) into a bare
// repository in the app's folder: packs taken in by git, refs set to the
// signed tips. The answers have the shapes the box's API gives.

use crate::device::Settings;
use crate::gitcli::Git;
use crate::repo::{self, Fresh, Loaded};
pub use commonty_git_view::search::Card;
use commonty_git_view::search::{Index, RepoIndex};
use commonty_git_view::{Error as ViewError, RefInfo, Repo};
use crate::storage::Storage;
use serde::Deserialize;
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
    Visibility { repo: String, public: bool },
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
    Create {
        repo: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        public: bool,
    },
    Rename { repo: String, to: String },
    Delete { repo: String },
    NewBranch { repo: String, name: String, from: String },
    DeleteBranch { repo: String, name: String },
    // CI runs, releases and caches (docs/design/ci.md)
    Runs { repo: String },
    RunDelete { repo: String, run: String },
    // a run's output, or a release's file, saved to the computer's Downloads
    RunSave { repo: String, run: String, name: String },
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
    },
    ReleaseDelete { repo: String, tag: String },
    ReleaseSave { repo: String, tag: String, name: String },
    Packages { repo: String },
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
    // a GET of the site's API, made by the app for the page
    Public {
        path: String,
        #[serde(default)]
        query: BTreeMap<String, String>,
    },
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

    #[cfg(not(target_os = "android"))]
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

    #[cfg(target_os = "android")]
    fn init(&self) -> Result<(), String> {
        crate::gixops::init_bare(&self.dir)
    }

    fn index_pack(&self, pack: &[u8]) -> Result<(), String> {
        if cfg!(target_os = "android") {
            crate::gixops::index_pack(&self.dir, pack)
        } else {
            Git::at(&self.dir).index_pack(pack)
        }
    }

    fn has(&self, oid: &str) -> bool {
        if cfg!(target_os = "android") {
            crate::gixops::has(&self.dir, oid)
        } else {
            Git::at(&self.dir).has(oid)
        }
    }

    fn set_refs(&self, want: &BTreeMap<String, String>) -> Result<bool, String> {
        if cfg!(target_os = "android") {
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
static MIRRORED: std::sync::Mutex<BTreeMap<PathBuf, Mirrored>> = std::sync::Mutex::new(BTreeMap::new());
// pushes made in this process, by owner and repository
static PUSHES: std::sync::Mutex<BTreeMap<(crate::record::Key, String), u64>> = std::sync::Mutex::new(BTreeMap::new());

// a push to the repository went through this process: its kept card is old
pub fn moved(owner: &crate::record::Key, repo: &str) {
    *PUSHES.lock().unwrap_or_else(|e| e.into_inner()).entry((*owner, commonty_git_core::name::repo_key(repo))).or_insert(0) += 1;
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
}

// A file name in the computer's Downloads folder, not one already there:
// "name", then "name (2)", ... Only the last part of `name` is used.
fn downloads(name: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).ok_or("no home folder to save into")?;
    let dir = PathBuf::from(home).join("Downloads");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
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

fn view(e: ViewError) -> String {
    e.to_string()
}

fn to_json<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

impl Local {
    pub fn new(dir: &Path, username: &str) -> Local {
        Local {
            dir: dir.to_path_buf(),
            username: username.to_string(),
            site: None,
            github: "https://github.com".into(),
            github_api: "https://api.github.com".into(),
        }
    }

    pub fn with_github(mut self, url: &str, api: &str) -> Local {
        self.github = url.trim_end_matches('/').to_string();
        self.github_api = api.trim_end_matches('/').to_string();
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

    // The repository brought up to date from storage or the boxes, as far
    // as they answer; offline, the copy as it was. Its card.
    pub fn mirror(&self, c: &mut dyn Storage, repo: &str) -> Result<(Card, BTreeMap<String, String>), String> {
        let dir = self.bare(repo);
        let stamped = stamp(c, repo);
        let got = self.fill(c, repo).and_then(|(l, want)| {
            let meta = l.meta.clone().map(|(_, m)| m).ok_or("no such repository")?;
            self.card(repo, &dir, &l, &want, meta)
        });
        let mut m = MIRRORED.lock().unwrap_or_else(|e| e.into_inner());
        match &got {
            Ok((card, conflicts)) => {
                m.insert(dir, (card.clone(), conflicts.clone(), stamped));
            }
            Err(_) => {
                m.remove(&dir);
            }
        }
        got
    }

    // The card and conflict branches as the copy last had them, without
    // asking storage; mirrored first only when this app has not yet
    pub fn known(&self, c: &mut dyn Storage, repo: &str) -> Result<(Card, BTreeMap<String, String>), String> {
        let dir = self.bare(repo);
        let hit = MIRRORED.lock().unwrap_or_else(|e| e.into_inner()).get(&dir).cloned();
        match hit {
            Some((card, conflicts, s)) if dir.join("HEAD").exists() && s == stamp(c, repo) => Ok((card, conflicts)),
            _ => self.mirror(c, repo),
        }
    }

    // A read from the copy as it is; if the copy cannot answer (a branch
    // pushed since by git, say) it is brought up to date and asked again
    fn read_copy(&self, c: &mut dyn Storage, repo: &str, read: &CopyRead) -> Result<Value, String> {
        let dir = self.bare(repo);
        let cached = MIRRORED.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&dir);
        let (card, conflicts) = self.known(c, repo)?;
        match read(&card, &conflicts) {
            Err(_) if cached => {
                let (card, conflicts) = self.mirror(c, repo)?;
                read(&card, &conflicts)
            }
            r => r,
        }
    }

    pub fn forget(&self, repo: &str) {
        MIRRORED.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.bare(repo));
    }

    // The copy brought up to date, a repository with no record yet
    // included: what checked out, and the refs the copy has the commits of
    pub fn fill(&self, c: &mut dyn Storage, repo: &str) -> Result<(Loaded, BTreeMap<String, String>), String> {
        if !commonty_git_core::name::repo_ok(repo.as_bytes()) {
            return Err("not a repository name".into());
        }
        let owner = c.owner();
        let signers = c.signers();
        let (_, public) = repo::locate(c, repo);
        let kept = self.kept(repo);
        std::fs::create_dir_all(&kept).map_err(|e| e.to_string())?;
        let dir = self.bare(repo);
        let git = Ops::at(&dir);
        if !dir.join("HEAD").exists() {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            git.init()?;
        }
        let mut area = repo::area(c, repo, public);
        let l = Loaded::load(area.as_mut(), &owner, repo, &signers).with_kept(&kept, &owner, repo, &signers);
        if let Some((_, m)) = &l.meta {
            let _ = Settings::remember(&self.dir, repo, m.seq);
        }
        let done_file = kept.join("packs");
        let mut done: BTreeSet<String> = std::fs::read_to_string(&done_file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        for p in area.packs() {
            if done.contains(&p) {
                continue;
            }
            match area.get_pack(&p) {
                Ok(bytes) => {
                    git.index_pack(&bytes)?;
                    done.insert(p);
                }
                // offline: what is here already is shown
                Err(_) => continue,
            }
        }
        drop(area);
        let text: String = done.iter().map(|p| format!("{p}\n")).collect();
        commonty_storage::boxes::atomic_write(&kept, "packs", text.as_bytes(), None).map_err(|e| e.to_string())?;
        let want: BTreeMap<String, String> = l.listing().into_iter().filter(|(_, o)| git.has(o)).collect();
        git.set_refs(&want)?;
        Ok((l, want))
    }

    fn card(
        &self,
        repo: &str,
        dir: &Path,
        l: &Loaded,
        want: &BTreeMap<String, String>,
        meta: crate::record::Meta,
    ) -> Result<(Card, BTreeMap<String, String>), String> {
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
        let card = Card {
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
        };
        // private repositories are searched here, on the device
        let head = want.get(&format!("refs/heads/{}", card.default_branch)).cloned();
        let ixdir = self.dir.join("index");
        let current = Index::load_one(&ixdir, &card.owner, repo);
        let card = match (current, head) {
            (Some(r), Some(h)) if r.commit == h && r.card.same_base(&card) => r.card,
            (_, Some(h)) => {
                let r = Repo::open(dir).map_err(view)?;
                let id = gix::ObjectId::from_hex(h.as_bytes()).map_err(|e| e.to_string())?;
                let ix = RepoIndex::build(&r, card, id).map_err(view)?;
                Index::save(&ix, &ixdir).map_err(|e| e.to_string())?;
                ix.card
            }
            (_, None) => card,
        };
        Ok((card, conflicts))
    }

    pub fn run(&self, c: &mut dyn Storage, a: Action) -> Result<Value, String> {
        let open = |repo: &str| Repo::open(&self.bare(repo)).map_err(view);
        match a {
            Action::Repos | Action::Refresh { repo: None } => {
                let fresh = matches!(a, Action::Refresh { .. });
                let repos = self.dir.join("repos");
                let mut cards: Vec<Card> = if fresh {
                    Vec::new()
                } else {
                    // the cards of the copies this app has, at once
                    let m = MIRRORED.lock().unwrap_or_else(|e| e.into_inner());
                    m.iter().filter(|(d, _)| d.parent() == Some(repos.as_path())).map(|(_, (card, _, _))| card.clone()).collect()
                };
                if cards.is_empty() {
                    let listed = repo::list(c);
                    for m in &listed {
                        let got = if fresh { self.mirror(c, &m.repo) } else { self.known(c, &m.repo) };
                        if let Ok((card, _)) = got {
                            cards.push(card);
                        }
                    }
                    // a repository gone since (deleted on another device) leaves the list
                    let names: BTreeSet<PathBuf> = listed.iter().map(|m| self.bare(&m.repo)).collect();
                    MIRRORED.lock().unwrap_or_else(|e| e.into_inner()).retain(|d, _| d.parent() != Some(repos.as_path()) || names.contains(d));
                }
                cards.sort_by(|a, b| b.updated.cmp(&a.updated).then(a.name.cmp(&b.name)));
                to_json(cards)
            }
            Action::Repo { repo } => to_json(self.known(c, &repo)?.0),
            Action::Refresh { repo: Some(repo) } => to_json(self.mirror(c, &repo)?.0),
            Action::Branches { repo } => self.refs(c, &repo, "refs/heads/"),
            Action::Tags { repo } => self.refs(c, &repo, "refs/tags/"),
            Action::Tree { repo, reference, path } => self.read_copy(c, &repo, &|card, _| {
                to_json(open(&repo)?.tree(reference.as_deref(), &card.default_branch, path.as_deref().unwrap_or("")).map_err(view)?)
            }),
            Action::Blob { repo, reference, path } => self.read_copy(c, &repo, &|card, _| {
                to_json(open(&repo)?.blob(reference.as_deref(), &card.default_branch, &path).map_err(view)?)
            }),
            Action::Commits { repo, reference, path, limit, after } => self.read_copy(c, &repo, &|card, _| {
                to_json(
                    open(&repo)?
                        .commits(reference.as_deref(), &card.default_branch, path.as_deref().unwrap_or(""), limit, after.as_deref())
                        .map_err(view)?,
                )
            }),
            Action::Commit { repo, id } => self.read_copy(c, &repo, &|_, _| to_json(open(&repo)?.commit_diff(&id).map_err(view)?)),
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
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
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
            Action::Create { repo, description, public } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
                let m = repo::create(c, &repo, &self.username, &description, public, &fresh)?;
                Settings::remember(&self.dir, &repo, m.seq)?;
                to_json(self.mirror(c, &repo)?.0)
            }
            Action::Rename { repo, to } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
                let m = repo::rename(c, &repo, &to, &fresh)?;
                self.forget(&repo);
                Settings::remember(&self.dir, &to, m.seq)?;
                to_json(self.mirror(c, &to)?.0)
            }
            Action::Delete { repo } => {
                self.forget(&repo);
                repo::delete(c, &repo)?;
                Index::forget(&self.username, &repo, &self.dir.join("index"));
                Ok(Value::Null)
            }
            Action::NewBranch { repo, name, from } => self.branch(c, &repo, &name, Some(&from)),
            Action::DeleteBranch { repo, name } => self.branch(c, &repo, &name, None),
            Action::Public { path, query } => self.public(&path, &query),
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
                Ok(Value::Array(list))
            }
            Action::RunDelete { repo, run } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
                crate::ci::delete(c, &repo, &run, &fresh)?;
                Ok(Value::Null)
            }
            Action::RunSave { repo, run, name } => {
                let dest = downloads(&name)?;
                crate::ci::read(c, &repo, &run, &name, &dest)?;
                Ok(serde_json::json!({ "path": dest }))
            }
            Action::Releases { repo } => to_json(crate::releases::list(c, &repo)?),
            Action::ReleaseNew { repo, tag, name, notes, prerelease } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
                let keep = crate::releases::list(c, &repo)?.into_iter().find(|r| r.tag == tag).map(|r| r.assets).unwrap_or_default();
                let r = crate::releases::publish(
                    c,
                    &repo,
                    crate::releases::New { name: if name.is_empty() { tag.clone() } else { name }, tag, notes, draft: false, prerelease, assets: keep, now: repo::now() },
                    &fresh,
                )?;
                to_json(r)
            }
            Action::ReleaseDelete { repo, tag } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
                crate::releases::delete(c, &repo, &tag, &fresh)?;
                Ok(Value::Null)
            }
            Action::ReleaseSave { repo, tag, name } => {
                let dest = downloads(&name)?;
                crate::releases::asset(c, &repo, &tag, &name, &dest)?;
                Ok(serde_json::json!({ "path": dest }))
            }
            Action::Packages { repo } => to_json(crate::packages::list(c, &repo)?),
            Action::PackageDelete { repo, kind, name, version } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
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
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
                let n = crate::caches::delete(c, &repo, &|e| key.as_ref().is_none_or(|k| &e.key == k), &fresh)?;
                Ok(serde_json::json!({ "deleted": n }))
            }
            Action::Actions { repo } => to_json(json!({ "pins": crate::actions::list(c, &repo)?, "core": crate::actions::core() })),
            Action::ActionUpdates { repo } => to_json(crate::actions::updates(c, self, &repo)?),
            Action::ActionUpdate { repo, uses, to } => to_json(crate::actions::take(c, self, &repo, &uses, &to)?),
            Action::ActionAdd { repo, uses } => to_json(crate::actions::add(c, self, &repo, &uses)?),
            Action::Visibility { repo, public } => {
                let fresh = Fresh::sync(c, Settings::seen(&self.dir, &repo));
                let m = repo::move_to(c, &repo, public, &fresh)?;
                Settings::remember(&self.dir, &repo, m.seq)?;
                to_json(self.mirror(c, &repo)?.0)
            }
        }
    }

    // a branch made or deleted: a signed tip record, as a push writes one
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
        let fresh = Fresh::sync(c, Settings::seen(&self.dir, repo));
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

    // the site's API, read for the page: only its GETs, nothing else
    pub fn public(&self, path: &str, query: &BTreeMap<String, String>) -> Result<Value, String> {
        let site = self.site.as_ref().ok_or("this app knows no git site")?;
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let plain = |p: &str| !p.is_empty() && p.len() <= 100 && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        let ok = parts.iter().all(|p| plain(p))
            && matches!(
                parts.as_slice(),
                ["repos", _, _]
                    | ["repos", _, _, "branches" | "tags" | "tree" | "blob" | "raw" | "readme" | "commits" | "last" | "paths" | "runs" | "releases" | "packages"]
                    | ["repos", _, _, "commit", _]
                    | ["users", _, "repos"]
                    | ["search", "repos" | "code"]
            );
        if !ok {
            return Err("not one of the site's reads".into());
        }
        let mut url = format!("{site}/api/v1/{}", parts.join("/"));
        let known = ["ref", "path", "limit", "after", "q", "page", "owner", "repo"];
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
        let mut r = agent.get(&url).call().map_err(|e| e.to_string())?;
        let body = r.body_mut().with_config().limit(32 << 20).read_to_string().map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&body).map_err(|_| "the site answered something else".to_string())?;
        if r.status().as_u16() != 200 {
            return Err(v["error"].as_str().unwrap_or("the site refused").to_string());
        }
        Ok(v)
    }

    fn refs(&self, c: &mut dyn Storage, repo: &str, prefix: &str) -> Result<Value, String> {
        self.read_copy(c, repo, &|_, conflicts| {
            let r = Repo::open(&self.bare(repo)).map_err(view)?;
            let mut out = Vec::new();
            for (name, id) in r.refs(prefix).map_err(view)? {
                out.push(RefInfo {
                    conflict_of: conflicts.get(&name).cloned(),
                    commit: r.summary(id).map_err(view)?,
                    name,
                });
            }
            Ok(json!(out))
        })
    }
}
