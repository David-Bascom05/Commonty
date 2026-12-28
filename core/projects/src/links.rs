//! Links from teams, projects and issues to Git, Pages, Files and Photos
//! (docs/design/projects.md, Integrations). Each link is one record keyed by
//! its two ends (its id is made from them, so two devices writing the same
//! link write the same record), added and removed like relations. Git keeps
//! its own issues; the two sides are joined only by links people set up,
//! and only a repository linked to an issue, its project or its team acts
//! on it (P8). A status change that names a pull request counts only with
//! Write and a role that may complete, and when the reader can read the
//! repository, only if Git's signed records agree (P9). Titles, branch
//! names and page names are never in a link: they are read from the other
//! side, and shown only to those who can open it (P10)
use crate::model::*;
use crate::rules::made_id;
use crate::store::{Entity, Key, Team};
use crate::words;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

/// What a link starts from
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "on", content = "id", rename_all = "lowercase")]
pub enum From {
    Team,
    Project(String),
    Issue(String),
}

/// What a link points at. Repositories are Git's opaque ids; a branch is
/// kept as a keyed hash of its name, so the team's records never hold it
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum To {
    Repo { repo: String },
    Branch { repo: String, branch: String },
    Pull { repo: String, pull: u64 },
    GitIssue { repo: String, number: u64 },
    Page { page: String },
    /// a file of Files, or of Photos
    File { file: String, photo: bool },
}

