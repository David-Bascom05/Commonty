//! The validators. A manifest that fails them fails the app's tests, not the
//! member's day (monty.md, Registration).

use crate::ids;
use crate::index::IndexItem;
use crate::limits::Limits;
use crate::manifest::*;
use crate::problem::{Code, Problem};
use crate::requests::RequestSet;
use std::collections::HashSet;

struct V<'a> {
    m: &'a Manifest,
    lim: &'a Limits,
    out: Vec<Problem>,
}

fn text_ok(s: &str) -> bool {
    !s.trim().is_empty() && !s.chars().any(|c| c.is_control())
}

impl V<'_> {
    fn bad(&mut self, code: Code, at: &str, msg: impl Into<String>) {
        self.out.push(Problem::new(code, at, msg));
    }

    /// The id is well formed and under this app's own name.
    fn id(&mut self, id: &str) -> bool {
        if !ids::id_ok(id, self.lim.id_bytes) {
            self.bad(
                Code::BadId,
                id,
                "not lowercase words joined by '.' and '-', or too long",
            );
            return false;
        }
        if !ids::in_namespace(id, &self.m.app) {
            self.bad(
                Code::WrongNamespace,
                id,
                format!("must start with '{}.'", self.m.app),
            );
            return false;
        }
        true
    }

    fn title(&mut self, at: &str, t: &str) {
        if t.trim().is_empty() {
            self.bad(Code::MissingTitle, at, "no title");
        } else if !text_ok(t) {
            self.bad(Code::BadText, at, "control characters in the title");
        } else if t.len() > self.lim.title_bytes {
            self.bad(Code::TooLong, at, "title too long");
        }
    }

    fn description(&mut self, at: &str, d: &str) {
        if d.trim().is_empty() {
            self.bad(Code::MissingDescription, at, "no description");
        } else if !text_ok(d) {
            self.bad(Code::BadText, at, "control characters in the description");
        } else if d.len() > self.lim.description_bytes {
            self.bad(Code::TooLong, at, "description too long");
        }
    }

    fn line(&mut self, at: &str, t: &str, max: usize) {
        if !text_ok(t) {
            self.bad(Code::BadText, at, "empty, or control characters");
        } else if t.len() > max {
            self.bad(Code::TooLong, at, "too long");
        }
    }

    fn params(&mut self, at: &str, ps: &[Param]) {
        let mut seen = HashSet::new();
        for p in ps {
            let here = format!("{at}({})", p.name);
            if !ids::id_ok(&format!("p.{}", p.name), 40) || !seen.insert(p.name.as_str()) {
                self.bad(
                    Code::BadParam,
                    &here,
                    "name is not a lowercase word, or repeated",
                );
            }
            match &p.ty {
                ParamType::Enum { values } => {
                    let uniq: HashSet<_> = values.iter().collect();
                    if values.is_empty()
                        || uniq.len() != values.len()
                        || values
                            .iter()
                            .any(|v| !text_ok(v) || v.len() > 60 || v.contains('"'))
                    {
                        self.bad(
                            Code::BadParam,
                            &here,
                            "enum needs distinct short plain values",
                        );
                    }
                }
                ParamType::Item { kind } => {
                    if !ids::id_ok(&format!("k.{kind}"), 40) {
                        self.bad(Code::BadParam, &here, "item kind is not a lowercase word");
                    }
                }
                ParamType::Text { max } => {
                    if *max == 0 || *max > self.lim.text_param_max {
                        self.bad(Code::BadParam, &here, "text max is 0 or over the limit");
                    }
                }
                ParamType::Int { lo, hi } => {
                    if lo > hi {
                        self.bad(Code::BadParam, &here, "int range is empty");
                    }
                }
                ParamType::Bool | ParamType::Path | ParamType::Date => {}
            }
        }
    }

    /// An id that must be published. Under this app's name it must exist in
    /// this manifest; under another's, the registry checks it.
    fn local_ref(&mut self, at: &str, id: &str, exists: bool) {
        if ids::in_namespace(id, &self.m.app) && !exists {
            self.bad(
                Code::UnknownRef,
                at,
                format!("'{id}' is not published by this app"),
            );
        } else if !ids::in_namespace(id, &self.m.app) && !ids::id_ok(id, self.lim.id_bytes) {
            self.bad(Code::UnknownRef, at, format!("'{id}' is not an id"));
        }
    }

    fn steps(&mut self, r: &Routine, steps: &[Step], depth: usize, count: &mut usize) {
        if depth > self.lim.routine_depth {
            self.bad(Code::RoutineShape, &r.id, "branches nested too deep");
            return;
        }
        for (i, s) in steps.iter().enumerate() {
            *count += 1;
            let at = format!("{}.step[{i}]", r.id);
            match s {
                Step::Say { text } => self.line(&at, text, 600),
                Step::Go { place, params } => {
                    self.local_ref(&at, place, self.m.place(place).is_some());
                    if let Some(p) = self.m.place(place) {
                        for k in params.keys() {
                            if !p.params.iter().any(|q| &q.name == k) {
                                self.bad(
                                    Code::UnknownRef,
                                    &at,
                                    format!("place has no param '{k}'"),
                                );
                            }
                        }
                    }
                }
                Step::Point { control, text } => {
                    // a routine can point at only the app's own controls
                    if self.m.control(control).is_none() {
                        self.bad(
                            Code::UnknownRef,
                            &at,
                            format!("'{control}' is not a published control"),
                        );
                    }
                    self.line(&at, text, 300);
                }
                Step::Wait {
                    event,
                    timeout_secs,
                } => {
                    if *timeout_secs == 0 || *timeout_secs > self.lim.wait_secs_max {
                        self.bad(
                            Code::RoutineShape,
                            &at,
                            "a wait needs a timeout, within the limit",
                        );
                    }
                    match event {
                        WaitEvent::Clicked { control } if self.m.control(control).is_none() => {
                            self.bad(
                                Code::UnknownRef,
                                &at,
                                format!("'{control}' is not a published control"),
                            );
                        }
                        WaitEvent::Reached { place } => {
                            self.local_ref(&at, place, self.m.place(place).is_some());
                        }
                        WaitEvent::State { predicate }
                            if !ids::in_namespace(predicate, &self.m.app)
                                || !ids::id_ok(predicate, self.lim.id_bytes) =>
                        {
                            self.bad(
                                Code::WrongNamespace,
                                &at,
                                "a predicate is the app's own, 'app.name'",
                            );
                        }
                        _ => {}
                    }
                }
                Step::Ask { text, buttons } => {
                    self.line(&at, text, 600);
                    if buttons.is_empty() || buttons.len() > self.lim.ask_buttons {
                        self.bad(
                            Code::RoutineShape,
                            &at,
                            "an ask has 1 to the limit's buttons",
                        );
                    }
                    let mut seen = HashSet::new();
                    for b in buttons {
                        if !seen.insert(b.id.as_str()) || !ids::id_ok(&format!("b.{}", b.id), 40) {
                            self.bad(
                                Code::RoutineShape,
                                &at,
                                "button ids are distinct lowercase words",
                            );
                        }
                        self.line(&at, &b.label, 40);
                    }
                }
                Step::Run { action, args } => {
                    if !ids::in_namespace(action, &self.m.app) {
                        self.bad(
                            Code::WrongNamespace,
                            &at,
                            "a routine runs its own app's actions",
                        );
                    } else if self.m.action(action).is_none() {
                        self.bad(
                            Code::UnknownRef,
                            &at,
                            format!("'{action}' is not published by this app"),
                        );
                    }
                    if let Some(a) = self.m.action(action) {
                        for k in args.keys() {
                            if !a.params.iter().any(|q| &q.name == k) {
                                self.bad(
                                    Code::UnknownRef,
                                    &at,
                                    format!("action has no param '{k}'"),
                                );
                            }
                        }
                    }
                }
                Step::Branch {
                    cond,
                    then,
                    otherwise,
                } => {
                    if !ids::in_namespace(cond, &self.m.app) || !ids::id_ok(cond, self.lim.id_bytes)
                    {
                        self.bad(
                            Code::WrongNamespace,
                            &at,
                            "a condition is the app's own predicate, 'app.name'",
                        );
                    }
                    self.steps(r, then, depth + 1, count);
                    self.steps(r, otherwise, depth + 1, count);
                }
                Step::End => {}
            }
        }
    }
}

