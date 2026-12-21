// A stand-in for `commonty-monty-api` (docs/design/monty.md, W2), which has not
// landed. These are the shapes of the design's Registration section, as plain
// data, and nothing else: no model, no network. When W2's crate lands this file
// is deleted and `monty.rs` imports the crate instead; the names and fields
// are the doc's, so that change is a `use`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// the app's own words
    App,
    /// a name or note the member made
    Member,
    /// somebody else's words: a mail's subject or sender name
    Foreign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Read,
    Change,
    Risky,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    Decide,
    Handoff,
    Never,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Param {
    Item(&'static str),
    Text(usize),
    Int(i64, i64),
    Bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamDef {
    pub name: &'static str,
    pub ty: Param,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub say: &'static [&'static str],
    pub params: Vec<ParamDef>,
    /// the service that must be on
    pub needs: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
    pub id: &'static str,
    pub place: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub params: Vec<ParamDef>,
    pub effect: Effect,
    /// the agent.md request this action makes
    pub request: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Say(&'static str),
    Go(&'static str),
    Point {
        control: &'static str,
        text: &'static str,
    },
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub app: &'static str,
    pub version: u32,
    pub places: Vec<Place>,
    pub routines: Vec<Routine>,
    pub controls: Vec<Control>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRef {
    pub id: String,
    pub kind: &'static str,
    pub title: String,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub value: String,
    pub origin: Origin,
    pub share: Share,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppState {
    pub app: &'static str,
    pub place: &'static str,
    pub title: String,
    pub summary: String,
    pub selection: Vec<ItemRef>,
    pub visible: Vec<ItemRef>,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexItem {
    pub id: String,
    pub kind: &'static str,
    pub title: String,
    pub description: String,
    pub place: &'static str,
    pub origin: Origin,
    pub updated: u64,
}

pub const SUMMARY_MAX: usize = 600;
pub const ITEMS_MAX: usize = 20;
pub const FIELDS_MAX: usize = 20;
pub const FIELD_MAX: usize = 300;

/// Never publishable by anyone (agent.md: account actions are not requests)
pub const FORBIDDEN_ACTIONS: &[&str] = &["account.", "manage.", "devices.", "passwords."];

/// What the manifest validators of W2 check first: ids namespaced by the app,
/// no forbidden ids, descriptions present, steps naming published controls and
/// places.
pub fn validate(m: &Manifest) -> Result<(), String> {
    let own = |id: &str| id.strip_prefix(m.app).is_some_and(|r| r.starts_with('.'));
    let mut seen = std::collections::HashSet::new();
    let ids = m
        .places
        .iter()
        .map(|p| (p.id, p.description))
        .chain(m.routines.iter().map(|r| (r.id, r.description)))
        .chain(m.actions.iter().map(|a| (a.id, a.description)))
        .chain(m.controls.iter().map(|c| (c.id, c.label)));
    for (id, text) in ids {
        if !own(id) {
            return Err(format!("{id} is not in the namespace {}", m.app));
        }
        if FORBIDDEN_ACTIONS.iter().any(|f| id.starts_with(f)) {
            return Err(format!("{id} is forbidden"));
        }
        if text.trim().is_empty() {
            return Err(format!("{id} has no description"));
        }
        if !seen.insert(id) {
            return Err(format!("{id} is published twice"));
        }
    }
    for r in &m.routines {
        for s in &r.steps {
            match s {
                Step::Go(p) if !m.places.iter().any(|x| x.id == *p) => {
                    return Err(format!("{} goes to unpublished {p}", r.id))
                }
                Step::Point { control, .. } if !m.controls.iter().any(|c| c.id == *control) => {
                    return Err(format!("{} points at unpublished {control}", r.id))
                }
                _ => {}
            }
        }
    }
    Ok(())
}
