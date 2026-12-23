//! The phrasings each place, routine and action ships with (monty.md,
//! Evaluation: at least five each). W3's evaluation set takes them in its
//! own format; until then this is the list and its check.
use commonty_monty_api::Manifest;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrasing {
    pub target: &'static str,
    pub text: &'static str,
}

pub fn p(target: &'static str, text: &'static str) -> Phrasing {
    Phrasing { target, text }
}

/// Every place, routine and action has at least five phrasings, and every
/// phrasing names something the manifest publishes
pub fn check(m: &Manifest, set: &[Phrasing]) -> Vec<String> {
    let mut bad = Vec::new();
    let ids: Vec<&str> = m.places.iter().map(|p| p.id.as_str())
        .chain(m.routines.iter().map(|r| r.id.as_str()))
        .chain(m.actions.iter().map(|a| a.id.as_str()))
        .collect();
    for i in &ids {
        let n = set.iter().filter(|p| p.target == *i).count();
        if n < 5 {
            bad.push(format!("{i} has {n} phrasings, needs 5"));
        }
    }
    for p in set {
        if !ids.contains(&p.target) {
            bad.push(format!("phrasing {:?} names unpublished {}", p.text, p.target));
        }
    }
    bad
}

pub fn all() -> Vec<(Manifest, Vec<Phrasing>)> {
    vec![
        (crate::files::manifest(), crate::files::phrasings()),
        (crate::photos::manifest(), crate::photos::phrasings()),
        (crate::movies::manifest(), crate::movies::phrasings()),
    ]
}
