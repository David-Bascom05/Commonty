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
use std::collections::{BTreeMap, BTreeSet};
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
    // going public: when the person asked for it (seconds since 1970), and the
    // commits its branches and tags were at then
    pub asked: u64,
    pub from: Vec<String>,
    // asked again, having waited too long: what was added since, where known
    pub again: Option<Again>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Again {
    pub commits: Option<u64>,
}

/// Going public later than this after the person asked for it is asked again
pub const ASKED_AGAIN: u64 = 24 * 3600;

impl Later {
    fn with(&mut self, w: &Later) {
        self.description = w.description.clone().or(self.description.take());
        self.topics = w.topics.clone().or(self.topics.take());
        self.default_branch = w.default_branch.clone().or(self.default_branch.take());
        if w.public.is_some() {
            self.public = w.public;
            (self.asked, self.from, self.again) = (w.asked, w.from.clone(), None);
        }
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
    let _one = crate::device::alone();
    let before = read(dir)?;
    let mut all = before.clone();
    let r = f(&mut all);
    all.retain(|_, l| {
        if l.public.is_none() {
            (l.asked, l.from, l.again) = Default::default();
        }
        *l != Later { rid: l.rid, said: l.said.clone(), ..Default::default() }
    });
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
        let public = l.public == Some(true);
        card.coming = Some(Coming { name: l.name.clone(), public, said: l.said.clone(), again: public && l.again.is_some(), commits: l.again.and_then(|a| a.commits) });
    }
}

/// Nothing waits for a repository that is deleted
pub(crate) fn ended(dir: &Path, repo: &str) -> Result<(), String> {
    change(dir, |all| all.remove(&repo_key(repo))).map(|_| ())
}

/// What the person now says otherwise, or takes back, no longer waits: before
/// anything else is done, so that it is never written first
pub(crate) fn replaced(local: &Local, repo: &str, what: &Later) -> Result<(), String> {
    let waited = change(&local.dir, |all| {
        let Some(l) = all.get_mut(&repo_key(repo)) else { return false };
        let before = l.clone();
        l.without(what);
        *l != before
    })?;
    if waited {
        local.forget(repo);
        local.forget_cards();
    }
    Ok(())
}

/// Keeps `what` for when the repository's private record is here; false when
/// it is, and the change is made now (it replaces what waited of the same).
/// What else waits is written at the next look, not before the change
pub(crate) fn keep(c: &mut dyn Storage, local: &Local, repo: &str, mut what: Later) -> Result<bool, String> {
    if !repo::awaited(c, repo) {
        replaced(local, repo, &what)?;
        return Ok(false);
    }
    if what.public == Some(true) {
        (what.asked, what.from) = (repo::now(), repo::left_public(c, repo));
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
            if let Err(e) = ended(&local.dir, &key) {
                eprintln!("git {key}: what waited for another of the name is not forgotten: {e}");
            }
            continue;
        }
        if repo::awaited(c, &key) {
            continue;
        }
        if let Err(e) = write(c, local, &m.repo) {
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

// Each step reads anew what still waits: something taken back since the last
// one is not written
fn write(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<(), String> {
    let fresh = |c: &dyn Storage| Ok::<_, String>(Fresh::with(repo::reached_all(c), Settings::seen(&local.dir, repo)?, crate::order::get(&c.owner())));
    let waits = || Ok::<_, String>(of(&local.dir, repo)?.unwrap_or_default());
    let written = |w: Later| {
        change(&local.dir, |all| {
            if let Some(l) = all.get_mut(&repo_key(repo)) {
                l.written(&w);
            }
        })
    };
    let l = waits()?;
    let of = Later { description: l.description, topics: l.topics, default_branch: l.default_branch, ..Default::default() };
    if of != Later::default() {
        let f = fresh(c)?;
        let m = repo::describe(c, repo, of.description.clone(), of.topics.clone(), of.default_branch.clone(), &f)?;
        Settings::remember(&local.dir, repo, m.seq)?;
        written(of)?;
    }
    let l = waits()?;
    if l.public == Some(true) {
        let now = repo::now();
        // (a clock set back says nothing of how long it was)
        if l.again.is_some() || now < l.asked || now - l.asked > ASKED_AGAIN {
            let again = Some(Again { commits: since(c, local, repo, &l.from) });
            change(&local.dir, |all| {
                if let Some(l) = all.get_mut(&repo_key(repo)).filter(|l| l.public == Some(true)) {
                    l.again = again;
                }
            })?;
        } else {
            let f = fresh(c)?;
            // read last: whatever else is asked above can take a while
            if waits()?.public == Some(true) {
                local.moved(c, repo, true, &f, false)?;
                written(Later { public: Some(true), ..Default::default() })?;
            }
        }
    }
    if let Some(to) = waits()?.name {
        let f = fresh(c)?;
        if waits()?.name.as_ref() == Some(&to) {
            local.renamed(c, repo, &to, &f, false)?;
            written(Later { name: Some(to), ..Default::default() })?;
        }
    }
    Ok(())
}

// How many commits its branches and tags have that `from` does not reach
fn since(c: &mut dyn Storage, local: &Local, repo: &str, from: &[String]) -> Option<u64> {
    let counted = local.fill(c, repo).and_then(|(_, refs)| {
        let git = crate::gitcli::Git::at(&local.bare(repo));
        // one a forced push took away is not there to count from
        let from: Vec<&String> = from.iter().filter(|o| git.has(o)).collect();
        if from.is_empty() {
            return Ok(None);
        }
        let mut ask: BTreeSet<String> = refs.into_values().collect();
        ask.extend(from.into_iter().map(|o| format!("^{o}")));
        let ask = ask.into_iter().map(|o| o + "\n").collect::<String>();
        let n = git.fed(&["rev-list", "--count", "--stdin"], ask.into_bytes())?;
        Ok(String::from_utf8_lossy(&n).trim().parse().ok())
    });
    counted.unwrap_or_else(|e| {
        eprintln!("git {repo}: its new commits are not counted: {e}");
        None
    })
}
