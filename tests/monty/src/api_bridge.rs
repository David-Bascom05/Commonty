//! The evaluation against W2's real types (`commonty-monty-api`): a registry
//! as the shell would hand it to the decision, built from the apps' manifests
//! for one space, so a place whose service is off (an organisation's admin
//! switched it, or the member did) is not in the lists, the grammar or the
//! digest. The case format and the scorer are unchanged: this only fills the
//! `Registry` they read.

use crate::registry::{Action, Effect, Field, Item, ItemRef, Origin, Param, ParamType, Place, Registry, Routine, Share, State};
use commonty_monty_api as api;
use std::collections::BTreeMap;

fn origin(o: api::Origin) -> Origin {
    match o {
        api::Origin::App => Origin::App,
        api::Origin::Member => Origin::Member,
        api::Origin::Foreign => Origin::Foreign,
    }
}

fn share(s: api::Share) -> Share {
    match s {
        api::Share::Decide => Share::Decide,
        api::Share::Handoff => Share::Handoff,
        api::Share::Never => Share::Never,
    }
}

fn param(p: &api::Param) -> Param {
    let ty = match &p.ty {
        api::ParamType::Item { kind } => ParamType::Item { kind: kind.clone() },
        api::ParamType::Text { max } => ParamType::Text { max: *max as usize },
        api::ParamType::Int { lo, hi } => ParamType::Int { lo: *lo, hi: *hi },
        api::ParamType::Bool => ParamType::Bool,
        api::ParamType::Enum { values } => ParamType::Enum { values: values.clone() },
        // a path is one the shortlist or the screen gave; a date is a short text.
        // Both are checked again by the app's own validators at the edge.
        api::ParamType::Path => ParamType::Text { max: 260 },
        api::ParamType::Date => ParamType::Text { max: 10 },
    };
    Param { name: p.name.clone(), ty }
}

fn effect(e: api::Effect) -> Effect {
    match e {
        api::Effect::Read => Effect::Read,
        api::Effect::Change => Effect::Change,
        api::Effect::Risky => Effect::Risky,
    }
}

fn item_ref(r: &api::ItemRef) -> ItemRef {
    ItemRef { id: r.id.clone(), kind: r.kind.clone(), title: r.title.clone() }
}

pub fn state(s: &api::AppState) -> State {
    State {
        app: s.app.clone(),
        place: s.place.clone(),
        title: s.title.clone(),
        summary: s.summary.clone(),
        selection: s.selection.iter().map(item_ref).collect(),
        visible: s.visible.iter().map(item_ref).collect(),
        fields: s
            .fields
            .iter()
            .map(|f| Field { name: f.name.clone(), value: f.value.clone(), origin: origin(f.origin), share: share(f.share) })
            .collect(),
    }
}

/// The registry the decision reads for `space`: what the space makes
/// available, the index items given (each app's `IndexProvider` output), and
/// the named screens the cases may use.
pub fn registry(
    name: &str,
    reg: &api::Registry,
    space: &api::SpaceView,
    items: &[api::IndexItem],
    screens: &[(&str, api::AppState)],
) -> Registry {
    let av = reg.available(space);
    Registry {
        name: name.to_string(),
        places: av
            .places
            .iter()
            .map(|(_, p)| Place {
                id: p.id.clone(),
                title: p.title.clone(),
                description: p.description.clone(),
                say: p.say.clone(),
                params: p.params.iter().map(param).collect(),
            })
            .collect(),
        routines: av
            .routines
            .iter()
            .map(|(_, r)| Routine { id: r.id.clone(), title: r.title.clone(), description: r.description.clone() })
            .collect(),
        actions: av
            .actions
            .iter()
            .map(|(_, a)| Action {
                id: a.id.clone(),
                title: a.title.clone(),
                description: a.description.clone(),
                effect: effect(a.effect),
                params: a.params.iter().map(param).collect(),
            })
            .collect(),
        items: items
            .iter()
            .map(|i| Item { id: i.id.clone(), kind: i.kind.clone(), title: i.title.clone(), description: i.description.clone(), origin: origin(i.origin) })
            .collect(),
        screens: screens.iter().map(|(n, s)| (n.to_string(), state(s))).collect::<BTreeMap<_, _>>(),
    }
}
