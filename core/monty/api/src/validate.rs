//! Manifest validation: the checks every app's own tests run, so a bad
//! manifest fails the app's build, not the member's day.

use crate::limits;
use crate::manifest::{Manifest, Param, ParamType, Step, WaitEvent};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem(pub String);

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Namespaces nobody may publish an action in: account actions are not
/// requests a program can make (agent.md, What a program may ask). Places for
/// those screens are allowed (go there), actions are not.
pub const FORBIDDEN_ACTION_PREFIXES: &[&str] = &[
    "account.",
    "manage.",
    "devices.",
    "passkeys.",
    "members.",
    "invites.",
    "boxes.",
];

/// Apps that publish places and routines and nothing else.
pub const PLACES_ONLY_APPS: &[&str] = &["passwords"];

fn p(out: &mut Vec<Problem>, s: String) {
    out.push(Problem(s));
}

fn check_text(out: &mut Vec<Problem>, what: &str, s: &str, max: usize) {
    if s.trim().is_empty() {
        p(out, format!("{what} is empty"));
    }
    if s.len() > max {
        p(out, format!("{what} is over {max} bytes"));
    }
}

fn check_params(out: &mut Vec<Problem>, owner: &str, params: &[Param]) {
    let mut seen = HashSet::new();
    for prm in params {
        if prm.name.is_empty() || !seen.insert(prm.name.as_str()) {
            p(
                out,
                format!("{owner}: empty or duplicate parameter {:?}", prm.name),
            );
        }
        match &prm.ty {
            ParamType::Enum { values } => {
                if values.is_empty() {
                    p(out, format!("{owner}.{}: enum with no values", prm.name));
                }
                if values
                    .iter()
                    .any(|v| v.is_empty() || v.contains('"') || v.contains('\\'))
                {
                    p(
                        out,
                        format!(
                            "{owner}.{}: enum value that cannot be a grammar literal",
                            prm.name
                        ),
                    );
                }
            }
            ParamType::Text { max } => {
                if *max == 0 || *max > limits::TEXT_PARAM_MAX {
                    p(
                        out,
                        format!("{owner}.{}: text max {max} out of range", prm.name),
                    );
                }
            }
            ParamType::Int { lo, hi } => {
                if lo > hi {
                    p(out, format!("{owner}.{}: int range is empty", prm.name));
                }
            }
            ParamType::Item { kind } => {
                if kind.is_empty() {
                    p(out, format!("{owner}.{}: item with no kind", prm.name));
                }
            }
            ParamType::Bool | ParamType::Path | ParamType::Date => {}
        }
    }
}

