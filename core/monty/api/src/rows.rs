//! A manifest's rows written flat, for the services that write theirs so
use crate::manifest::{Action, Control, Effect, Param, ParamType, Place, ScreenRoute};

pub fn place(id: &str, title: &str, description: &str, say: &[&str], screen: &str, params: Vec<Param>, needs: &str) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute { screen: screen.into() },
        params,
        needs: Some(needs.into()),
    }
}

pub fn control(id: &str, place: &str, label: &str) -> Control {
    Control { id: id.into(), place: place.into(), label: label.into() }
}

pub fn item(name: &str, kind: &str) -> Param {
    Param::new(name, ParamType::Item { kind: kind.into() })
}

#[allow(clippy::too_many_arguments)] // a manifest row, written flat
pub fn action(id: &str, title: &str, description: &str, params: Vec<Param>, effect: Effect, request: &str, undo: Option<&str>, needs: &str) -> Action {
    Action {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params,
        effect,
        request: request.into(),
        undo: undo.map(str::to_string),
        needs: Some(needs.into()),
    }
}
