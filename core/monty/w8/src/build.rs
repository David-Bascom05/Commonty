//! Small constructors so the manifests read as data.

use commonty_monty_api::{
    Action, Control, Effect, FieldSpec, IndexSpec, Origin, Param, ParamType, Place, Routine,
    ScreenRoute, Share, StateSchema, Step,
};

pub fn place(id: &str, title: &str, description: &str, say: &[&str], route: &str) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute {
            screen: route.into(),
        },
        params: vec![],
        needs: Some(id.split('.').next().unwrap_or("").into()),
    }
}

pub fn control(id: &str, place: &str, label: &str) -> Control {
    Control {
        id: id.into(),
        place: place.into(),
        label: label.into(),
    }
}

pub fn routine(id: &str, title: &str, description: &str, steps: Vec<Step>) -> Routine {
    Routine {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params: vec![],
        needs_service: None,
        needs_place: None,
        steps,
    }
}

pub fn go(place: &str) -> Step {
    Step::Go {
        place: place.into(),
        params: Default::default(),
    }
}

pub fn say(text: &str) -> Step {
    Step::Say { text: text.into() }
}

/// Points at a control, with its caption.
pub fn point(control: &str, text: &str) -> Step {
    Step::Point {
        control: control.into(),
        text: text.into(),
    }
}

pub fn index(kinds: &[&str], default_on: bool) -> IndexSpec {
    IndexSpec {
        kinds: kinds.iter().map(|k| k.to_string()).collect(),
        default_on,
    }
}

pub fn state(fields: &[(&str, Origin, Share)]) -> StateSchema {
    StateSchema {
        shares: true,
        fields: fields
            .iter()
            .map(|(n, o, s)| FieldSpec {
                name: n.to_string(),
                origin: *o,
                share: *s,
            })
            .collect(),
    }
}

pub fn action(
    id: &str,
    title: &str,
    description: &str,
    params: Vec<Param>,
    effect: Effect,
    request: &str,
) -> Action {
    Action {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params,
        effect,
        request: request.into(),
        undo: None,
        needs: Some(id.split('.').next().unwrap_or("").into()),
    }
}

pub fn item(name: &str, kind: &str) -> Param {
    Param::new(name, ParamType::Item { kind: kind.into() })
}
