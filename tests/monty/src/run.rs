//! Loading the set and running a decider over it.

use crate::backend::Decider;
use crate::case::{load_cases, Case};
use crate::gate::{Limits, Line};
use crate::registry::Registry;
use crate::score::{run_case, Outcome, Report};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `tests/monty` of this checkout: the crate's own folder
pub fn default_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub struct Suite {
    pub cases: Vec<Case>,
    pub registries: BTreeMap<String, Registry>,
    pub limits: Limits,
    pub line: Option<Line>,
}

pub fn load(root: &Path) -> Result<Suite, String> {
    let cases = load_cases(&root.join("eval"))?;
    let mut registries = BTreeMap::new();
    for c in &cases {
        if !registries.contains_key(&c.registry) {
            registries.insert(c.registry.clone(), Registry::load(&root.join("fixtures"), &c.registry)?);
        }
    }
    let rd = |f: &str| std::fs::read_to_string(root.join("eval").join(f)).map_err(|e| format!("{f}: {e}"));
    let limits: Limits = serde_json::from_str(&rd("limits.json")?).map_err(|e| format!("limits.json: {e}"))?;
    let line = match rd("line.json") {
        Ok(t) => Some(serde_json::from_str(&t).map_err(|e| format!("line.json: {e}"))?),
        Err(_) => None,
    };
    Ok(Suite { cases, registries, limits, line })
}

pub fn run(suite: &Suite, decider: &dyn Decider, seed: u64) -> Result<Vec<Outcome>, String> {
    suite.cases.iter().map(|c| run_case(&suite.registries[&c.registry], c, decider, seed)).collect()
}

pub fn report(outcomes: &[Outcome]) -> Report {
    Report::from(outcomes)
}
