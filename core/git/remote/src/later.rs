//! What a person changes of a repository that has just gone private on another
//! of their devices, while its files are still on their way from there: kept
//! on this device, shown as made, and written once the record it follows is
//! here (docs/design/git.md, Purging the public copy). Written before that,
//! it would follow a record nobody here has seen.
use crate::app::Local;
use crate::device::Settings;
use crate::repo::{self, Fresh};
use crate::storage::Storage;
use commonty_git_core::name::{repo_key, repo_ok, same_repo};
use commonty_git_view::search::{Card, Coming};
use commonty_storage::kept;
use std::collections::BTreeMap;
use std::path::Path;

/// What one repository waits for; a field changed again is changed here
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Later {
    // the repository's id where it had one: another of the name is not it
    pub rid: Option<[u8; 16]>,
    pub description: Option<String>,
    pub topics: Option<Vec<String>>,
    pub default_branch: Option<String>,
    pub public: Option<bool>,
    pub name: Option<String>,
    // why it could not be written when its turn came
    pub said: Option<String>,
}

impl Later {
    fn with(&mut self, w: &Later) {
        self.description = w.description.clone().or(self.description.take());
        self.topics = w.topics.clone().or(self.topics.take());
        self.default_branch = w.default_branch.clone().or(self.default_branch.take());
        self.public = w.public.or(self.public);
        self.name = w.name.clone().or(self.name.take());
    }
    // what `w` says anew
    fn without(&mut self, w: &Later) {
        if w.description.is_some() {
            self.description = None;
        }
        if w.topics.is_some() {
            self.topics = None;
        }
        if w.default_branch.is_some() {
            self.default_branch = None;
        }
        if w.public.is_some() {
            self.public = None;
        }
        if w.name.is_some() {
            self.name = None;
        }
    }
    // what `w` was, once it is written: one changed meanwhile still waits
    fn written(&mut self, w: &Later) {
        if w.description.is_some() && self.description == w.description {
            self.description = None;
        }
        if w.topics.is_some() && self.topics == w.topics {
            self.topics = None;
        }
        if w.default_branch.is_some() && self.default_branch == w.default_branch {
            self.default_branch = None;
        }
        if w.public.is_some() && self.public == w.public {
            self.public = None;
        }
        if w.name.is_some() && self.name == w.name {
            self.name = None;
        }
    }
}

type All = BTreeMap<String, Later>;

fn read(dir: &Path) -> Result<All, String> {
    let file = dir.join("later.json");
    let all = kept::read_twice(&file, |b| serde_json::from_slice(b).ok());
    all.map(Option::unwrap_or_default).map_err(|e| repo::kept_error("changes that wait on this device", &file, &e))
}

fn change<T>(dir: &Path, f: impl FnOnce(&mut All) -> T) -> Result<T, String> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let before = read(dir)?;
    let mut all = before.clone();
    let r = f(&mut all);
    all.retain(|_, l| *l != Later { rid: l.rid, said: l.said.clone(), ..Default::default() });
    if all != before {
        let b = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
        kept::write_twice(&dir.join("later.json"), &b).map_err(|e| e.to_string())?;
    }
    Ok(r)
}

pub(crate) fn of(dir: &Path, repo: &str) -> Result<Option<Later>, String> {
    Ok(read(dir)?.remove(&repo_key(repo)))
}

/// A card with what waits: a description, topics and a default branch as they
/// will be, a new name and going public said beside what is there now
pub(crate) fn shown(dir: &Path, card: &mut Card) {
    let l = of(dir, &card.name).unwrap_or_else(|e| {
        eprintln!("git: {e}");
        None
    });
    let Some(l) = l else { return };
    if let Some(d) = l.description {
        card.description = d;
    }
    if let Some(t) = l.topics {
        card.topics = t;
    }
    if let Some(b) = l.default_branch {
        card.default_branch = b;
    }
    if l.name.is_some() || l.public == Some(true) {
        card.coming = Some(Coming { name: l.name, public: l.public == Some(true), said: l.said });
    }
}

/// Nothing waits for a repository that is deleted
pub(crate) fn gone(dir: &Path, repo: &str) {
    if let Err(e) = change(dir, |all| all.remove(&repo_key(repo))) {
        eprintln!("git {repo}: what waited for it is not forgotten: {e}");
    }
}

