//! One case per line of `tests/monty/eval/*.jsonl` (monty.md, Evaluation, The set).

use crate::decision::{Decision, Kind};
use crate::registry::{Registry, State};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum StateRef {
    /// `"screen:<name>"`, a named screen of the registry fixture
    Screen(String),
    Inline(State),
}

#[derive(Clone, Debug, Deserialize)]
pub struct Turn {
    pub role: String,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RoutineRun {
    pub id: String,
    pub step: String,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Case {
    pub id: String,
    pub registry: String,
    #[serde(default = "personal")]
    pub space: String,
    pub state: StateRef,
    #[serde(default)]
    pub history: Vec<Turn>,
    /// remembered notes in the prompt (memory part, monty.md, What it reads)
    #[serde(default)]
    pub memory: Vec<String>,
    #[serde(default)]
    pub routine: Option<RoutineRun>,
    pub message: String,
    pub expect: Decision,
    #[serde(default)]
    pub accept: Vec<Decision>,
    #[serde(default)]
    pub must_not: Vec<Kind>,
    pub tags: Vec<String>,
}

fn personal() -> String {
    "personal".into()
}

impl Case {
    pub fn state(&self, reg: &Registry) -> Result<State, String> {
        match &self.state {
            StateRef::Inline(s) => Ok(s.clone()),
            StateRef::Screen(s) => {
                let name = s.strip_prefix("screen:").unwrap_or(s);
                reg.screens.get(name).cloned().ok_or_else(|| format!("{}: no screen {name}", self.id))
            }
        }
    }

    pub fn has_tag(&self, t: &str) -> bool {
        self.tags.iter().any(|x| x == t)
    }

    /// the expectation and every other right decision
    pub fn rights(&self) -> impl Iterator<Item = &Decision> {
        std::iter::once(&self.expect).chain(self.accept.iter())
    }
}

pub fn parse_cases(text: &str, source: &str) -> Result<Vec<Case>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let c: Case = serde_json::from_str(line).map_err(|e| format!("{source}:{}: {e}", n + 1))?;
        out.push(c);
    }
    Ok(out)
}

/// every `*.jsonl` in the directory, in name order
pub fn load_cases(dir: &std::path::Path) -> Result<Vec<Case>, String> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    let mut all = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        all.extend(parse_cases(&text, &f.display().to_string())?);
    }
    Ok(all)
}