/// Everything that can be checked about one manifest on its own. References
/// to another app's ids are left to [`crate::Registry`].
pub fn validate_manifest(m: &Manifest, reqs: &RequestSet, lim: &Limits) -> Vec<Problem> {
    let mut v = V {
        m,
        lim,
        out: vec![],
    };
    let app = m.app.as_str();
    if !ids::app_name_ok(app, lim.id_bytes) || ids::RESERVED_APPS.contains(&app) {
        v.bad(
            Code::BadId,
            app,
            "not a lowercase app name, or a reserved one",
        );
        return v.out;
    }
    if m.places.len() > lim.places
        || m.actions.len() > lim.actions
        || m.routines.len() > lim.routines
    {
        v.bad(
            Code::TooLong,
            app,
            "more places, actions or routines than the limit",
        );
    }

    let mut seen: HashSet<&str> = HashSet::new();
    let all = m
        .places
        .iter()
        .map(|p| p.id.as_str())
        .chain(m.controls.iter().map(|c| c.id.as_str()))
        .chain(m.actions.iter().map(|a| a.id.as_str()))
        .chain(m.routines.iter().map(|r| r.id.as_str()));
    for id in all {
        if !seen.insert(id) {
            v.bad(Code::Duplicate, id, "id published twice");
        }
    }

    for p in &m.places {
        v.id(&p.id);
        v.title(&p.id, &p.title);
        v.description(&p.id, &p.description);
        if !ids::route_ok(&p.route.screen) {
            v.bad(
                Code::BadRoute,
                &p.id,
                "a route is lowercase screen names, never a URL",
            );
        }
        if p.say.len() > lim.aliases {
            v.bad(Code::TooLong, &p.id, "too many aliases");
        }
        for a in &p.say {
            v.line(&p.id, a, lim.alias_bytes);
        }
        v.params(&p.id, &p.params);
        if let Some(n) = &p.needs {
            if !ids::id_ok(&format!("{n}.x"), 40) {
                v.bad(Code::BadId, &p.id, "needs is a service name");
            }
        }
    }

    for c in &m.controls {
        v.id(&c.id);
        v.line(&c.id, &c.label, lim.title_bytes);
        if m.place(&c.place).is_none() {
            v.bad(
                Code::UnknownRef,
                &c.id,
                format!("place '{}' is not published", c.place),
            );
        }
    }

    for a in &m.actions {
        v.id(&a.id);
        v.title(&a.id, &a.title);
        v.description(&a.id, &a.description);
        v.params(&a.id, &a.params);
        if let Some(n) = &a.needs {
            if !ids::id_ok(&format!("{n}.x"), 40) {
                v.bad(Code::BadId, &a.id, "needs is a service name");
            }
        }
        if ids::forbidden_action(&a.id)
            || ids::forbidden_action(app)
            || ids::forbidden_action(&a.request)
        {
            v.bad(
                Code::Forbidden,
                &a.id,
                "account actions are places, never actions",
            );
        }
        match reqs.floor(&a.request) {
            None => v.bad(
                Code::UnknownRequest,
                &a.id,
                format!("'{}' is not a request", a.request),
            ),
            Some(floor) if a.effect < floor => v.bad(
                Code::EffectBelowRequest,
                &a.id,
                format!(
                    "{:?} is below what '{}' needs ({:?})",
                    a.effect, a.request, floor
                ),
            ),
            _ => {}
        }
        if let Some(u) = &a.undo {
            match m.action(u) {
                None => v.bad(
                    Code::BadUndo,
                    &a.id,
                    "undo names an action this app does not publish",
                ),
                Some(b) if b.undo.is_some() || u == &a.id => {
                    v.bad(Code::BadUndo, &a.id, "an undo has no undo of its own")
                }
                Some(b) if b.effect == Effect::Risky => {
                    v.bad(Code::BadUndo, &a.id, "an undo is not itself risky")
                }
                _ => {}
            }
            if a.effect == Effect::Read {
                v.bad(Code::BadUndo, &a.id, "a read has nothing to undo");
            }
        }
    }

    for r in &m.routines {
        v.id(&r.id);
        v.title(&r.id, &r.title);
        v.description(&r.id, &r.description);
        v.params(&r.id, &r.params);
        if r.steps.is_empty() {
            v.bad(Code::RoutineShape, &r.id, "a routine with no steps");
        }
        if let Some(p) = &r.needs_place {
            v.local_ref(&r.id, p, m.place(p).is_some());
        }
        let mut n = 0;
        v.steps(r, &r.steps, 0, &mut n);
        if n > lim.routine_steps {
            v.bad(Code::RoutineShape, &r.id, "more steps than the limit");
        }
    }

    // state
    let mut names = HashSet::new();
    for f in &m.state.fields {
        if !ids::id_ok(&format!("f.{}", f.name), 40) || !names.insert(f.name.as_str()) {
            v.bad(
                Code::BadState,
                app,
                format!("field '{}' is not a distinct lowercase word", f.name),
            );
        }
    }
    if !m.state.shares && !m.state.fields.is_empty() {
        v.bad(Code::BadState, app, "fields on a state that shares nothing");
    }
    if m.state.fields.len() > lim.fields {
        v.bad(Code::TooLong, app, "more state fields than the cap");
    }

    // index
    let mut kinds = HashSet::new();
    for k in &m.index.kinds {
        if !ids::id_ok(&format!("k.{k}"), 40) || !kinds.insert(k.as_str()) {
            v.bad(
                Code::BadId,
                app,
                format!("index kind '{k}' is not a distinct lowercase word"),
            );
        }
    }

    // Passwords publishes places and routines and nothing else
    // (monty.md, Rules it keeps; Threats 9)
    if app == "passwords"
        && (m.state.shares
            || !m.state.fields.is_empty()
            || m.index.offered()
            || !m.actions.is_empty())
    {
        v.bad(
            Code::PlacesAndRoutinesOnly,
            app,
            "Passwords: no state, items or actions",
        );
    }
    v.out
}

