//! Monty's side of Files, Photos and Movies (docs/design/monty.md, W5),
//! written against W2's `commonty-monty-api`. Each module is what the
//! service's own `monty.rs` will be; they sit together here until the
//! services' crates take the dependency.
pub mod files;
pub mod movies;
pub mod phrasings;
pub mod photos;
pub mod routes;

use commonty_monty_api::manifest::{Action, Control, Manifest, Param, ParamType, Place, ScreenRoute};

pub(crate) fn place(id: &str, title: &str, description: &str, say: &[&str], screen: &str, params: Vec<Param>, needs: &str) -> Place {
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

pub(crate) fn control(id: &str, place: &str, label: &str) -> Control {
    Control { id: id.into(), place: place.into(), label: label.into() }
}

pub(crate) fn item(name: &str, kind: &str) -> Param {
    Param::new(name, ParamType::Item { kind: kind.into() })
}

#[allow(clippy::too_many_arguments)] // a manifest row, written flat
pub(crate) fn action(id: &str, title: &str, description: &str, params: Vec<Param>, effect: commonty_monty_api::Effect, request: &str, undo: Option<&str>, needs: &str) -> Action {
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

/// Every manifest this crate publishes
pub fn manifests() -> Vec<Manifest> {
    vec![files::manifest(), photos::manifest(), movies::manifest()]
}