impl To {
    pub fn repo(&self) -> Option<&str> {
        match self {
            To::Repo { repo } | To::Branch { repo, .. } | To::Pull { repo, .. } | To::GitIssue { repo, .. } => Some(repo),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub id: String,
    pub from: From,
    pub to: To,
    /// a pull request link of the closing kind: merged, it closes the issue
    pub closes: bool,
    pub by: String,
    pub at: i64,
}

pub const MAX_REF: usize = 200;

fn short(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_REF && !s.chars().any(|c| c.is_control())
}

/// Whether a link's two ends go together: a team links only a repository;
/// a project a repository, pages and files; an issue anything
pub fn fits(from: &From, to: &To) -> bool {
    let refs_ok = match to {
        To::Repo { repo } | To::Pull { repo, .. } | To::GitIssue { repo, .. } => short(repo),
        To::Branch { repo, branch } => short(repo) && branch.len() == 32 && branch.bytes().all(|b| b.is_ascii_hexdigit()),
        To::Page { page } => short(page),
        To::File { file, .. } => short(file),
    };
    let from_ok = match from {
        From::Team => matches!(to, To::Repo { .. }),
        From::Project(p) => short(p) && matches!(to, To::Repo { .. } | To::Page { .. } | To::File { .. }),
        From::Issue(i) => short(i),
    };
    refs_ok && from_ok
}

pub fn link_id(from: &From, to: &To) -> String {
    let f = serde_json::to_string(from).unwrap_or_default();
    let t = serde_json::to_string(to).unwrap_or_default();
    made_id("commonty projects link v1", &[&f, &t])
}

/// The id of the link a record holds
pub(crate) fn id_of(v: &Value) -> Option<String> {
    let part = |k: &str| v.get(k).cloned();
    Some(link_id(&serde_json::from_value(part("from")?).ok()?, &serde_json::from_value(part("to")?).ok()?))
}

/// A branch as a link keeps it
pub fn branch_key(repo: &str, name: &str) -> String {
    made_id("commonty projects branch v1", &[repo, name])
}

/// The rung a write to a link needs: Manage for a team's or project's
/// repository, Write for the rest
pub fn needs(from: &From, to: &To) -> Rung {
    match (from, to) {
        (From::Team | From::Project(_), To::Repo { .. }) => Rung::Manage,
        _ => Rung::Write,
    }
}

/// The parsed value of a link's `link` register, when its id is its ends'
pub fn parse(id: &str, v: &Value) -> Option<(From, To)> {
    let from: From = serde_json::from_value(v.get("from")?.clone()).ok()?;
    let to: To = serde_json::from_value(v.get("to")?.clone()).ok()?;
    (fits(&from, &to) && link_id(&from, &to) == id).then_some((from, to))
}

/// The writes that add a link (or set its kind again)
pub fn add(from: &From, to: &To, closes: bool) -> Vec<(Key, Value)> {
    let id = link_id(from, to);
    let mut w = vec![
        (Key::new(Entity::Link, &id, "link"), json!({ "from": from, "to": to })),
        (Key::new(Entity::Link, &id, "removed"), json!(false)),
    ];
    if matches!(to, To::Pull { .. }) {
        w.push((Key::new(Entity::Link, &id, "closes"), json!(closes)));
    }
    w
}

/// Every link a team holds that is not removed
pub fn links(team: &Team) -> Vec<Link> {
    team.ids(Entity::Link)
        .into_iter()
        .filter_map(|id| {
            let r = team.reg(&Key::new(Entity::Link, &id, "link"))?;
            let (from, to) = parse(&id, &r.value)?;
            if team.reg(&Key::new(Entity::Link, &id, "removed")).and_then(|x| x.value.as_bool()) == Some(true) {
                return None;
            }
            let closes = team.reg(&Key::new(Entity::Link, &id, "closes")).and_then(|x| x.value.as_bool()).unwrap_or(false);
            Some(Link { id, from, to, closes, by: r.author.clone(), at: r.at })
        })
        .collect()
}

// ---- the other sides, as this device can read them ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PullState {
    Open,
    Draft,
    /// open, with a review asked for
    Review,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repo {
    pub id: String,
    /// `owner/name`, for showing
    pub name: String,
    pub default_branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub text: String,
    pub branch: String,
    pub base: String,
    pub state: PullState,
    /// its commits' messages
    pub messages: Vec<String>,
    /// passing, failing or running, as ci.md's checks say; empty if none
    pub checks: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitIssue {
    pub number: u64,
    pub title: String,
    pub open: bool,
}

/// Git's signed records as this device holds them (the folds of
/// core/git/core's `collab` for each repository it can read). Every answer
/// is empty for a repository it cannot read
pub trait GitView: Send + Sync {
    /// the repositories this device can read
    fn repos(&self) -> Vec<Repo>;
    fn pulls(&self, repo: &str) -> Vec<Pull>;
    fn branches(&self, repo: &str) -> Vec<String>;
    fn issues(&self, repo: &str) -> Vec<GitIssue>;
    /// moves on whenever any of the above may have changed
    fn version(&self) -> u64;
    /// whether the app gives Git's records at all: linking them and following
    /// what happens there is offered only then
    fn here(&self) -> bool {
        true
    }

    fn repo(&self, id: &str) -> Option<Repo> {
        self.repos().into_iter().find(|r| r.id == id)
    }
    fn readable(&self, id: &str) -> bool {
        self.repo(id).is_some()
    }
    fn pull(&self, repo: &str, n: u64) -> Option<Pull> {
        self.pulls(repo).into_iter().find(|p| p.number == n)
    }
    /// merged into the repository's default branch
    fn merged_into_default(&self, repo: &str, n: u64) -> bool {
        let Some(r) = self.repo(repo) else { return false };
        self.pull(repo, n).is_some_and(|p| p.state == PullState::Merged && p.base == r.default_branch)
    }
}

/// A device that holds no Git records
pub struct NoGit;

impl GitView for NoGit {
    fn repos(&self) -> Vec<Repo> {
        vec![]
    }
    fn pulls(&self, _: &str) -> Vec<Pull> {
        vec![]
    }
    fn branches(&self, _: &str) -> Vec<String> {
        vec![]
    }
    fn issues(&self, _: &str) -> Vec<GitIssue> {
        vec![]
    }
    fn version(&self) -> u64 {
        0
    }
    fn here(&self) -> bool {
        false
    }
}

/// Pages, Files and Photos as this device can open them: a title only for
/// what its keys open
pub trait Library: Send + Sync {
    fn page_title(&self, page: &str) -> Option<String>;
    fn file_name(&self, file: &str, photo: bool) -> Option<String>;
    /// what a picker offers: (id, title, kind "page" | "file" | "photo")
    fn offer(&self) -> Vec<(String, String, String)>;
    /// whether the app gives them at all, as `GitView::here`
    fn here(&self) -> bool {
        true
    }
}

pub struct NoLibrary;

impl Library for NoLibrary {
    fn page_title(&self, _: &str) -> Option<String> {
        None
    }
    fn file_name(&self, _: &str, _: bool) -> Option<String> {
        None
    }
    fn offer(&self) -> Vec<(String, String, String)> {
        vec![]
    }
    fn here(&self) -> bool {
        false
    }
}

// ---- what a status change citing Git must agree with (P9) ----

/// What a status change says moved it
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cite {
    pub repo: String,
    #[serde(default)]
    pub pull: Option<u64>,
    /// a branch's keyed hash
    #[serde(default)]
    pub branch: Option<String>,
    pub event: Event,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Event {
    Pushed,
    Review,
    Merged,
}

/// The status a status register names: a plain status id, or one citing Git
pub fn status_of(v: &Value) -> Option<&str> {
    v.as_str().or_else(|| v.get("status")?.as_str())
}

pub fn cite_of(v: &Value) -> Option<Cite> {
    serde_json::from_value(v.get("cite")?.clone()).ok()
}

/// Whether Git's records agree with a citation, as far as this device can
/// read them: a repository it cannot read is judged by rung alone
pub fn cite_holds(git: &dyn GitView, c: &Cite) -> bool {
    if !git.readable(&c.repo) {
        return true;
    }
    match (c.pull, &c.branch, c.event) {
        (Some(n), None, Event::Merged) => git.merged_into_default(&c.repo, n),
        (Some(n), None, Event::Review) => git.pull(&c.repo, n).is_some_and(|p| matches!(p.state, PullState::Review | PullState::Merged)),
        (Some(n), None, Event::Pushed) => git.pull(&c.repo, n).is_some_and(|p| p.state != PullState::Closed),
        (None, Some(b), Event::Pushed) => git.branches(&c.repo).iter().any(|x| &branch_key(&c.repo, x) == b),
        _ => false,
    }
}

// ---- status following (Linear's defaults, each step switchable) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Follow {
    pub pushed: bool,
    pub review: bool,
    pub merged: bool,
}

pub fn follow_of(team: &Team) -> Follow {
    let on = |f: &str| team.reg(&Key::new(Entity::Team, "", f)).and_then(|r| r.value.as_bool()).unwrap_or(true);
    Follow { pushed: on("gitPushed"), review: on("gitReview"), merged: on("gitMerged") }
}

/// The team's "In review" status, if it has one
pub fn review_status(team: &Team) -> Option<String> {
    let started: Vec<_> = team.statuses().into_iter().filter(|s| s.kind == StatusKind::Started).collect();
    // by its name, else the one every team starts with, called something else since
    started.iter().find(|s| s.name.eq_ignore_ascii_case("in review")).or_else(|| started.iter().find(|s| s.id == "review")).map(|s| s.id.clone())
}

fn rank(team: &Team, status: &str, review: Option<&str>) -> u8 {
    if Some(status) == review {
        return 4;
    }
    match team.status_kind(status) {
        Some(StatusKind::Triage) | None => 0,
        Some(StatusKind::Backlog) => 1,
        Some(StatusKind::Unstarted) => 2,
        Some(StatusKind::Started) => 3,
        Some(StatusKind::Completed) | Some(StatusKind::Cancelled) => 5,
    }
}

/// The status a Git event moves an issue to, if the team follows it
pub fn target(team: &Team, event: Event) -> Option<String> {
    let f = follow_of(team);
    let ss = team.statuses();
    match event {
        Event::Pushed if f.pushed => ss.iter().find(|s| s.kind == StatusKind::Started).map(|s| s.id.clone()),
        Event::Review if f.review => review_status(team),
        Event::Merged if f.merged => ss.iter().find(|s| s.kind == StatusKind::Completed).map(|s| s.id.clone()),
        _ => None,
    }
}

/// The repositories that act on an issue: those linked to it, its project
/// or its team (P8)
pub fn acting(links: &[Link], issue: &Issue) -> BTreeSet<String> {
    links
        .iter()
        .filter(|l| match &l.from {
            From::Team => true,
            From::Project(p) => issue.project.as_deref() == Some(p.as_str()),
            From::Issue(i) => *i == issue.id,
        })
        .filter_map(|l| match &l.to {
            To::Repo { repo } => Some(repo.clone()),
            _ => None,
        })
        .collect()
}

// the furthest status each issue moves to, by its rank, and what moved it
type Moves = HashMap<String, (u8, String, Cite)>;

/// What this device writes from the Git records it holds: links for the
/// issues a linked repository's branches and pull requests name, and the
/// status each linked one follows to. Only forward (an issue already done
/// stays done), and the same writes on every device that sees the same
/// records, so two devices writing them write one link and one status
pub fn git_writes(team: &Team, git: &dyn GitView) -> Vec<(Key, Value)> {
    let prefix = team.settings().prefix;
    let ls = links(team);
    let issues: Vec<Issue> = team.issues().into_iter().filter(|i| i.archived.is_none()).collect();
    let by_id: HashMap<&str, &Issue> = issues.iter().map(|i| (i.id.as_str(), i)).collect();
    let mut out: Vec<(Key, Value)> = Vec::new();
    let have: HashMap<String, &Link> = ls.iter().map(|l| (l.id.clone(), l)).collect();
    let form = team.settings().branch;
    // the issue a key means. Where two were called by it (numbers.rs): the one
    // already linked to this, else the one whose branch this is by its title,
    // else the one that kept the number
    let meant = |n: u64, to: &To, branch: &str| -> Option<&Issue> {
        let all: Vec<&Issue> = team.called(n).iter().filter_map(|id| by_id.get(id.as_str()).copied()).collect();
        let linked = || all.iter().find(|i| have.contains_key(&link_id(&From::Issue(i.id.clone()), to)));
        let titled = || all.iter().find(|i| crate::workspace::branch_name(&form, &prefix, Some(n), &i.title).eq_ignore_ascii_case(branch));
        linked().or_else(titled).or_else(|| all.first()).copied()
    };
    let review = review_status(team);
    // the furthest status each issue is moved to this pass, and what moved it
    let mut moves: Moves = HashMap::new();
    let want_move = |issue: &Issue, event: Event, cite: Cite, moves: &mut Moves| {
        let Some(to) = target(team, event) else { return };
        let r = rank(team, &to, review.as_deref());
        if r <= rank(team, &issue.status, review.as_deref()) || moves.get(&issue.id).is_some_and(|m| m.0 >= r) {
            return;
        }
        moves.insert(issue.id.clone(), (r, to, cite));
    };
    let repos: BTreeSet<String> = ls.iter().filter_map(|l| match &l.to {
        To::Repo { repo } => Some(repo.clone()),
        _ => None,
    }).collect();
    for repo in repos.iter().filter(|r| git.readable(r)) {
        let acts = |i: &Issue| acting(&ls, i).contains(repo);
        // branches naming an issue: "working on it"
        for b in git.branches(repo) {
            for n in words::named(&b).into_iter().filter(|n| n.prefix == prefix) {
                let to = To::Branch { repo: repo.clone(), branch: branch_key(repo, &b) };
                let Some(i) = meant(n.number, &to, &b).filter(|i| acts(i)) else { continue };
                let id = link_id(&From::Issue(i.id.clone()), &to);
                if !have.contains_key(&id) {
                    out.extend(add(&From::Issue(i.id.clone()), &to, false));
                }
                want_move(i, Event::Pushed, Cite { repo: repo.clone(), pull: None, branch: Some(branch_key(repo, &b)), event: Event::Pushed }, &mut moves);
            }
        }
        for p in git.pulls(repo) {
            // what it names: its title, text and commits by their words; its
            // branch's name closes, as Linear's does
            let mut named: HashMap<u64, bool> = HashMap::new();
            let text = format!("{}\n{}\n{}", p.title, p.text, p.messages.join("\n"));
            for n in words::named(&text).into_iter().chain(words::named(&p.branch).into_iter().map(|mut n| {
                n.closes = true;
                n
            })) {
                if n.prefix == prefix {
                    *named.entry(n.number).or_default() |= n.closes;
                }
            }
            for (number, closes) in named {
                let to = To::Pull { repo: repo.clone(), pull: p.number };
                let Some(i) = meant(number, &to, &p.branch).filter(|i| acts(i)) else { continue };
                let id = link_id(&From::Issue(i.id.clone()), &to);
                match have.get(&id) {
                    Some(l) if l.closes || !closes => {}
                    Some(_) => out.push((Key::new(Entity::Link, &id, "closes"), json!(true))),
                    None => out.extend(add(&From::Issue(i.id.clone()), &to, closes)),
                }
            }
        }
        // every issue linked to one of its pull requests follows its state
        for l in ls.iter() {
            let (From::Issue(iid), To::Pull { repo: r, pull }) = (&l.from, &l.to) else { continue };
            if r != repo {
                continue;
            }
            let Some(i) = issues.iter().find(|i| &i.id == iid).filter(|i| acts(i)) else { continue };
            let closes = l.closes || out.iter().any(|(k, v)| k.id == l.id && k.field == "closes" && v == &json!(true));
            if let Some(p) = git.pull(repo, *pull) {
                let cite = |event| Cite { repo: repo.clone(), pull: Some(p.number), branch: None, event };
                match p.state {
                    PullState::Open | PullState::Draft => want_move(i, Event::Pushed, cite(Event::Pushed), &mut moves),
                    PullState::Review => want_move(i, Event::Review, cite(Event::Review), &mut moves),
                    PullState::Merged if closes && git.merged_into_default(repo, p.number) => want_move(i, Event::Merged, cite(Event::Merged), &mut moves),
                    _ => {}
                }
            }
        }
    }
    let mut moved: Vec<_> = moves.into_iter().collect();
    moved.sort_by_key(|m| m.0.clone());
    for (id, (_, status, cite)) in moved {
        out.push((Key::new(Entity::Issue, &id, "status"), json!({ "status": status, "cite": cite })));
    }
    out
}

/// The writes a merge on this device makes at once (git.md, Pull requests:
/// merging happens on a device): the issues linked to close by that pull
/// request, if its repository acts on them
pub fn merged_now(team: &Team, git: &dyn GitView, repo: &str, pull: u64) -> Vec<(Key, Value)> {
    git_writes(team, git)
        .into_iter()
        .filter(|(k, v)| k.entity != Entity::Issue || cite_of(v).is_some_and(|c| c.repo == repo && c.pull == Some(pull)))
        .collect()
}

// ---- what the issue and project pages show ----

/// One link as the window shows it: titles, branches and names only to
/// those who can open the other side (P10)
pub fn shown(l: &Link, git: &dyn GitView, lib: &dyn Library) -> Value {
    let base = json!({ "id": l.id, "closes": l.closes, "by": l.by, "at": l.at });
    let mut v = match &l.to {
        To::Repo { repo } => match git.repo(repo) {
            Some(r) => json!({ "kind": "repo", "title": r.name, "open": true }),
            None => json!({ "kind": "repo", "title": "A repository", "open": false }),
        },
        To::Branch { repo, branch } => {
            let name = git.branches(repo).into_iter().find(|b| &branch_key(repo, b) == branch);
            match (git.repo(repo), name) {
                (Some(r), Some(b)) => json!({ "kind": "branch", "title": b, "repo": r.name, "open": true }),
                _ => json!({ "kind": "branch", "title": "Linked branch", "open": false }),
            }
        }
        To::Pull { repo, pull } => match (git.repo(repo), git.pull(repo, *pull)) {
            (Some(r), Some(p)) => json!({ "kind": "pull", "title": p.title, "number": p.number, "branch": p.branch, "state": p.state,
                                          "checks": p.checks, "repo": r.name, "open": true }),
            _ => json!({ "kind": "pull", "title": "Linked pull request", "open": false }),
        },
        To::GitIssue { repo, number } => match (git.repo(repo), git.issues(repo).into_iter().find(|i| i.number == *number)) {
            (Some(r), Some(i)) => json!({ "kind": "gitIssue", "title": i.title, "number": i.number, "state": if i.open { "open" } else { "closed" }, "repo": r.name, "open": true }),
            _ => json!({ "kind": "gitIssue", "title": "Linked Git issue", "open": false }),
        },
        To::Page { page } => match lib.page_title(page) {
            Some(t) => json!({ "kind": "page", "title": t, "ref": page, "open": true }),
            None => json!({ "kind": "page", "title": "A page", "open": false }),
        },
        To::File { file, photo } => match lib.file_name(file, *photo) {
            Some(t) => json!({ "kind": if *photo { "photo" } else { "file" }, "title": t, "ref": file, "open": true }),
            None => json!({ "kind": if *photo { "photo" } else { "file" }, "title": if *photo { "A photo" } else { "A file" }, "open": false }),
        },
    };
    if let (Some(o), Some(b)) = (v.as_object_mut(), base.as_object()) {
        o.extend(b.clone());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_the_ends() {
        let a = link_id(&From::Issue("i".into()), &To::Pull { repo: "r".into(), pull: 4 });
        assert_eq!(a, link_id(&From::Issue("i".into()), &To::Pull { repo: "r".into(), pull: 4 }));
        assert_ne!(a, link_id(&From::Issue("i".into()), &To::Pull { repo: "r".into(), pull: 5 }));
        assert!(!fits(&From::Team, &To::Page { page: "p".into() }));
        assert!(fits(&From::Project("p".into()), &To::Page { page: "x".into() }));
        assert!(!fits(&From::Issue("i".into()), &To::Branch { repo: "r".into(), branch: "main".into() }));
    }
}
