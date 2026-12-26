//! The registry's shapes as this crate reads them.
//!
//! STAND-IN: these mirror monty.md's Registration section for the fields the
//! decision needs. W2's `commonty-monty-api` owns the real types; when it
//! lands this module becomes `pub use commonty_monty_api::*` and the fixtures
//! move with it. Nothing else in the crate names a field the doc does not.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub id: String,
    pub title: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", content = "v")]
pub enum ParamType {
    /// a closed set
    Enum(Vec<String>),
    /// one of the shortlist's items, of this kind
    Item(String),
    /// text, at most this many characters
    Text(usize),
    Int(i64, i64),
    Bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub ty: ParamType,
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
    pub params: Vec<Param>,
    pub effect: Effect,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    pub id: String,
    pub title: String,
    pub description: String,
    pub params: Vec<Param>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registry {
    pub places: Vec<Place>,
    pub routines: Vec<Routine>,
    pub actions: Vec<Action>,
}

/// Prefixes no action may ever carry (monty.md, Registration).
pub const FORBIDDEN_ACTION_PREFIXES: [&str; 4] = ["account.", "manage.", "devices.", "passwords."];

impl Registry {
    /// The id's app: the part before the first dot.
    pub fn app_of(id: &str) -> &str {
        id.split('.').next().unwrap_or(id)
    }

    /// Places, routines and actions of `app` and of the `global` apps only.
    /// The cut a registry too large for a grammar falls back to.
    pub fn scoped(&self, app: &str, global: &[&str]) -> Registry {
        let keep = |id: &str| {
            let a = Self::app_of(id);
            a == app || global.contains(&a)
        };
        Registry {
            places: self.places.iter().filter(|p| keep(&p.id)).cloned().collect(),
            routines: self.routines.iter().filter(|r| keep(&r.id)).cloned().collect(),
            actions: self.actions.iter().filter(|a| keep(&a.id)).cloned().collect(),
        }
    }

    /// Removes anything the doc forbids from being chosen, whatever the app
    /// published (belt and braces: W2's validators refuse it at build time).
    pub fn without_forbidden(&self) -> Registry {
        let mut r = self.clone();
        r.actions
            .retain(|a| !FORBIDDEN_ACTION_PREFIXES.iter().any(|p| a.id.starts_with(p)));
        r
    }

    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.id == id)
    }
    pub fn place(&self, id: &str) -> Option<&Place> {
        self.places.iter().find(|a| a.id == id)
    }
    pub fn routine(&self, id: &str) -> Option<&Routine> {
        self.routines.iter().find(|a| a.id == id)
    }
}

/// Who wrote a piece of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    App,
    Member,
    Foreign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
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
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub value: String,
    pub origin: Origin,
    pub share: Share,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub app: String,
    pub place: String,
    pub title: String,
    pub summary: String,
    pub selection: Vec<ItemRef>,
    pub visible: Vec<ItemRef>,
    pub fields: Vec<Field>,
}

/// The state's caps (monty.md: summary 600 bytes, lists 20, values 300).
/// Fleet settings in the product; defaults here.
#[derive(Clone, Copy, Debug)]
pub struct StateCaps {
    pub summary_bytes: usize,
    pub items: usize,
    pub fields: usize,
    pub value_bytes: usize,
}

impl Default for StateCaps {
    fn default() -> Self {
        StateCaps { summary_bytes: 600, items: 20, fields: 20, value_bytes: 300 }
    }
}

pub fn truncate_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

impl AppState {
    /// The state as the core lets it go anywhere: caps enforced, fields marked
    /// `never` removed (monty.md, Threats 8). The chip shows exactly this.
    pub fn sanitised(&self, caps: &StateCaps) -> AppState {
        AppState {
            app: self.app.clone(),
            place: self.place.clone(),
            title: truncate_bytes(&self.title, caps.value_bytes),
            summary: truncate_bytes(&self.summary, caps.summary_bytes),
            selection: self.selection.iter().take(caps.items).cloned().collect(),
            visible: self.visible.iter().take(caps.items).cloned().collect(),
            fields: self
                .fields
                .iter()
                .filter(|f| f.share != Share::Never)
                .take(caps.fields)
                .map(|f| Field { value: truncate_bytes(&f.value, caps.value_bytes), ..f.clone() })
                .collect(),
        }
    }
}

/// A guide of Docs, as a model is told of it
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
}
