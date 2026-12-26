//! W2's `commonty-monty-api` as this crate reads it: the lists of one space
//! as the decision's registry, a routine as a script for the engine, a
//! screen's state as the decision's state. The decision, grammar and engine
//! keep their own small shapes; this is the one place that knows both.

use crate::decision::Value;
use crate::routines::{Entry, Script, Step, Wait};
use crate::types as t;
use commonty_monty_api as api;

fn origin(o: api::Origin) -> t::Origin {
    match o {
        api::Origin::App => t::Origin::App,
        api::Origin::Member => t::Origin::Member,
        api::Origin::Foreign => t::Origin::Foreign,
    }
}

fn share(s: api::Share) -> t::Share {
    match s {
        api::Share::Decide => t::Share::Decide,
        api::Share::Handoff => t::Share::Handoff,
        api::Share::Never => t::Share::Never,
    }
}

fn param(p: &api::Param) -> t::Param {
    let ty = match &p.ty {
        api::ParamType::Enum { values } => t::ParamType::Enum(values.clone()),
        api::ParamType::Item { kind } => t::ParamType::Item(kind.clone()),
        api::ParamType::Text { max } => t::ParamType::Text(*max as usize),
        api::ParamType::Int { lo, hi } => t::ParamType::Int(*lo, *hi),
        api::ParamType::Bool => t::ParamType::Bool,
        // a path is one the shortlist or the screen gave, never invented
        api::ParamType::Path => t::ParamType::Item("path".into()),
        api::ParamType::Date => t::ParamType::Text(10),
    };
    t::Param { name: p.name.clone(), ty }
}

fn effect(e: api::Effect) -> t::Effect {
    match e {
        api::Effect::Read => t::Effect::Read,
        api::Effect::Change => t::Effect::Change,
        api::Effect::Risky => t::Effect::Risky,
    }
}

/// The places, routines and actions on offer in one space.
pub fn registry(a: &api::Available) -> t::Registry {
    t::Registry {
        places: a.places.iter().map(|(_, p)| t::Place { id: p.id.clone(), title: p.title.clone(), description: p.description.clone(), aliases: p.say.clone() }).collect(),
        routines: a
            .routines
            .iter()
            .map(|(_, r)| t::Routine { id: r.id.clone(), title: r.title.clone(), description: r.description.clone(), params: r.params.iter().map(param).collect() })
            .collect(),
        actions: a
            .actions
            .iter()
            .map(|(_, x)| t::Action {
                id: x.id.clone(),
                title: x.title.clone(),
                description: x.description.clone(),
                params: x.params.iter().map(param).collect(),
                effect: effect(x.effect),
            })
            .collect(),
    }
}

fn item(i: &api::ItemRef) -> t::ItemRef {
    t::ItemRef { id: i.id.clone(), kind: i.kind.clone(), title: i.title.clone(), origin: origin(i.origin) }
}

pub fn state(s: &api::AppState) -> t::AppState {
    t::AppState {
        app: s.app.clone(),
        place: s.place.clone(),
        title: s.title.clone(),
        summary: s.summary.clone(),
        selection: s.selection.iter().map(item).collect(),
        visible: s.visible.iter().map(item).collect(),
        fields: s.fields.iter().map(|f| t::Field { name: f.name.clone(), value: f.value.clone(), origin: origin(f.origin), share: share(f.share) }).collect(),
    }
}

pub fn index_item(i: &api::IndexItem) -> t::ItemRef {
    t::ItemRef { id: i.id.clone(), kind: i.kind.clone(), title: i.title.clone(), origin: origin(i.origin) }
}

/// A routine as a flat script: branches become jumps, and each step that
/// needs the member to be somewhere carries the place of the last `go`.
pub fn script(r: &api::Routine) -> Script {
    let mut out = Vec::new();
    let mut place = r.needs_place.clone();
    flatten(&r.steps, &mut out, &mut place);
    Script { id: r.id.clone(), title: r.title.clone(), steps: out }
}

fn flatten(steps: &[api::Step], out: &mut Vec<Entry>, place: &mut Option<String>) {
    for s in steps {
        match s {
            api::Step::Say { text } => out.push(Entry::new(Step::Say(text.clone()))),
            api::Step::Go { place: p, .. } => {
                out.push(Entry::new(Step::Go { place: p.clone() }));
                *place = Some(p.clone());
            }
            api::Step::Point { control, text } => out.push(Entry { step: Step::Point { control: control.clone(), text: text.clone() }, needs_place: place.clone() }),
            api::Step::Wait { event, timeout_secs } => {
                let on = match event {
                    api::WaitEvent::Clicked { control } => Wait::Control(control.clone()),
                    api::WaitEvent::Reached { place } => Wait::Place(place.clone()),
                    api::WaitEvent::State { predicate } => Wait::Condition(predicate.clone()),
                };
                out.push(Entry { step: Step::Wait { on, timeout_s: Some(*timeout_secs as u64) }, needs_place: place.clone() });
            }
            api::Step::Ask { text, buttons } => out.push(Entry {
                step: Step::Ask { text: text.clone(), buttons: buttons.iter().map(|b| (b.id.clone(), b.label.clone())).collect() },
                needs_place: place.clone(),
            }),
            api::Step::Run { action, args } => out.push(Entry::new(Step::Run {
                action: action.clone(),
                args: args.iter().map(|(k, v)| (k.clone(), Value::Str(v.clone()))).collect(),
            })),
            api::Step::Branch { cond, then, otherwise } => {
                let at = out.len();
                out.push(Entry::new(Step::Branch { cond: cond.clone(), then: at + 1, els: 0 }));
                let before = place.clone();
                flatten(then, out, place);
                let jump = out.len();
                out.push(Entry::new(Step::Jump(0)));
                let els = out.len();
                *place = before;
                flatten(otherwise, out, place);
                let after = out.len();
                out[at].step = Step::Branch { cond: cond.clone(), then: at + 1, els };
                out[jump].step = Step::Jump(after);
            }
            api::Step::End => out.push(Entry::new(Step::End)),
        }
    }
}
