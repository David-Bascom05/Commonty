//! The manifest: what one app publishes, in code, at build time. There is no
//! runtime registration from outside, so the choice list cannot be extended
//! by an attacker.

use crate::index::IndexSpec;
use crate::state::StateSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// the namespace of every id below
    pub app: String,
    /// changes with the registry: the decision model's cached prefix is keyed
    /// on it, and a test holds that a changed manifest has a new version
    pub version: u32,
    pub places: Vec<Place>,
    pub routines: Vec<Routine>,
    pub controls: Vec<Control>,
    pub actions: Vec<Action>,
    pub index: IndexSpec,
    pub state: StateSchema,
}

/// A screen, tab, settings page or specific tool that can be gone to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub id: String,
    pub title: String,
    /// by the app's authors, short, and the main thing the decision model
    /// reads
    pub description: String,
    /// optional aliases ("bin", "deleted files")
    #[serde(default)]
    pub say: Vec<String>,
    pub route: ScreenRoute,
    #[serde(default)]
    pub params: Vec<Param>,
    /// the service that must be on in this space (Settings, Apps)
    #[serde(default)]
    pub needs: Option<String>,
}

/// Typed, never a free URL: the screen's name in the app's own router.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenRoute {
    pub screen: String,
}

/// A thing a routine can point at; the app marks it `data-monty="<id>"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub id: String,
    pub place: String,
    pub label: String,
}

/// How much a change matters. Ordered: `Read < Change < Risky`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    /// nothing changes; still checked
    Read,
    Change,
    /// asks in every mode unless a named allow rule says otherwise
    Risky,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub id: String,
    pub title: String,
    pub description: String,
    pub params: Vec<Param>,
    pub effect: Effect,
    /// the very request the SDK and CLI use (agent.md): an action is a typed
    /// way to make one
    pub request: String,
    /// the id of the action in this manifest that undoes this one (a move, a
    /// rename, a Trash), which the panel offers as an Undo button
    #[serde(default)]
    pub undo: Option<String>,
    /// the service that must be on in this space, or none
    #[serde(default)]
    pub needs: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub name: String,
    pub ty: ParamType,
}

/// Each type can be written as a grammar: that is the test of a parameter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ParamType {
    /// a closed set
    Enum {
        values: Vec<String>,
    },
    /// one of the shortlist's items, of this kind
    Item {
        kind: String,
    },
    Text {
        max: u32,
    },
    Int {
        lo: i64,
        hi: i64,
    },
    Bool,
    /// one the shortlist or the screen gave, never invented
    Path,
    Date,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Routine {
    pub id: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub params: Vec<Param>,
    /// the service that must be on, or none
    #[serde(default)]
    pub needs_service: Option<String>,
    /// the place it must start from or can run in, or none
    #[serde(default)]
    pub needs_place: Option<String>,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub id: String,
    pub label: String,
}

/// What a `wait` watches for. It has an end: a timeout, at most the fleet's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "lowercase")]
pub enum WaitEvent {
    /// the member clicked a published control
    Clicked { control: String },
    /// the member reached a place
    Reached { place: String },
    /// the app's state matches a named predicate the app provides
    State { predicate: String },
}

/// The routine step machine's steps (monty.md, Routines). Routine text is
/// code and translations, never model output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "lowercase")]
pub enum Step {
    Say {
        text: String,
    },
    Go {
        place: String,
        #[serde(default)]
        params: BTreeMap<String, String>,
    },
    Point {
        control: String,
        text: String,
    },
    Wait {
        event: WaitEvent,
        timeout_secs: u32,
    },
    Ask {
        text: String,
        buttons: Vec<Button>,
    },
    /// the one step that changes anything, and it is a normal action: its
    /// arguments are checked and the member's rules apply
    Run {
        action: String,
        #[serde(default)]
        args: BTreeMap<String, String>,
    },
    Branch {
        /// a named predicate the app provides
        cond: String,
        then: Vec<Step>,
        #[serde(rename = "else")]
        otherwise: Vec<Step>,
    },
    End,
}

impl Param {
    pub fn new(name: &str, ty: ParamType) -> Param {
        Param {
            name: name.to_string(),
            ty,
        }
    }
}

impl Manifest {
    pub fn place(&self, id: &str) -> Option<&Place> {
        self.places.iter().find(|p| p.id == id)
    }
    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.id == id)
    }
    pub fn routine(&self, id: &str) -> Option<&Routine> {
        self.routines.iter().find(|r| r.id == id)
    }
    pub fn control(&self, id: &str) -> Option<&Control> {
        self.controls.iter().find(|c| c.id == id)
    }
}
