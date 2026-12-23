//! What an app says about its screen. The only view Monty has of a screen:
//! no screenshots, no page text, no accessibility tree.

use crate::limits::Limits;
use crate::manifest::Manifest;
use crate::problem::{Code, Problem};
use serde::{Deserialize, Serialize};

/// Who wrote a piece of text. It decides how the text is treated: `Foreign`
/// is only ever put in a tagged, escaped data block (monty.md, Prompt).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// the app's own words
    App,
    /// a name or note the member made
    Member,
    /// anything somebody else wrote or the web served: a mail subject, a
    /// shared folder's name, a commit message, a page title
    Foreign,
}

/// How far a field may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Share {
    /// only to the decision model (the default)
    Decide,
    /// also to a hand-off model, if the route is allowed
    Handoff,
    /// shown on screen, never given to Monty
    Never,
}

/// Who is about to read a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    Decision,
    Handoff,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldSpec {
    pub name: String,
    pub origin: Origin,
    pub share: Share,
}

/// The fields an app may ever share. A screen that shares nothing has
/// `shares: false` (Passwords, lock screens).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateSchema {
    pub shares: bool,
    pub fields: Vec<FieldSpec>,
}

impl StateSchema {
    pub fn none() -> StateSchema {
        StateSchema {
            shares: false,
            fields: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemRef {
    pub id: String,
    pub kind: String,
    pub title: String,
    /// a mail's subject is `Foreign` even in a selection
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    pub value: String,
    pub origin: Origin,
    pub share: Share,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppState {
    pub app: String,
    /// a Place id of this app
    pub place: String,
    pub title: String,
    /// app-written: "Files, folder Taxes 2026, 12 items, 3 selected, sorted by date"
    pub summary: String,
    pub selection: Vec<ItemRef>,
    pub visible: Vec<ItemRef>,
    pub fields: Vec<Field>,
    pub control_in_focus: Option<String>,
}

/// Cut at a character boundary, never inside one.
pub fn cut(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}

impl AppState {
    /// What the core makes of what an app returned, before anything else sees
    /// it (monty.md, Threats 8): the caps are enforced, fields the schema does
    /// not list are dropped, and each field's origin and share are the
    /// schema's, not the app's per-call claim. An app cannot share more than
    /// its schema says, nor mark foreign text as its own.
    pub fn normalize(self, m: &Manifest, lim: &Limits) -> Result<AppState, Problem> {
        let at = format!("{}.state", m.app);
        if !m.state.shares {
            return Err(Problem::new(
                Code::NotOffered,
                at,
                "this app shares no state",
            ));
        }
        if self.app != m.app {
            return Err(Problem::new(Code::BadState, at, "state names another app"));
        }
        if m.place(&self.place).is_none() {
            return Err(Problem::new(
                Code::BadState,
                at,
                "state's place is not published",
            ));
        }
        let item = |r: ItemRef| ItemRef {
            id: cut(&clean(&r.id), lim.id_bytes * 2),
            kind: cut(&clean(&r.kind), lim.id_bytes),
            title: cut(&clean(&r.title), lim.item_title_bytes),
            origin: r.origin,
        };
        let mut fields: Vec<Field> = Vec::new();
        for f in self.fields {
            if fields.len() >= lim.fields || fields.iter().any(|g| g.name == f.name) {
                continue;
            }
            let Some(spec) = m.state.fields.iter().find(|s| s.name == f.name) else {
                continue;
            };
            fields.push(Field {
                name: f.name,
                value: cut(&clean(&f.value), lim.field_value_bytes),
                origin: spec.origin,
                share: spec.share,
            });
        }
        Ok(AppState {
            app: self.app,
            title: cut(&clean(&self.title), lim.title_bytes),
            summary: cut(&clean(&self.summary), lim.summary_bytes),
            selection: self
                .selection
                .into_iter()
                .take(lim.selection)
                .map(item)
                .collect(),
            visible: self
                .visible
                .into_iter()
                .take(lim.visible)
                .map(item)
                .collect(),
            fields,
            control_in_focus: self.control_in_focus.filter(|c| m.control(c).is_some()),
            place: self.place,
        })
    }

    /// The state as one audience may read it: `Never` fields are gone for
    /// everyone; a hand-off model gets only what is marked for it. The chip
    /// "Monty can see ..." shows exactly this.
    pub fn view(&self, who: Audience) -> AppState {
        let mut s = self.clone();
        s.fields.retain(|f| {
            !matches!(
                (f.share, who),
                (Share::Never, _) | (Share::Decide, Audience::Handoff)
            )
        });
        s
    }

    /// Does this state carry text somebody else wrote? A turn that did asks
    /// before any change or risky action (monty.md, Actions).
    pub fn has_foreign(&self, who: Audience) -> bool {
        let v = self.view(who);
        v.fields.iter().any(|f| f.origin == Origin::Foreign)
            || v.selection
                .iter()
                .chain(&v.visible)
                .any(|i| i.origin == Origin::Foreign)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_keeps_characters_whole() {
        assert_eq!(cut("héllo", 2), "h");
        assert_eq!(cut("héllo", 3), "hé");
        assert_eq!(cut("abc", 10), "abc");
    }
}