/// Keeps `what` for when the repository's private record is here; false when
/// it is, and the change is made now (it replaces what waited of the same)
pub(crate) fn keep(c: &mut dyn Storage, local: &Local, repo: &str, what: Later) -> Result<bool, String> {
    let waits = repo::awaited(c, repo);
    if !waits {
        finish(c, local);
        change(&local.dir, |all| {
            if let Some(l) = all.get_mut(&repo_key(repo)) {
                l.without(&what);
            }
        })?;
        return Ok(false);
    }
    let (_, mut m) = repo::locate(c, repo).0.ok_or("no such repository")?;
    let rid = m.rid;
    if let Some(to) = &what.name {
        if !repo_ok(to.as_bytes()) {
            return Err(repo::NAMES.into());
        }
        if let (false, Some((_, there))) = (same_repo(repo, to), repo::locate(c, to).0) {
            return Err(format!("{} is there already", there.repo));
        }
    }
    let signer = c.device_key();
    repo::described(&mut m, what.description.clone(), what.topics.clone(), what.default_branch.clone());
    if !m.clone().sign(signer.as_ref()).valid(&c.owner(), repo, &c.signers()) {
        return Err(repo::DESCRIBED.into());
    }
    change(&local.dir, |all| {
        let l = all.entry(repo_key(repo)).or_default();
        if l.rid != rid {
            *l = Later { rid, ..Default::default() };
        }
        l.with(&what);
        // back to what it is now: nothing waits
        if l.name.as_deref() == Some(m.repo.as_str()) {
            l.name = None;
        }
        if l.public == Some(false) {
            l.public = None;
        }
        l.said = None;
    })?;
    local.forget(repo);
    Ok(true)
}

/// Writes what waited, for each repository whose record is here by now. What
/// cannot be written stays, with the reason
pub(crate) fn finish(c: &mut dyn Storage, local: &Local) {
    let all = match read(&local.dir) {
        Ok(all) => all,
        Err(e) => {
            eprintln!("git: {e}");
            return;
        }
    };
    for (key, l) in all {
        let Some((_, m)) = repo::locate(c, &key).0 else { continue };
        if l.rid.is_some() && m.rid != l.rid {
            gone(&local.dir, &key);
            continue;
        }
        if repo::awaited(c, &key) {
            continue;
        }
        if let Err(e) = write(c, local, &m.repo, &l) {
            eprintln!("git {key}: a change still waits: {e}");
            let kept = change(&local.dir, |all| {
                if let Some(l) = all.get_mut(&key) {
                    l.said = Some(e);
                }
            });
            if let Err(e) = kept {
                eprintln!("git {key}: {e}");
            }
        }
        local.forget(&m.repo);
        local.forget_cards();
    }
}

fn write(c: &mut dyn Storage, local: &Local, repo: &str, l: &Later) -> Result<(), String> {
    let fresh = |c: &dyn Storage| Ok::<_, String>(Fresh::with(repo::reached_all(c), Settings::seen(&local.dir, repo)?, crate::order::get(&c.owner())));
    let written = |w: Later| {
        change(&local.dir, |all| {
            if let Some(l) = all.get_mut(&repo_key(repo)) {
                l.written(&w);
            }
        })
    };
    let of = Later { description: l.description.clone(), topics: l.topics.clone(), default_branch: l.default_branch.clone(), ..Default::default() };
    if of != Later::default() {
        let f = fresh(c)?;
        let m = repo::describe(c, repo, of.description.clone(), of.topics.clone(), of.default_branch.clone(), &f)?;
        Settings::remember(&local.dir, repo, m.seq)?;
        written(of)?;
    }
    if l.public == Some(true) {
        let f = fresh(c)?;
        local.moved(c, repo, true, &f, false)?;
        written(Later { public: l.public, ..Default::default() })?;
    }
    if let Some(to) = &l.name {
        let f = fresh(c)?;
        local.renamed(c, repo, to, &f, false)?;
        written(Later { name: l.name.clone(), ..Default::default() })?;
    }
    Ok(())
}
