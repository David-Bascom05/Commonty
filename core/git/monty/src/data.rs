//! What the app hands this crate: plain data it already holds. Nothing here
//! reads a repository.

use commonty_monty_api::state::cut;
use commonty_monty_api::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoOwner {
    /// the member's own: names and descriptions are theirs
    Member,
    /// somebody else's, shared with the member or browsed: their words are
    /// `foreign`
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub space: String,
    pub owner: String,
    pub name: String,
    pub owner_kind: RepoOwner,
    pub description: String,
    pub topics: Vec<String>,
    pub public: bool,
    pub updated: u64,
    /// `(branch, last commit's summary)`
    pub branches: Vec<(String, String)>,
    /// open pull requests: `(number, title, the member wrote it)`
    pub pulls: Vec<(u64, String, bool)>,
    /// open issues: `(number, title, the member wrote it)`
    pub issues: Vec<(u64, String, bool)>,
}

impl Repo {
    pub fn path(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
    fn origin(&self) -> Origin {
        match self.owner_kind {
            RepoOwner::Member => Origin::Member,
            RepoOwner::Other => Origin::Foreign,
        }
    }
}

/// One line from what the repository holds: its description, else its topics
/// (git.md's Repo shape). Never from file contents, diffs or commit bodies.
fn line(r: &Repo) -> String {
    let base = if !r.description.trim().is_empty() {
        r.description.trim().to_string()
    } else if !r.topics.is_empty() {
        r.topics.join(", ")
    } else {
        String::new()
    };
    let vis = if r.public { "public" } else { "private" };
    let text = if base.is_empty() {
        vis.to_string()
    } else {
        format!("{base} ({vis})")
    };
    clean(&cut(&text, 300))
}

fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Repositories and their branches of one space, and only that space
/// (app.md): a query in one space never returns another's.
pub fn items(repos: &[Repo], space: &str) -> Vec<IndexItem> {
    let mut out = vec![];
    for r in repos
        .iter()
        .filter(|r| r.space == space || space == "space")
    {
        let path = r.path();
        if path.is_empty() || r.name.is_empty() {
            continue;
        }
        out.push(IndexItem {
            id: format!("git:{path}"),
            kind: "repo".into(),
            title: clean(&cut(&path, 200)),
            description: line(r),
            place: "git.repo".into(),
            origin: r.origin(),
            updated: r.updated,
        });
        for (b, summary) in &r.branches {
            out.push(IndexItem {
                id: format!("git:{path}@{b}"),
                kind: "branch".into(),
                title: clean(&cut(&format!("{path} {b}"), 200)),
                description: clean(&cut(summary, 300)),
                place: "git.repo-code".into(),
                // a branch name and a commit summary are whatever somebody
                // pushed
                origin: Origin::Foreign,
                updated: r.updated,
            });
        }
        for (kind, place, list) in [
            ("pull", "git.pull", &r.pulls),
            ("issue", "git.repo-issues", &r.issues),
        ] {
            for (n, title, mine) in list {
                out.push(IndexItem {
                    id: format!("git:{path}/{kind}/{n}"),
                    kind: kind.into(),
                    title: clean(&cut(&format!("{path} #{n} {title}"), 200)),
                    description: format!("Open {kind} of {path}"),
                    place: place.into(),
                    origin: if *mine {
                        Origin::Member
                    } else {
                        Origin::Foreign
                    },
                    updated: r.updated,
                });
            }
        }
    }
    out
}

/// The screens of the Git app, as the app reports them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitScreen {
    /// a published place id
    pub place: String,
    pub title: String,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub description: Option<String>,
    pub public: Option<bool>,
    /// the commit summaries on screen, newest first
    pub commits: Vec<String>,
    pub selected: Vec<String>,
}

impl GitScreen {
    pub fn state(&self) -> AppState {
        let mut fields = vec![];
        let mut add = |name: &str, v: &str, origin, share| {
            fields.push(Field {
                name: name.into(),
                value: v.to_string(),
                origin,
                share,
            })
        };
        if let Some(r) = &self.repo {
            add("repo", r, Origin::App, Share::Decide);
        }
        if let Some(b) = &self.branch {
            add("branch", b, Origin::Foreign, Share::Decide);
        }
        if let Some(c) = self.commits.first() {
            add("commit-message", c, Origin::Foreign, Share::Decide);
        }
        if let Some(d) = &self.description {
            add("description", d, Origin::Member, Share::Decide);
        }
        if let Some(p) = self.public {
            add(
                "visibility",
                if p { "public" } else { "private" },
                Origin::App,
                Share::Handoff,
            );
        }
        let sel = |t: &String| ItemRef {
            id: format!("git:{t}"),
            kind: "commit".into(),
            title: t.clone(),
            origin: Origin::Foreign,
        };
        let summary = match (&self.repo, self.commits.len()) {
            (Some(r), n) if n > 0 => format!("Git, {}, {} commits shown", r, n),
            (Some(r), _) => format!("Git, {r}"),
            (None, _) => "Git, the list of repositories".to_string(),
        };
        AppState {
            app: "git".into(),
            place: self.place.clone(),
            title: self.title.clone(),
            summary,
            selection: self.selected.iter().map(sel).collect(),
            visible: self.commits.iter().take(20).map(sel).collect(),
            fields,
            control_in_focus: None,
        }
    }
}
