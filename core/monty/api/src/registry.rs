//! All the manifests together: the cross-app checks, and what is on offer in
//! one space.

use crate::limits::Limits;
use crate::manifest::*;
use crate::problem::{Code, Problem};
use crate::requests::RequestSet;
use crate::validate::{foreign_place_refs, validate_manifest};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct Registry {
    manifests: Vec<Manifest>,
}

/// What a space has: the services that are on in Settings, Apps. Places,
/// routines and actions whose `needs` is off are not in the list for the
/// message. Spaces (app.md) scope places and the index to the current space.
#[derive(Clone, Debug, Default)]
pub struct SpaceView {
    pub services_on: BTreeSet<String>,
}

impl SpaceView {
    pub fn new(on: &[&str]) -> SpaceView {
        SpaceView {
            services_on: on.iter().map(|s| s.to_string()).collect(),
        }
    }
    fn has(&self, needs: &Option<String>) -> bool {
        needs.as_ref().is_none_or(|n| self.services_on.contains(n))
    }
}

/// The lists for one message.
#[derive(Debug)]
pub struct Available<'a> {
    pub places: Vec<(&'a Manifest, &'a Place)>,
    pub routines: Vec<(&'a Manifest, &'a Routine)>,
    pub actions: Vec<(&'a Manifest, &'a Action)>,
}

impl Registry {
    /// Validates every manifest, then the whole: one manifest per app, and
    /// every other-app place a routine names exists.
    pub fn new(
        manifests: Vec<Manifest>,
        reqs: &RequestSet,
        lim: &Limits,
    ) -> Result<Registry, Vec<Problem>> {
        let mut out = vec![];
        let mut apps = BTreeSet::new();
        for m in &manifests {
            if !apps.insert(m.app.clone()) {
                out.push(Problem::new(
                    Code::Duplicate,
                    &m.app,
                    "two manifests for one app",
                ));
            }
            out.extend(validate_manifest(m, reqs, lim));
        }
        let r = Registry { manifests };
        for m in &r.manifests {
            for (at, id) in foreign_place_refs(m) {
                if r.place(&id).is_none() {
                    out.push(Problem::new(
                        Code::UnknownRef,
                        format!("{}:{at}", m.app),
                        format!("place '{id}' is not published"),
                    ));
                }
            }
        }
        if out.is_empty() {
            Ok(r)
        } else {
            Err(out)
        }
    }

    pub fn manifests(&self) -> &[Manifest] {
        &self.manifests
    }
    pub fn app(&self, app: &str) -> Option<&Manifest> {
        self.manifests.iter().find(|m| m.app == app)
    }
    fn owner(&self, id: &str) -> Option<&Manifest> {
        self.app(crate::ids::namespace(id))
    }
    pub fn place(&self, id: &str) -> Option<(&Manifest, &Place)> {
        self.owner(id).and_then(|m| m.place(id).map(|p| (m, p)))
    }
    pub fn action(&self, id: &str) -> Option<(&Manifest, &Action)> {
        self.owner(id).and_then(|m| m.action(id).map(|a| (m, a)))
    }
    pub fn routine(&self, id: &str) -> Option<(&Manifest, &Routine)> {
        self.owner(id).and_then(|m| m.routine(id).map(|r| (m, r)))
    }
    /// `(app, version)`: what the cached prefix is keyed on, with the space.
    pub fn versions(&self) -> Vec<(&str, u32)> {
        self.manifests
            .iter()
            .map(|m| (m.app.as_str(), m.version))
            .collect()
    }

    pub fn available(&self, space: &SpaceView) -> Available<'_> {
        let mut a = Available {
            places: vec![],
            routines: vec![],
            actions: vec![],
        };
        for m in &self.manifests {
            a.places.extend(
                m.places
                    .iter()
                    .filter(|p| space.has(&p.needs))
                    .map(|p| (m, p)),
            );
            a.routines.extend(
                m.routines
                    .iter()
                    .filter(|r| space.has(&r.needs_service))
                    .map(|r| (m, r)),
            );
            a.actions.extend(
                m.actions
                    .iter()
                    .filter(|x| space.has(&x.needs))
                    .map(|x| (m, x)),
            );
        }
        a
    }
}
