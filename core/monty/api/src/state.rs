//! What an app says about its screen, and its index of the member's things.

use crate::limits;
use serde::{Deserialize, Serialize};

/// Who wrote a piece of text. Decides how it is treated: `Foreign` text
/// (somebody else's words, or the web's) is only ever data, and a turn that
/// included any makes change and risky actions ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    App,
    Member,
    Foreign,
}

/// How far a field may go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Share {
    /// Only to the decision model (the default).
    #[default]
    Decide,
    /// Also to a hand-off model, if the route allows.
    Handoff,
    /// On screen, not given to Monty.
    Never,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub value: String,
    pub origin: Origin,
    #[serde(default)]
    pub share: Share,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemRef {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub origin: Origin,
}

/// The fields an app's screens may share. Fields not listed are dropped.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StateSchema {
    pub fields: Vec<String>,
    /// Item kinds that may appear in selection and visible.
    pub item_kinds: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AppState {
    pub app: String,
    /// A place id of the app's manifest.
    pub place: String,
    pub title: String,
    pub summary: String,
    pub selection: Vec<ItemRef>,
    pub visible: Vec<ItemRef>,
    pub fields: Vec<Field>,
    pub control_in_focus: Option<String>,
}

fn cut(s: &str, max: usize) -> String {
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
    /// What the core lets through: caps enforced, fields the schema does not
    /// list dropped, `Share::Never` stripped, item kinds the schema does not
    /// list dropped. The core does this, not the app, so an app bug cannot
    /// share more than its schema says.
    pub fn sanitise(&self, schema: &StateSchema) -> AppState {
        let keep_item = |i: &ItemRef| schema.item_kinds.contains(&i.kind);
        let clean_item = |i: &ItemRef| ItemRef {
            id: cut(&i.id, 120),
            kind: i.kind.clone(),
            title: cut(&i.title, limits::TITLE_BYTES),
            origin: i.origin,
        };
        AppState {
            app: self.app.clone(),
            place: self.place.clone(),
            title: cut(&self.title, limits::TITLE_BYTES),
            summary: cut(&self.summary, limits::SUMMARY_BYTES),
            selection: self
                .selection
                .iter()
                .filter(|i| keep_item(i))
                .take(limits::SELECTION_ITEMS)
                .map(clean_item)
                .collect(),
            visible: self
                .visible
                .iter()
                .filter(|i| keep_item(i))
                .take(limits::VISIBLE_ITEMS)
                .map(clean_item)
                .collect(),
            fields: self
                .fields
                .iter()
                .filter(|f| f.share != Share::Never)
                .filter(|f| schema.fields.contains(&f.name))
                .take(limits::FIELDS)
                .map(|f| Field {
                    name: f.name.clone(),
                    value: cut(&f.value, limits::FIELD_VALUE_BYTES),
                    origin: f.origin,
                    share: f.share,
                })
                .collect(),
            control_in_focus: self.control_in_focus.clone(),
        }
    }

    /// Whether any text in this state was written by somebody else. A turn
    /// that carries it asks before any change or risky action.
    pub fn has_foreign(&self) -> bool {
        self.selection
            .iter()
            .chain(self.visible.iter())
            .any(|i| i.origin == Origin::Foreign)
            || self.fields.iter().any(|f| f.origin == Origin::Foreign)
    }

    /// The chip's text: "Monty can see: <summary>".
    pub fn chip(&self) -> String {
        format!("Monty can see: {}", self.summary)
    }
}

/// One of the member's things, published for finding and going to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub description: String,
    /// The place id that opens it.
    pub place: String,
    pub origin: Origin,
    pub updated: u64,
}

/// A service's side of the index. Titles and descriptions only, never
/// bodies. Built on the device from what it already holds.
pub trait IndexProvider {
    /// Every item the member might want to go to or act on, in one space.
    fn items(&self, space: &str) -> Vec<IndexItem>;
}
