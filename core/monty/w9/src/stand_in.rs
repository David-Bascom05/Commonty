//! STAND-IN for W2's `commonty-monty-api` (monty.md, Registration). The shapes
//! are the doc's; W2 owns the real ones. When W2 PR 1 lands, this file is
//! deleted and `use crate::stand_in` becomes `use commonty_monty_api`.

#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    Enum(&'static [&'static str]),
    Item(&'static str),
    Text(usize),
    Int(i64, i64),
    Bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Read,
    Change,
    Risky,
}

/// A typed screen route: the window's screen name and, for Settings, its tab.
/// Never a free URL.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenRoute {
    pub screen: &'static str,
    pub tab: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct Place {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub say: &'static [&'static str],
    pub route: ScreenRoute,
    /// the app (Settings, Apps key) whose switch must be on, if any
    pub needs: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct Control {
    pub id: &'static str,
    pub place: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone)]
pub struct Action {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub params: Vec<(&'static str, Param)>,
    pub effect: Effect,
    /// agent.md's request name
    pub request: &'static str,
}

#[derive(Debug, Clone)]
pub enum Step {
    Go(&'static str),
    Point { control: &'static str, text: &'static str },
    Wait { text: &'static str },
    Say(&'static str),
}

#[derive(Debug, Clone)]
pub struct Routine {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone)]
pub struct Manifest {
    pub app: &'static str,
    pub version: u32,
    pub places: Vec<Place>,
    pub controls: Vec<Control>,
    pub actions: Vec<Action>,
    pub routines: Vec<Routine>,
    /// W9's apps publish no item index (their things are settings, not items)
    pub has_index: bool,
}
