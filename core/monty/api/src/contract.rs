//! The test kit each app runs as its own contract test.

use crate::manifest::Manifest;
use crate::validate::{validate, Problem};
use std::collections::HashMap;

/// Phrasings per published id in the evaluation set (docs/design/monty.md,
/// Evaluation): every place, routine and action has at least `min`.
pub fn check_phrasings(m: &Manifest, counts: &HashMap<String, usize>, min: usize) -> Vec<Problem> {
    let ids = m
        .places
        .iter()
        .map(|x| x.id.as_str())
        .chain(m.routines.iter().map(|x| x.id.as_str()))
        .chain(m.actions.iter().map(|x| x.id.as_str()));
    ids.filter(|id| counts.get(*id).copied().unwrap_or(0) < min)
        .map(|id| {
            Problem(format!(
                "{id} has fewer than {min} phrasings in the evaluation set"
            ))
        })
        .collect()
}

/// An app's contract test: the manifest is valid and its phrasings are there.
/// Panics with every problem listed, so the app's test output says all of it.
pub fn check(m: &Manifest, phrasings: &HashMap<String, usize>, min: usize) {
    let mut all = validate(m);
    all.extend(check_phrasings(m, phrasings, min));
    if !all.is_empty() {
        let list: Vec<String> = all.iter().map(|p| format!("  - {p}")).collect();
        panic!(
            "manifest for {:?} is not valid:\n{}",
            m.app,
            list.join("\n")
        );
    }
}
