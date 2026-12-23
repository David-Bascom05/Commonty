//! The device's index of the member's things (monty.md, The index): kept on
//! the device only, sealed at rest with the catalog, never synced, scoped to a
//! space, one switch per app, bodies never in it.
//!
//! The sealing itself is the app's catalog sealer, passed in as a [`Sealer`]:
//! this crate has no cryptography of its own. A test sealer shows the rule
//! that matters here: what reaches storage holds no title in the clear.

use crate::index::IndexItem;
use crate::limits::Limits;
use crate::manifest::Manifest;
use crate::problem::{Code, Problem};
use crate::validate::validate_items;
use std::collections::{BTreeMap, BTreeSet};

pub trait Sealer {
    fn seal(&self, plain: &[u8]) -> Vec<u8>;
    /// `None` for anything that is not this sealer's own, unaltered output.
    fn open(&self, sealed: &[u8]) -> Option<Vec<u8>>;
}

pub struct IndexStore {
    /// (app, space) -> items
    sets: BTreeMap<(String, String), Vec<IndexItem>>,
    off: BTreeSet<String>,
}

impl Default for IndexStore {
    fn default() -> Self {
        IndexStore::new()
    }
}

impl IndexStore {
    pub fn new() -> IndexStore {
        IndexStore {
            sets: BTreeMap::new(),
            off: BTreeSet::new(),
        }
    }

    /// The per-app switch, Settings, Monty, "Monty knows this app's items". An
    /// app that is switched off contributes nothing, and what it had is
    /// forgotten at once.
    pub fn set_enabled(&mut self, app: &str, on: bool) {
        if on {
            self.off.remove(app);
        } else {
            self.off.insert(app.to_string());
            self.sets.retain(|(a, _), _| a != app);
        }
    }

    /// The switch starts at the manifest's default (`IndexSpec::default_on`).
    pub fn enabled(&self, m: &Manifest) -> bool {
        m.index.offered()
            && (m.index.default_on || self.sets.keys().any(|(a, _)| a == &m.app))
            && !self.off.contains(&m.app)
    }

    /// Replace one app's items in one space with what its provider returned.
    /// The items are checked first: a bad item refuses the whole set, so the
    /// index never holds what the validators would refuse. Passwords has no
    /// index to offer, so nothing of it can get in.
    pub fn replace(
        &mut self,
        m: &Manifest,
        space: &str,
        items: Vec<IndexItem>,
        lim: &Limits,
    ) -> Result<(), Vec<Problem>> {
        if self.off.contains(&m.app) {
            return Ok(());
        }
        let problems = validate_items(m, &items, lim);
        if !problems.is_empty() {
            return Err(problems);
        }
        self.sets.insert((m.app.clone(), space.to_string()), items);
        Ok(())
    }

    /// Everything the member has in one space, from the apps that are on.
    pub fn items<'a>(&'a self, space: &'a str) -> impl Iterator<Item = &'a IndexItem> {
        self.sets
            .iter()
            .filter(move |((_, s), _)| s == space)
            .flat_map(|(_, v)| v.iter())
    }

    pub fn len(&self) -> usize {
        self.sets.values().map(|v| v.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn to_sealed(&self, sealer: &dyn Sealer) -> Vec<u8> {
        let rows: Vec<(&str, &str, &Vec<IndexItem>)> = self
            .sets
            .iter()
            .map(|((a, s), v)| (a.as_str(), s.as_str(), v))
            .collect();
        let json = serde_json::json!({ "off": self.off, "sets": rows });
        sealer.seal(json.to_string().as_bytes())
    }

    pub fn from_sealed(sealed: &[u8], sealer: &dyn Sealer) -> Result<IndexStore, Problem> {
        let bad = |m: &str| Problem::new(Code::BadItem, "index", m);
        let plain = sealer
            .open(sealed)
            .ok_or_else(|| bad("the index could not be opened"))?;
        #[derive(serde::Deserialize)]
        struct Disk {
            off: BTreeSet<String>,
            sets: Vec<(String, String, Vec<IndexItem>)>,
        }
        let d: Disk =
            serde_json::from_slice(&plain).map_err(|_| bad("the index is not readable"))?;
        let mut s = IndexStore {
            sets: BTreeMap::new(),
            off: d.off,
        };
        for (a, sp, v) in d.sets {
            s.sets.insert((a, sp), v);
        }
        Ok(s)
    }
}
