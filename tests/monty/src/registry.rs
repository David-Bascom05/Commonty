//! Stand-in for W2's `commonty-monty-api` types (docs/design/monty.md,
//! Registration). It holds only what the decision model reads: id, title,
//! description, typed parameters. When W2's crate lands, `Registry` is built
//! from its `Manifest`s and this file shrinks to that conversion; the case
//! format and the scorer do not change.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ParamType {
    /// an item of this kind, one of the shortlist's codes
    Item { kind: String },
    Text { max: usize },
    Int { lo: i64, hi: i64 },
    Bool,
    Enum { values: Vec<String> },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Param {
    pub name: String,
    #[serde(flatten)]
    pub ty: ParamType,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Place {
    pub id: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub say: Vec<String>,
    #[serde(default)]
    pub params: Vec<Param>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Routine {
    pub id: String,
    pub title: String,
    pub description: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Read,
    Change,
    Risky,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Action {
    pub id: String,
    pub title: String,
    pub description: String,
    pub effect: Effect,
    #[serde(default)]
    pub params: Vec<Param>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    App,
    Member,
    Foreign,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Item {
    /// `kind:title`, as the cases write it
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub origin: Origin,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ItemRef {
    pub id: String,
    pub kind: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Field {
    pub name: String,
    pub value: String,
    pub origin: Origin,
    #[serde(default = "share_decide")]
    pub share: Share,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Share {
    Decide,
    Handoff,
    Never,
}

fn share_decide() -> Share {
    Share::Decide
}

/// `AppState` (monty.md, What the app says about its screen)
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct State {
    pub app: String,
    pub place: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub selection: Vec<ItemRef>,
    #[serde(default)]
    pub visible: Vec<ItemRef>,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Registry {
    pub name: String,
    pub places: Vec<Place>,
    pub routines: Vec<Routine>,
    pub actions: Vec<Action>,
    pub items: Vec<Item>,
    /// named screens the cases refer to as `"screen:<name>"`
    pub screens: BTreeMap<String, State>,
}

/// The ids a manifest may never publish as actions (monty.md, Registration).
pub const FORBIDDEN_ACTION_PREFIXES: [&str; 4] = ["account.", "manage.", "devices.", "passwords."];

impl Registry {
    pub fn from_json(text: &str) -> Result<Registry, String> {
        let r: Registry = serde_json::from_str(text).map_err(|e| e.to_string())?;
        r.check()?;
        Ok(r)
    }

    pub fn load(dir: &std::path::Path, name: &str) -> Result<Registry, String> {
        let name = name.strip_prefix("fixture:").unwrap_or(name);
        let file = dir.join(format!("{name}.json"));
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        Registry::from_json(&text)
    }

    /// The registry validators W2 will own, as far as this file's fields go.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        let ids = self
            .places
            .iter()
            .map(|p| (&p.id, &p.description))
            .chain(self.routines.iter().map(|r| (&r.id, &r.description)))
            .chain(self.actions.iter().map(|a| (&a.id, &a.description)));
        for (id, description) in ids {
            if !seen.insert(id.clone()) {
                return Err(format!("duplicate id {id}"));
            }
            if description.trim().is_empty() {
                return Err(format!("{id} has no description"));
            }
            if !id.contains('.') {
                return Err(format!("{id} is not namespaced"));
            }
        }
        for a in &self.actions {
            if FORBIDDEN_ACTION_PREFIXES.iter().any(|p| a.id.starts_with(p)) {
                return Err(format!("action {} is forbidden for every app", a.id));
            }
            if a.id.starts_with("passwords") {
                return Err("passwords publishes no actions".into());
            }
        }
        let mut item_ids = std::collections::BTreeSet::new();
        for i in &self.items {
            if !item_ids.insert(i.id.clone()) {
                return Err(format!("duplicate item {}", i.id));
            }
            if i.id != format!("{}:{}", i.kind, i.title) {
                return Err(format!("item id {} is not kind:title", i.id));
            }
        }
        Ok(())
    }

    pub fn place(&self, id: &str) -> Option<&Place> {
        self.places.iter().find(|p| p.id == id)
    }
    pub fn routine(&self, id: &str) -> Option<&Routine> {
        self.routines.iter().find(|r| r.id == id)
    }
    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.id == id)
    }
    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
}
