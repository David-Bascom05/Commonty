//! The contract test each app runs (monty.md, Tests): one call in the app's
//! own tests, and everything the registration promises is checked.
//!
//! ```ignore
//! #[test]
//! fn monty_contract() {
//!     commonty_monty_api::kit::assert_clean(
//!         commonty_monty_api::kit::check_app(&MyApp, &requests, &Limits::default()),
//!     );
//! }
//! ```

use crate::index::IndexItem;
use crate::limits::Limits;
use crate::problem::{Code, Problem};
use crate::registry::Registry;
use crate::requests::RequestSet;
use crate::state::{Audience, Origin, Share};
use crate::validate::{validate_items, validate_manifest};
use crate::MontyApp;

/// What an app must keep: the manifest validates and does not change under
/// the shell; the state it returns is within its schema and caps; its items
/// are valid; the Passwords rule holds.
pub fn check_app(app: &dyn MontyApp, reqs: &RequestSet, lim: &Limits) -> Vec<Problem> {
    let m = app.manifest();
    let mut out = validate_manifest(&m, reqs, lim);
    if app.manifest() != m {
        out.push(Problem::new(
            Code::BadState,
            &m.app,
            "the manifest changes between calls",
        ));
    }

    match (app.state(), m.state.shares) {
        (Some(_), false) => out.push(Problem::new(
            Code::NotOffered,
            &m.app,
            "returns a state but shares none",
        )),
        (Some(s), true) => {
            let at = format!("{}.state", m.app);
            let over = |n: usize, cap: usize, what: &str, out: &mut Vec<Problem>| {
                if n > cap {
                    out.push(Problem::new(
                        Code::TooLong,
                        &at,
                        format!("{what} over its cap"),
                    ));
                }
            };
            over(s.summary.len(), lim.summary_bytes, "summary", &mut out);
            over(s.selection.len(), lim.selection, "selection", &mut out);
            over(s.visible.len(), lim.visible, "visible", &mut out);
            over(s.fields.len(), lim.fields, "fields", &mut out);
            for f in &s.fields {
                over(
                    f.value.len(),
                    lim.field_value_bytes,
                    "a field value",
                    &mut out,
                );
                match m.state.fields.iter().find(|x| x.name == f.name) {
                    None => out.push(Problem::new(
                        Code::BadState,
                        &at,
                        format!("field '{}' is not in the schema", f.name),
                    )),
                    // an app cannot upgrade its own words: a field the schema
                    // marks foreign or never must be returned as such
                    Some(spec) if spec.origin != f.origin || spec.share != f.share => {
                        out.push(Problem::new(
                            Code::BadState,
                            &at,
                            format!("field '{}' differs from the schema", f.name),
                        ))
                    }
                    _ => {}
                }
            }
            if let Err(p) = s.normalize(&m, lim) {
                out.push(p);
            }
        }
        (None, _) => {}
    }

    match app.index() {
        None if m.index.offered() => out.push(Problem::new(
            Code::NotOffered,
            &m.app,
            "declares an index but has no provider",
        )),
        None => {}
        Some(_) if !m.index.offered() => out.push(Problem::new(
            Code::NotOffered,
            &m.app,
            "has a provider but declares no index",
        )),
        Some(p) => out.extend(validate_items(&m, &p.items("space"), lim)),
    }
    out
}

/// The same checks across all the apps of a registry, plus the cross-app
/// ones (one manifest per app, other apps' places exist).
pub fn check_registry(apps: &[&dyn MontyApp], reqs: &RequestSet, lim: &Limits) -> Vec<Problem> {
    let mut out: Vec<Problem> = apps.iter().flat_map(|a| check_app(*a, reqs, lim)).collect();
    if let Err(p) = Registry::new(apps.iter().map(|a| a.manifest()).collect(), reqs, lim) {
        for q in p {
            if !out.contains(&q) {
                out.push(q);
            }
        }
    }
    out
}

/// Panics with every problem, so a failing contract test says everything.
pub fn assert_clean(problems: Vec<Problem>) {
    if !problems.is_empty() {
        let lines: Vec<String> = problems.iter().map(|p| p.to_string()).collect();
        panic!(
            "monty contract: {} problem(s)\n{}",
            lines.len(),
            lines.join("\n")
        );
    }
}

/// Items by origin, for tests that hold the foreign rule: a mail thread's
/// subject must say `Foreign`.
pub fn items_with_origin(items: &[IndexItem], o: Origin) -> usize {
    items.iter().filter(|i| i.origin == o).count()
}

/// No `never` field is in what any audience may read: a helper for the
/// "nothing marked never reaches a prompt" test of W1's prompt builder.
pub fn leaks_never(s: &crate::state::AppState) -> bool {
    [Audience::Decision, Audience::Handoff]
        .iter()
        .any(|a| s.view(*a).fields.iter().any(|f| f.share == Share::Never))
}

/// Phrasings per published id in the evaluation set (monty.md, Evaluation):
/// every place, routine and action has at least `min`. `counts` is the set's
/// count by id; the evaluation set itself is W3's.
pub fn check_phrasings(
    m: &crate::manifest::Manifest,
    counts: &std::collections::HashMap<String, usize>,
    min: usize,
) -> Vec<Problem> {
    let ids = m
        .places
        .iter()
        .map(|x| x.id.as_str())
        .chain(m.routines.iter().map(|x| x.id.as_str()))
        .chain(m.actions.iter().map(|x| x.id.as_str()));
    ids.filter(|id| counts.get(*id).copied().unwrap_or(0) < min)
        .map(|id| {
            Problem::new(
                Code::MissingDescription,
                id,
                format!("fewer than {min} phrasings in the evaluation set"),
            )
        })
        .collect()
}
