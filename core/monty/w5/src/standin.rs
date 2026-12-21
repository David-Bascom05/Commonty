//! The registration shapes of monty.md (Registration), as W5 needs them.
//! A stand-in for W2's `commonty-monty-api`: same names and fields, so the
//! swap is a `pub use`. Where W2's crate differs, W2's wins.
use serde::{Deserialize, Serialize};

pub const SUMMARY_MAX: usize = 600;
pub const ITEMS_MAX: usize = 20;
pub const FIELDS_MAX: usize = 20;
pub const FIELD_VALUE_MAX: usize = 300;

/// App ids no manifest may publish an action under (monty.md, Registration)
pub const FORBIDDEN_ACTION_PREFIXES: [&str; 4] = ["account.", "manage.", "devices.", "passwords."];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Param {
    Enum(Vec<String>),
    Item(String),
    Text(usize),
    Int(i64, i64),
    Bool,
    Path,
    Date,
}

/// Where a place opens: a screen of the window and typed parameters,
/// never a free URL
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenRoute {
    pub screen: String,
    pub params: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub id: String,
    pub title: String,
    pub description: String,
    pub say: Vec<String>,
    pub route: ScreenRoute,
    pub params: Vec<(String, Param)>,
    /// the service that must be on for the place to be listed
    pub needs: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Control {
    pub id: String,
    pub place: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Read,
    Change,
    Risky,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub title: String,
    pub description: String,
    pub params: Vec<(String, Param)>,
    pub effect: Effect,
    /// the request name of agent.md that makes it
    pub request: String,
    /// the action that undoes it, where the service has one
    pub undo: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    Say(String),
    Go(String),
    Point { control: String, text: String },
    Wait { control: String },
    End,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    pub id: String,
    pub title: String,
    pub description: String,
    pub steps: Vec<Step>,
    pub needs: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub app: String,
    pub version: u32,
    pub places: Vec<Place>,
    pub routines: Vec<Routine>,
    pub controls: Vec<Control>,
    pub actions: Vec<Action>,
    /// what the index provider may hold, so Settings can list it
    pub index_kinds: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    App,
    Member,
    Foreign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Share {
    Decide,
    Handoff,
    Never,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRef {
    pub id: String,
    pub kind: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub value: String,
    pub origin: Origin,
    pub share: Share,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppState {
    pub app: String,
    pub place: String,
    pub title: String,
    pub summary: String,
    pub selection: Vec<ItemRef>,
    pub visible: Vec<ItemRef>,
    pub fields: Vec<Field>,
}

/// One thing of the member's the shortlist can find
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub description: String,
    pub place: String,
    pub origin: Origin,
    pub updated: i64,
}

/// One phrasing a member might say for a place, routine or action
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrasing {
    pub target: &'static str,
    pub text: &'static str,
}

fn cut(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut n = max;
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    s[..n].to_string()
}

impl AppState {
    /// The core's own enforcement: the caps, and no `never` fields
    pub fn capped(mut self) -> AppState {
        self.summary = cut(&self.summary, SUMMARY_MAX);
        self.selection.truncate(ITEMS_MAX);
        self.visible.truncate(ITEMS_MAX);
        self.fields.retain(|f| f.share != Share::Never);
        self.fields.truncate(FIELDS_MAX);
        for f in &mut self.fields {
            f.value = cut(&f.value, FIELD_VALUE_MAX);
        }
        self
    }
}

/// agent.md's request names W5's actions may use; W2's kit holds the full
/// list, this is the part Files, Photos and Movies touch
pub const KNOWN_REQUESTS: [&str; 10] = [
    "files.list", "files.get", "files.put", "files.delete",
    "photos.list", "photos.albums", "photos.albumAdd", "photos.albumRemove", "photos.trash", "photos.export",
];

/// The contract test every app runs on its manifest: every complaint, or none
pub fn validate(m: &Manifest) -> Vec<String> {
    let mut bad = Vec::new();
    let own = format!("{}.", m.app);
    let mut seen = std::collections::BTreeSet::new();
    let mut id = |bad: &mut Vec<String>, what: &str, i: &str| {
        if !i.starts_with(&own) {
            bad.push(format!("{what} {i} is not in the namespace {own}"));
        }
        if !seen.insert(i.to_string()) {
            bad.push(format!("{what} {i} is published twice"));
        }
    };
    for p in &m.places {
        id(&mut bad, "place", &p.id);
        if p.description.trim().is_empty() || p.title.trim().is_empty() {
            bad.push(format!("place {} needs a title and a description", p.id));
        }
        if p.route.screen.is_empty() || p.route.screen.contains('/') || p.route.screen.contains(':') {
            bad.push(format!("place {} route is not a screen name", p.id));
        }
    }
    for c in &m.controls {
        id(&mut bad, "control", &c.id);
        if !m.places.iter().any(|p| p.id == c.place) {
            bad.push(format!("control {} names an unpublished place", c.id));
        }
    }
    for a in &m.actions {
        id(&mut bad, "action", &a.id);
        if FORBIDDEN_ACTION_PREFIXES.iter().any(|f| a.id.starts_with(f) || a.request.starts_with(f)) {
            bad.push(format!("action {} is an account action", a.id));
        }
        if a.description.trim().is_empty() {
            bad.push(format!("action {} needs a description", a.id));
        }
        if !KNOWN_REQUESTS.contains(&a.request.as_str()) {
            bad.push(format!("action {} names no request of agent.md", a.id));
        }
        if let Some(u) = &a.undo {
            if !m.actions.iter().any(|x| &x.id == u) {
                bad.push(format!("action {} undoes with an unpublished action", a.id));
            }
        }
        if a.effect == Effect::Read && a.undo.is_some() {
            bad.push(format!("action {} reads and has an undo", a.id));
        }
    }
    for r in &m.routines {
        id(&mut bad, "routine", &r.id);
        if r.description.trim().is_empty() {
            bad.push(format!("routine {} needs a description", r.id));
        }
        if !matches!(r.steps.last(), Some(Step::End)) {
            bad.push(format!("routine {} does not end", r.id));
        }
        for s in &r.steps {
            match s {
                Step::Go(p) if !m.places.iter().any(|x| &x.id == p) => bad.push(format!("routine {} goes to unpublished {p}", r.id)),
                Step::Point { control, .. } | Step::Wait { control } if !m.controls.iter().any(|x| &x.id == control) => {
                    bad.push(format!("routine {} points at unpublished {control}", r.id))
                }
                _ => {}
            }
        }
    }
    bad
}

/// Every place, routine and action has at least five phrasings, and every
/// phrasing names something published
pub fn check_phrasings(m: &Manifest, set: &[Phrasing]) -> Vec<String> {
    let mut bad = Vec::new();
    let ids: Vec<&str> = m.places.iter().map(|p| p.id.as_str())
        .chain(m.routines.iter().map(|r| r.id.as_str()))
        .chain(m.actions.iter().map(|a| a.id.as_str())).collect();
    for i in &ids {
        let n = set.iter().filter(|p| p.target == *i).count();
        if n < 5 {
            bad.push(format!("{i} has {n} phrasings, needs 5"));
        }
    }
    for p in set {
        if !ids.contains(&p.target) {
            bad.push(format!("phrasing {:?} names unpublished {}", p.text, p.target));
        }
    }
    bad
}
