//! What an issue or a project links to in the person's other apps: pages,
//! files and photos, by their titles as this device can open them, and
//! repositories with their branches, pull requests and issues. Projects knows
//! none of those apps; the app gives it a `Beside` (app/tauri). They are read
//! with no memory in hand and behind the window, so a look at an issue never
//! waits for another app
use super::{carry, now, tell, together, who, with, Device, Open, Value, APP};
use commonty_projects::links::{self, From, GitIssue, GitView, Library, Pull, Repo, To};
use serde_json::json;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// A page, file or photo: its kind (`page`, `file` or `photo`) and its id there
pub type Thing = (&'static str, String);

/// A repository of the person's. It has an id from its first issue, pull
/// request or link on; `held`: what it holds, for one asked for and read whole
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub id: Option<String>,
    /// `owner/name`
    pub name: String,
    pub default_branch: String,
    #[serde(default)]
    pub held: Option<RepositoryHolds>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub struct RepositoryHolds {
    pub branches: Vec<String>,
    pub pulls: Vec<Pull>,
    pub issues: Vec<GitIssue>,
}

/// The person's pages, files, photos and repositories
pub trait Beside: Send + Sync {
    /// The titles of these; one that cannot be opened here is left out
    fn titles(&self, device: &Device, of: &BTreeSet<Thing>) -> Result<BTreeMap<Thing, String>, String>;
    /// Those whose title holds `text`, the best to offer first
    fn offer(&self, device: &Device, text: &str) -> Result<Vec<(Thing, String)>, String>;
    /// The id a link to this one keeps: one that stays its own, whatever
    /// becomes of what was offered
    fn lasting(&self, device: &Device, of: &Thing) -> Result<String, String> {
        let _ = device;
        Ok(of.1.clone())
    }
    /// Every repository, and what those with these ids hold
    fn repositories(&self, device: &Device, ids: &BTreeSet<String>) -> Result<Vec<Repository>, String>;
    /// The id of the repository of this name, made if it has none
    fn identify(&self, device: &Device, name: &str) -> Result<String, String>;
}

static BESIDE: OnceLock<Box<dyn Beside>> = OnceLock::new();

/// The app's other apps given to Projects, once, as it starts
pub fn beside(b: Box<dyn Beside>) {
    let _ = BESIDE.set(b);
}

pub(crate) fn here() -> bool {
    BESIDE.get().is_some()
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Titles(BTreeMap<Thing, String>);

impl Library for Titles {
    fn page_title(&self, page: &str) -> Option<String> {
        self.0.get(&("page", page.into())).cloned()
    }
    fn file_name(&self, file: &str, photo: bool) -> Option<String> {
        self.0.get(&(if photo { "photo" } else { "file" }, file.into())).cloned()
    }
    // what is offered is asked of the apps themselves (`offer`)
    fn offer(&self) -> Vec<(String, String, String)> {
        vec![]
    }
}

/// The linked repositories' records, as last read whole. One not read yet is
/// not among them: what cites it is then judged as by a person who cannot
/// read it, and nothing that holds is undone while this device is behind
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Records {
    repos: BTreeMap<String, (Repo, RepositoryHolds)>,
    version: u64,
}

impl GitView for Records {
    fn repos(&self) -> Vec<Repo> {
        self.repos.values().map(|r| r.0.clone()).collect()
    }
    fn pulls(&self, repo: &str) -> Vec<Pull> {
        self.repos.get(repo).map(|r| r.1.pulls.clone()).unwrap_or_default()
    }
    fn branches(&self, repo: &str) -> Vec<String> {
        self.repos.get(repo).map(|r| r.1.branches.clone()).unwrap_or_default()
    }
    fn issues(&self, repo: &str) -> Vec<GitIssue> {
        self.repos.get(repo).map(|r| r.1.issues.clone()).unwrap_or_default()
    }
    fn version(&self) -> u64 {
        self.version
    }
}

/// What is held of Git in a sitting
#[derive(Default)]
pub(crate) struct Followed {
    records: Records,
    at: Option<Instant>,
    // being read, and something changed since
    reading: bool,
    again: bool,
}

// a look at an issue reads them again only so often; a change in Git at once
const LOOKED: Duration = Duration::from_secs(30);

// one with no id yet, as the picker gives it back
const NAMED: &str = "name:";

/// The repositories a picker offers
pub(crate) fn repositories(device: &Device) -> Result<Value, String> {
    device.unlocked_here()?;
    let all = BESIDE.get().ok_or("nothing to link")?.repositories(device, &BTreeSet::new())?;
    Ok(json!({ "repos": all.into_iter().map(|r| json!({ "id": r.id.unwrap_or_else(|| format!("{NAMED}{}", r.name)), "name": r.name })).collect::<Vec<_>>() }))
}

fn linked(o: &mut Open) -> BTreeSet<String> {
    o.ws.iter().flat_map(|w| &w.teams).flat_map(|e| links::links(&e.team)).filter_map(|l| l.to.repo().map(String::from)).collect()
}

/// The linked repositories' records read again, and what they say written on
/// the issues they name; whether anything changed. `also`: one about to be linked
pub(crate) fn read_git(device: &Device, who: &str, also: Option<String>) -> Result<bool, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    let mut ids = sitting.memory(linked).ok_or("locked")?;
    ids.extend(also);
    if ids.is_empty() {
        return Ok(false);
    }
    let all = BESIDE.get().ok_or("nothing to link")?.repositories(device, &ids)?;
    let was = sitting.memory(|o: &mut Open| o.followed.records.clone()).ok_or("locked")?;
    let mut new = Records { repos: BTreeMap::new(), version: was.version };
    for r in all {
        let Some(id) = r.id.filter(|id| ids.contains(id)) else { continue };
        let before = was.repos.get(&id);
        let held = match (r.held, before) {
            (Some(mut h), before) => {
                // a pull request is never gone; one missing is of a box that
                // did not answer for it this time
                let have: BTreeSet<u64> = h.pulls.iter().map(|p| p.number).collect();
                h.pulls.extend(before.iter().flat_map(|b| &b.1.pulls).filter(|p| !have.contains(&p.number)).cloned());
                h
            }
            (None, Some(b)) => b.1.clone(),
            (None, None) => continue,
        };
        new.repos.insert(id.clone(), (Repo { id, name: r.name, default_branch: r.default_branch }, held));
    }
    let same = new == was;
    if !same {
        new.version += 1;
    }
    let shared = sitting
        .memory(|o: &mut Open| {
            o.followed.at = Some(Instant::now());
            o.followed.records = new.clone();
        })
        .ok_or("locked")
        .and_then(|()| {
            if same {
                return Ok(false);
            }
            with(device, who, |w| {
                let versions = |w: &commonty_projects::Workspace| w.teams.iter().filter(|e| together::is_space(&e.space)).map(|e| e.team.version).sum::<u64>();
                let held = versions(w);
                w.git = Arc::new(new);
                w.sync_git(now());
                versions(w) != held
            })
            .map_err(|_| "locked")
        })?;
    if shared {
        carry(device);
    }
    Ok(!same)
}

/// Git's records changed, or may have: read again behind the window, once at
/// a time, and once more when they changed meanwhile
pub fn git_changed(device: &Device) {
    follow(device, false);
}

fn follow(device: &Device, looked: bool) {
    if !here() {
        return;
    }
    let Some(sitting) = device.this_sitting() else { return };
    let begin = |o: &mut Open| {
        if o.ws.is_none() || (looked && o.followed.at.is_some_and(|a| a.elapsed() < LOOKED)) || linked(o).is_empty() {
            return false;
        }
        o.followed.again |= o.followed.reading;
        !std::mem::replace(&mut o.followed.reading, true)
    };
    if !sitting.memory(begin).unwrap_or(false) {
        return;
    }
    let began = device.behind(APP, |s| loop {
        match who(s.device()).and_then(|w| read_git(s.device(), &w, None)) {
            Ok(true) => {
                s.device().tell_page(APP);
                tell::news(s);
            }
            Ok(false) => {}
            Err(e) => eprintln!("projects: Git's records: {e}"),
        }
        let more = s.memory(|o: &mut Open| {
            o.followed.reading = std::mem::take(&mut o.followed.again);
            o.followed.reading
        });
        if more != Some(true) {
            return;
        }
    });
    if !began {
        let _ = sitting.memory(|o: &mut Open| o.followed.reading = false);
    }
}

fn thing(to: &To) -> Option<Thing> {
    match to {
        To::Page { page } => Some(("page", page.clone())),
        To::File { file, photo } => Some((if *photo { "photo" } else { "file" }, file.clone())),
        _ => None,
    }
}

/// What the picker offers
pub(crate) fn offer(device: &Device, text: &str) -> Result<Value, String> {
    device.unlocked_here()?;
    let found = BESIDE.get().ok_or("nothing to link")?.offer(device, text.trim())?;
    Ok(json!({ "items": found.into_iter().map(|((kind, id), title)| json!({ "id": id, "title": title, "kind": kind })).collect::<Vec<_>>() }))
}

/// Before a link is made: whether what it leads to can be opened here is
/// known first, and a repository with no id gets one. The action, with it
pub(crate) fn before<'a>(device: &Device, who: &str, action: &'a Value) -> Result<Cow<'a, Value>, String> {
    if !matches!(action["do"].as_str(), Some("link" | "linkFromGit")) || !here() {
        return Ok(Cow::Borrowed(action));
    }
    let mut action = Cow::Borrowed(action);
    if action["do"] == "linkFromGit" {
        // from a page of Git's: the repository by its name
        let id = BESIDE.get().ok_or("nothing to link")?.identify(device, action["repo"].as_str().unwrap_or(""))?;
        action.to_mut()["repo"] = json!(id);
        with(device, who, |_| ())?;
        read_git(device, who, Some(id))?;
        return Ok(action);
    }
    if let Some(name) = action["to"]["repo"].as_str().and_then(|r| r.strip_prefix(NAMED)) {
        let id = BESIDE.get().ok_or("nothing to link")?.identify(device, name)?;
        action.to_mut()["to"]["repo"] = json!(id);
    }
    if action["to"]["kind"] == "file" && action["to"]["photo"] != true {
        if let Some(file) = action["to"]["file"].as_str() {
            let id = BESIDE.get().ok_or("nothing to link")?.lasting(device, &("file", file.into()))?;
            action.to_mut()["to"]["file"] = json!(id);
        }
    }
    let Ok(to) = serde_json::from_value::<To>(action["to"].clone()) else { return Ok(action) };
    with(device, who, |_| ())?;
    if let Some(t) = thing(&to) {
        read(device, BTreeSet::from([t]))?;
    } else if let Some(repo) = to.repo() {
        let known = |o: &mut Open| o.followed.records.repos.contains_key(repo);
        if device.this_sitting().and_then(|s| s.memory(known)) != Some(true) {
            read_git(device, who, Some(repo.into()))?;
        }
    }
    Ok(action)
}

