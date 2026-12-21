//! The in-memory stand-ins the screens and tests use until the store is on
//! Pages' engine and numbers come from the users Worker: an access record
//! that is a list, and blocks this device gives itself. Not for keeping
//! anything: nothing here is saved or sent
use crate::model::{Kind, Rung};
use crate::numbers::{Block, BLOCK};
use crate::store::{Access, BlockCheck, Person};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct LocalAccess {
    pub people: Mutex<Vec<(Person, Rung)>>,
    /// each account's devices; an account named here alone has `<account>-d`
    pub devices: Mutex<HashMap<String, Vec<String>>>,
}

impl LocalAccess {
    pub fn with(people: Vec<(Person, Rung)>) -> Arc<LocalAccess> {
        Arc::new(LocalAccess { people: Mutex::new(people), devices: Mutex::default() })
    }
    pub fn add_device(&self, account: &str, device: &str) {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).entry(account.into()).or_default().push(device.into());
    }
    pub fn set(&self, account: &str, rung: Rung) {
        let mut p = self.people.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(x) = p.iter_mut().find(|x| x.0.account == account) {
            x.1 = rung;
        }
    }
}

impl Access for LocalAccess {
    fn rung(&self, account: &str, _position: u64) -> Rung {
        self.people.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|p| p.0.account == account).map_or(Rung::None, |p| p.1)
    }
    fn kind(&self, account: &str) -> Kind {
        self.people.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|p| p.0.account == account).map_or(Kind::Person, |p| p.0.kind)
    }
    fn people(&self) -> Vec<Person> {
        self.people.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|p| p.0.clone()).collect()
    }
    fn holds(&self, account: &str, device: &str) -> bool {
        match self.devices.lock().unwrap_or_else(|e| e.into_inner()).get(account) {
            Some(d) => d.iter().any(|x| x == device),
            None => device == format!("{account}-d"),
        }
    }
}

/// Blocks "signed" `local`: only this stand-in takes them
pub struct LocalBlocks;

impl BlockCheck for LocalBlocks {
    fn valid(&self, b: &Block) -> bool {
        b.sig == "local"
    }
}

/// A counter per team, as the users Worker keeps one
#[derive(Default)]
pub struct LocalCounter {
    last: Mutex<HashMap<String, u64>>,
}

impl LocalCounter {
    pub fn give(&self, team: &str, device: &str) -> Block {
        let mut m = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let last = m.entry(team.to_string()).or_insert(0);
        let first = *last + 1;
        *last += BLOCK;
        Block { team: team.into(), first, last: *last, device: device.into(), sig: "local".into() }
    }
}

/// Git's records as a list, for the tests and the walk: what a device
/// would fold from each repository it can read
#[derive(Default)]
pub struct LocalGit {
    inner: Mutex<GitInner>,
}

#[derive(Default)]
struct GitInner {
    repos: Vec<crate::links::Repo>,
    pulls: HashMap<String, Vec<crate::links::Pull>>,
    branches: HashMap<String, Vec<String>>,
    issues: HashMap<String, Vec<crate::links::GitIssue>>,
    version: u64,
}

impl LocalGit {
    fn with<R>(&self, f: impl FnOnce(&mut GitInner) -> R) -> R {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.version += 1;
        f(&mut g)
    }
    pub fn add_repo(&self, id: &str, name: &str) {
        self.with(|g| g.repos.push(crate::links::Repo { id: id.into(), name: name.into(), default_branch: "main".into() }));
    }
    pub fn forget_repo(&self, id: &str) {
        self.with(|g| g.repos.retain(|r| r.id != id));
    }
    /// a pull request opened or changed
    pub fn put_pull(&self, repo: &str, p: crate::links::Pull) {
        self.with(|g| {
            let l = g.pulls.entry(repo.into()).or_default();
            l.retain(|x| x.number != p.number);
            l.push(p);
        });
    }
    pub fn set_state(&self, repo: &str, n: u64, state: crate::links::PullState) {
        self.with(|g| {
            if let Some(p) = g.pulls.get_mut(repo).and_then(|l| l.iter_mut().find(|p| p.number == n)) {
                p.state = state;
            }
        });
    }
    pub fn push_branch(&self, repo: &str, name: &str) {
        self.with(|g| g.branches.entry(repo.into()).or_default().push(name.into()));
    }
    pub fn put_issue(&self, repo: &str, i: crate::links::GitIssue) {
        self.with(|g| g.issues.entry(repo.into()).or_default().push(i));
    }
    fn read<R: Default>(&self, repo: &str, f: impl FnOnce(&GitInner) -> R) -> R {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !g.repos.iter().any(|r| r.id == repo) {
            return R::default();
        }
        f(&g)
    }
}

impl crate::links::GitView for LocalGit {
    fn repos(&self) -> Vec<crate::links::Repo> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).repos.clone()
    }
    fn pulls(&self, repo: &str) -> Vec<crate::links::Pull> {
        self.read(repo, |g| g.pulls.get(repo).cloned().unwrap_or_default())
    }
    fn branches(&self, repo: &str) -> Vec<String> {
        self.read(repo, |g| g.branches.get(repo).cloned().unwrap_or_default())
    }
    fn issues(&self, repo: &str) -> Vec<crate::links::GitIssue> {
        self.read(repo, |g| g.issues.get(repo).cloned().unwrap_or_default())
    }
    fn version(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).version
    }
}

/// Pages, Files and Photos this device opens, as a list
#[derive(Default)]
pub struct LocalLibrary {
    /// (id, title, kind "page" | "file" | "photo")
    pub items: Mutex<Vec<(String, String, String)>>,
}

impl LocalLibrary {
    pub fn add(&self, id: &str, title: &str, kind: &str) {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).push((id.into(), title.into(), kind.into()));
    }
    fn find(&self, id: &str, kinds: &[&str]) -> Option<String> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|x| x.0 == id && kinds.contains(&x.2.as_str())).map(|x| x.1.clone())
    }
}

impl crate::links::Library for LocalLibrary {
    fn page_title(&self, page: &str) -> Option<String> {
        self.find(page, &["page"])
    }
    fn file_name(&self, file: &str, photo: bool) -> Option<String> {
        self.find(file, if photo { &["photo"] } else { &["file"] })
    }
    fn offer(&self) -> Vec<(String, String, String)> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
