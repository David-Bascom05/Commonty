//! What the app hands this crate: values it already holds, for the device's
//! own copy of what the member can open (projects.md, Offline). A guest gets
//! only what a guest can read: the app builds these from what it may show.

use commonty_monty_api::state::cut;
use commonty_monty_api::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Team {
    pub space: String,
    pub key: String,
    pub name: String,
    pub projects: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub space: String,
    /// `ENG-42`
    pub key: String,
    pub title: String,
    pub status: String,
    pub assignee: Option<String>,
    pub project: Option<String>,
    /// the member wrote the title
    pub mine: bool,
    pub updated: u64,
}

fn clean(s: &str, max: usize) -> String {
    cut(
        &s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>(),
        max,
    )
}

/// Teams and projects of the space, and its issues: `ENG-42` is the title's
/// first word so the shortlist matches it exactly.
pub fn items(teams: &[Team], issues: &[Issue], space: &str) -> Vec<IndexItem> {
    let mut out = vec![];
    for t in teams
        .iter()
        .filter(|t| t.space == space || space == "space")
    {
        out.push(IndexItem {
            id: format!("projects:team/{}", t.key),
            kind: "team".into(),
            title: clean(&format!("{} {}", t.key, t.name), 200),
            description: clean(
                &format!("Team {}, {} projects", t.name, t.projects.len()),
                300,
            ),
            place: "projects.team".into(),
            origin: Origin::Member,
            updated: 0,
        });
        for p in &t.projects {
            out.push(IndexItem {
                id: format!("projects:project/{}/{}", t.key, p),
                kind: "project".into(),
                title: clean(p, 200),
                description: clean(&format!("A project of team {}", t.key), 300),
                place: "projects.project".into(),
                origin: Origin::Member,
                updated: 0,
            });
        }
    }
    for i in issues
        .iter()
        .filter(|i| i.space == space || space == "space")
    {
        let who = i.assignee.as_deref().unwrap_or("nobody");
        out.push(IndexItem {
            id: format!("projects:issue/{}", i.key),
            kind: "issue".into(),
            title: clean(&format!("{} {}", i.key, i.title), 200),
            description: clean(&format!("{}, assigned to {}", i.status, who), 300),
            place: "projects.issue".into(),
            origin: if i.mine {
                Origin::Member
            } else {
                Origin::Foreign
            },
            updated: i.updated,
        });
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectsScreen {
    /// a published place id
    pub place: String,
    pub title: String,
    pub team: Option<String>,
    pub view: Option<String>,
    pub filter: Option<String>,
    pub issue: Option<Issue>,
    pub issue_description: Option<String>,
    /// issues on screen and selected
    pub visible: Vec<Issue>,
    pub selected: Vec<Issue>,
}

impl ProjectsScreen {
    pub fn state(&self) -> AppState {
        let mut fields = vec![];
        let mut add = |n: &str, v: &str, o, s| {
            fields.push(Field {
                name: n.into(),
                value: v.to_string(),
                origin: o,
                share: s,
            })
        };
        if let Some(t) = &self.team {
            add("team", t, Origin::Member, Share::Decide);
        }
        if let Some(v) = &self.view {
            add("view", v, Origin::App, Share::Decide);
        }
        if let Some(f) = &self.filter {
            add("filter", f, Origin::Member, Share::Decide);
        }
        if let Some(i) = &self.issue {
            add(
                "issue-title",
                &format!("{} {}", i.key, i.title),
                Origin::Foreign,
                Share::Decide,
            );
            add("status", &i.status, Origin::App, Share::Decide);
            if let Some(a) = &i.assignee {
                add("assignee", a, Origin::Foreign, Share::Decide);
            }
        }
        if let Some(d) = &self.issue_description {
            add("issue-description", d, Origin::Foreign, Share::Handoff);
        }
        let r = |i: &Issue| ItemRef {
            id: format!("projects:issue/{}", i.key),
            kind: "issue".into(),
            title: format!("{} {}", i.key, i.title),
            origin: if i.mine {
                Origin::Member
            } else {
                Origin::Foreign
            },
        };
        let summary = format!(
            "Projects, {}{}, {} issues shown, {} selected{}",
            self.team.as_deref().unwrap_or("all teams"),
            self.view
                .as_ref()
                .map(|v| format!(", {v}"))
                .unwrap_or_default(),
            self.visible.len(),
            self.selected.len(),
            self.filter
                .as_ref()
                .map(|f| format!(", filtered by {f}"))
                .unwrap_or_default()
        );
        AppState {
            app: SERVICE_NAME.into(),
            place: self.place.clone(),
            title: self.title.clone(),
            summary,
            selection: self.selected.iter().map(r).collect(),
            visible: self.visible.iter().take(20).map(r).collect(),
            fields,
            control_in_focus: None,
        }
    }
}

const SERVICE_NAME: &str = "projects";
