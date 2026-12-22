//! The manifest: what an app publishes (docs/design/monty.md, Registration).

use crate::id::Id;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// The app's namespace: every id below starts with `<app>.`.
    pub app: String,
    /// Changes whenever the registry does, so cached prompts are rebuilt.
    pub version: u32,
    pub places: Vec<Place>,
    pub routines: Vec<Routine>,
    pub controls: Vec<Control>,
    pub actions: Vec<Action>,
    /// Whether the app publishes the member's items to the index.
    pub publishes_items: bool,
    /// The fields the app's screens may share (the state schema).
    pub state: crate::state::StateSchema,
}

/// A screen, tab or settings page Monty can take the member to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub id: Id,
    pub title: String,
    /// One or two lines the decision model reads to understand the place.
    pub description: String,
    /// Optional aliases ("bin" for Trash).
    #[serde(default)]
    pub aliases: Vec<String>,
    /// The app's own typed route name; never a free URL.
    pub route: String,
    #[serde(default)]
    pub params: Vec<Param>,
    /// The service switch this place needs (Settings, Apps).
    #[serde(default)]
    pub needs: Option<String>,
}

/// A control a routine may point at; the app marks it in its own screens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub id: Id,
    pub place: Id,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Read,
    Change,
    Risky,
}

/// A typed way to make one request of agent.md's list (the same request the
/// SDK and CLI use). Monty has no second way to change anything.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub id: Id,
    pub title: String,
    pub description: String,
    pub params: Vec<Param>,
    pub effect: Effect,
    /// The request name at the agent edge, e.g. `files.move`.
    pub request: String,
    /// Whether the decision model may fill it in directly (a simple action);
    /// otherwise it is reached only through a hand-off.
    #[serde(default)]
    pub simple: bool,
    /// Whether the service can undo it (an Undo button after it runs).
    #[serde(default)]
    pub undoable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub ty: ParamType,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ParamType {
    Enum {
        values: Vec<String>,
    },
    /// An item of this kind from the shortlist or the screen, never invented.
    Item {
        kind: String,
    },
    Text {
        max: usize,
    },
    Int {
        lo: i64,
        hi: i64,
    },
    Bool,
    /// A path the shortlist or the screen gave; normalised by the edge.
    Path,
    Date,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Routine {
    pub id: Id,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub params: Vec<Param>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub needs: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "lowercase")]
pub enum Step {
    Say {
        text: String,
    },
    Go {
        place: Id,
    },
    /// Highlight a published control. Draws only; clicks nothing.
    Point {
        control: Id,
        text: String,
    },
    Wait {
        event: WaitEvent,
        timeout_s: u32,
    },
    Ask {
        text: String,
        buttons: Vec<String>,
    },
    /// The one step that changes anything: a normal action, rules applied.
    Run {
        action: Id,
    },
    /// A named predicate the app provides; targets are step indices.
    Branch {
        condition: String,
        then: usize,
        otherwise: usize,
    },
    End,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
pub enum WaitEvent {
    Clicked { control: Id },
    Reached { place: Id },
    Condition { name: String },
}