/// After a look at an issue's or a project's links: their titles are read
/// again behind the window, which draws again if one changed
pub(crate) fn after(device: &Device, action: &Value) {
    let id = action["id"].as_str().unwrap_or("").to_string();
    let from = match action["do"].as_str() {
        Some("issueLinks") => From::Issue(id),
        Some("projectLinks") => From::Project(id),
        _ => return,
    };
    if !here() {
        return;
    }
    follow(device, true);
    let linked = |o: &mut Open| -> BTreeSet<Thing> {
        o.ws.iter().flat_map(|w| &w.teams).flat_map(|e| links::links(&e.team)).filter(|l| l.from == from).filter_map(|l| thing(&l.to)).collect()
    };
    let of = device.this_sitting().and_then(|s| s.memory(linked)).unwrap_or_default();
    if of.is_empty() {
        return;
    }
    device.behind(APP, move |s| match read(s.device(), of) {
        Ok(true) => s.device().tell_page(APP),
        Ok(false) => {}
        // what was read before stands; the next look reads again
        Err(e) => eprintln!("projects: titles of what is linked: {e}"),
    });
}

/// The titles of these read and held for the workspace; whether one changed
fn read(device: &Device, of: BTreeSet<Thing>) -> Result<bool, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    let mut got = BESIDE.get().ok_or("nothing to link")?.titles(device, &of)?;
    sitting
        .memory(|o: &mut Open| {
            let was = o.titles.clone();
            for t in of {
                match got.remove(&t) {
                    Some(title) => o.titles.0.insert(t, title),
                    None => o.titles.0.remove(&t),
                };
            }
            if o.titles == was {
                return false;
            }
            if let Some(w) = o.ws.as_mut() {
                w.library = Arc::new(o.titles.clone());
            }
            true
        })
        .ok_or_else(|| "locked".into())
}