/// All problems with a manifest, empty when it is valid.
pub fn validate(m: &Manifest) -> Vec<Problem> {
    let mut out = Vec::new();
    let app = m.app.as_str();
    if app.is_empty()
        || !app
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        p(&mut out, format!("bad app name {app:?}"));
    }
    let mut ids: HashSet<String> = HashSet::new();
    // true when the id is new; also checks the namespace
    let mut note_id = |out: &mut Vec<Problem>, id: &crate::Id, what: &str| -> bool {
        if !id.is_in_app(app) {
            p(
                out,
                format!("{what} {id} is outside the app's namespace {app:?}"),
            );
        }
        ids.insert(id.as_str().to_string())
    };
    let dup = |out: &mut Vec<Problem>, ok: bool, id: &crate::Id| {
        if !ok {
            p(out, format!("duplicate id {id}"));
        }
    };

    let place_ids: HashSet<&str> = m.places.iter().map(|x| x.id.as_str()).collect();
    let control_ids: HashSet<&str> = m.controls.iter().map(|x| x.id.as_str()).collect();
    let action_ids: HashSet<&str> = m.actions.iter().map(|x| x.id.as_str()).collect();

    for pl in &m.places {
        let ok = note_id(&mut out, &pl.id, "place");
        dup(&mut out, ok, &pl.id);
        check_text(
            &mut out,
            &format!("place {} title", pl.id),
            &pl.title,
            limits::TITLE_BYTES,
        );
        check_text(
            &mut out,
            &format!("place {} description", pl.id),
            &pl.description,
            limits::DESCRIPTION_BYTES,
        );
        if pl.route.is_empty() || pl.route.contains("://") || pl.route.starts_with('/') {
            p(
                &mut out,
                format!(
                    "place {}: route must be a typed route name, not an address",
                    pl.id
                ),
            );
        }
        check_params(&mut out, pl.id.as_str(), &pl.params);
    }
    for c in &m.controls {
        let ok = note_id(&mut out, &c.id, "control");
        dup(&mut out, ok, &c.id);
        if !place_ids.contains(c.place.as_str()) {
            p(
                &mut out,
                format!("control {} names unpublished place {}", c.id, c.place),
            );
        }
        check_text(
            &mut out,
            &format!("control {} label", c.id),
            &c.label,
            limits::TITLE_BYTES,
        );
    }
    for a in &m.actions {
        let ok = note_id(&mut out, &a.id, "action");
        dup(&mut out, ok, &a.id);
        check_text(
            &mut out,
            &format!("action {} title", a.id),
            &a.title,
            limits::TITLE_BYTES,
        );
        check_text(
            &mut out,
            &format!("action {} description", a.id),
            &a.description,
            limits::DESCRIPTION_BYTES,
        );
        if a.request.is_empty() {
            p(&mut out, format!("action {} names no request", a.id));
        }
        for f in FORBIDDEN_ACTION_PREFIXES {
            if a.id.as_str().starts_with(f) || a.request.starts_with(f) {
                p(
                    &mut out,
                    format!("action {}: account actions cannot be published", a.id),
                );
            }
        }
        check_params(&mut out, a.id.as_str(), &a.params);
    }
    for r in &m.routines {
        let ok = note_id(&mut out, &r.id, "routine");
        dup(&mut out, ok, &r.id);
        check_text(
            &mut out,
            &format!("routine {} title", r.id),
            &r.title,
            limits::TITLE_BYTES,
        );
        check_text(
            &mut out,
            &format!("routine {} description", r.id),
            &r.description,
            limits::DESCRIPTION_BYTES,
        );
        check_params(&mut out, r.id.as_str(), &r.params);
        if r.steps.is_empty() || r.steps.len() > limits::ROUTINE_STEPS {
            p(
                &mut out,
                format!("routine {} has {} steps", r.id, r.steps.len()),
            );
        }
        if !matches!(r.steps.last(), Some(Step::End)) {
            p(
                &mut out,
                format!("routine {} does not end with an end step", r.id),
            );
        }
        for (i, s) in r.steps.iter().enumerate() {
            let at = |m: &str| format!("routine {} step {i}: {m}", r.id);
            match s {
                Step::Say { text } => check_text(&mut out, &at("say text"), text, 600),
                Step::Go { place } => {
                    if !place_ids.contains(place.as_str()) {
                        p(&mut out, at(&format!("goes to unpublished place {place}")));
                    }
                }
                Step::Point { control, text } => {
                    check_text(&mut out, &at("point text"), text, 600);
                    if !control_ids.contains(control.as_str()) {
                        p(
                            &mut out,
                            at(&format!("points at unpublished control {control}")),
                        );
                    }
                }
                Step::Wait { event, timeout_s } => {
                    if *timeout_s == 0 {
                        p(&mut out, at("a wait needs a timeout"));
                    }
                    match event {
                        WaitEvent::Clicked { control }
                            if !control_ids.contains(control.as_str()) =>
                        {
                            p(
                                &mut out,
                                at(&format!("waits on unpublished control {control}")),
                            )
                        }
                        WaitEvent::Reached { place } if !place_ids.contains(place.as_str()) => p(
                            &mut out,
                            at(&format!("waits for unpublished place {place}")),
                        ),
                        _ => {}
                    }
                }
                Step::Ask { text, buttons } => {
                    check_text(&mut out, &at("ask text"), text, 600);
                    if buttons.len() < 2
                        || buttons.len() > 4
                        || buttons.iter().any(|b| b.is_empty())
                    {
                        p(&mut out, at("an ask needs two to four buttons"));
                    }
                }
                Step::Run { action } => {
                    if !action_ids.contains(action.as_str()) {
                        p(&mut out, at(&format!("runs unpublished action {action}")));
                    }
                }
                Step::Branch {
                    then, otherwise, ..
                } => {
                    if *then >= r.steps.len() || *otherwise >= r.steps.len() {
                        p(&mut out, at("branch target out of range"));
                    }
                    if *then <= i || *otherwise <= i {
                        p(&mut out, at("a branch may only go forward"));
                    }
                }
                Step::End => {}
            }
        }
    }
    if PLACES_ONLY_APPS.contains(&app)
        && (!m.actions.is_empty()
            || m.publishes_items
            || !m.state.fields.is_empty()
            || !m.state.item_kinds.is_empty())
    {
        p(
            &mut out,
            format!("{app} publishes places and routines only: no actions, items or state"),
        );
    }
    out
}