/// The items an index provider returned: well formed, in the app's own
/// namespace, of a kind it declared, opening a published place.
pub fn validate_items(m: &Manifest, items: &[IndexItem], lim: &Limits) -> Vec<Problem> {
    let mut out = vec![];
    if !items.is_empty() && !m.index.offered() {
        out.push(Problem::new(
            Code::NotOffered,
            &m.app,
            "items from an app that offers no index",
        ));
        return out;
    }
    let mut seen = HashSet::new();
    for it in items {
        let at = format!("{}:item({})", m.app, it.id);
        let mut bad = |msg: &str| out.push(Problem::new(Code::BadItem, &at, msg));
        if !it.id.starts_with(&format!("{}:", m.app))
            || it.id.len() > lim.id_bytes * 2
            || !text_ok(&it.id)
        {
            bad("item ids are 'app:...'");
        }
        if !seen.insert(it.id.as_str()) {
            bad("item listed twice");
        }
        if !m.index.kinds.contains(&it.kind) {
            bad("a kind the manifest does not declare");
        }
        if !text_ok(&it.title) || it.title.len() > lim.item_title_bytes {
            bad("title empty, with control characters, or too long");
        }
        if (!it.description.is_empty() && !text_ok(&it.description))
            || it.description.len() > lim.item_description_bytes
        {
            bad("description with control characters or too long");
        }
        if m.place(&it.place).is_none() {
            bad("opens a place the app does not publish");
        }
    }
    out
}

/// Place ids in another app's namespace that this manifest's routines name:
/// `(where, place id)`. The registry checks they exist.
pub fn foreign_place_refs(m: &Manifest) -> Vec<(String, String)> {
    fn walk(m: &Manifest, r: &Routine, steps: &[Step], out: &mut Vec<(String, String)>) {
        for (i, s) in steps.iter().enumerate() {
            let at = format!("{}.step[{i}]", r.id);
            let mut add = |p: &String| {
                if !ids::in_namespace(p, &m.app) {
                    out.push((at.clone(), p.clone()));
                }
            };
            match s {
                Step::Go { place, .. } => add(place),
                Step::Wait {
                    event: WaitEvent::Reached { place },
                    ..
                } => add(place),
                Step::Branch {
                    then, otherwise, ..
                } => {
                    walk(m, r, then, out);
                    walk(m, r, otherwise, out);
                }
                _ => {}
            }
        }
    }
    let mut out = vec![];
    for r in &m.routines {
        if let Some(p) = &r.needs_place {
            if !ids::in_namespace(p, &m.app) {
                out.push((r.id.clone(), p.clone()));
            }
        }
        walk(m, r, &r.steps, &mut out);
    }
    out
}
