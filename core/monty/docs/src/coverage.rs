//! The docs coverage check (monty.md, W4 PR 3): every routine has a help page that says it covers it, every
//! place the caller says must be documented (Settings pages) has one, and no page claims to cover or start
//! something no app publishes, so a page that has gone stale against the code is a failing check where the
//! code can say so.

use crate::bundle::Bundle;
use commonty_monty_api::Manifest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gap {
    /// A published routine or required place no page covers.
    Undocumented { id: String },
    /// A page covers, or starts, an id no manifest publishes.
    Stale { page: String, id: String },
}

impl std::fmt::Display for Gap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Gap::Undocumented { id } => write!(f, "{id} has no help page that covers it"),
            Gap::Stale { page, id } => write!(f, "help page {page} covers {id}, which no app publishes"),
        }
    }
}

/// `manifests` is the whole registry (a partial one makes real pages look stale). `required_place_prefixes`
/// names the places that must be documented, such as `["settings."]`; routines always must be.
pub fn check(bundle: &Bundle, manifests: &[Manifest], required_place_prefixes: &[&str]) -> Vec<Gap> {
    let routines: Vec<&str> = manifests.iter().flat_map(|m| m.routines.iter().map(|r| r.id.as_str())).collect();
    let places: Vec<&str> = manifests.iter().flat_map(|m| m.places.iter().map(|p| p.id.as_str())).collect();
    let covered = |id: &str| bundle.pages.iter().any(|p| p.covers.iter().any(|c| c == id));
    let mut gaps = Vec::new();
    for r in &routines {
        if !covered(r) {
            gaps.push(Gap::Undocumented { id: r.to_string() });
        }
    }
    for p in &places {
        if required_place_prefixes.iter().any(|x| p.starts_with(x)) && !covered(p) {
            gaps.push(Gap::Undocumented { id: p.to_string() });
        }
    }
    for page in &bundle.pages {
        let named = page.covers.iter().chain(page.routine.iter());
        for id in named {
            // The Help app's own places are made from the bundle, so they are always there.
            if !routines.contains(&id.as_str()) && !places.contains(&id.as_str()) {
                gaps.push(Gap::Stale { page: page.id.clone(), id: id.clone() });
            }
        }
    }
    gaps.sort_by_key(|g| g.to_string());
    gaps.dedup();
    gaps
}
