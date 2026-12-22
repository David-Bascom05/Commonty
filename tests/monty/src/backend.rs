//! A decision model, as the harness sees one: a prompt and a grammar in, text
//! and (when the engine gives them) the top log-probabilities out. The real
//! one is the runtime's `Generate` job (W1); here are the floor (floor.rs), a
//! scripted one for tests and recorded runs, and a llama.cpp server over
//! plain HTTP for the benchmark (bench crate).

use crate::case::Case;
use crate::prompt::Prompt;
use crate::registry::Registry;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct Request<'a> {
    pub case: &'a Case,
    pub registry: &'a Registry,
    pub prompt: &'a Prompt,
    pub grammar: &'a str,
    pub seed: u64,
}

/// the log-probabilities of the alternatives at one choosing token (`p`, `i`, `a`, `r`)
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize)]
pub struct Choice {
    pub token: String,
    pub top: Vec<(String, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub text: String,
    pub prompt_tokens: usize,
    pub output_tokens: usize,
    pub top: Vec<Choice>,
}

pub trait Decider {
    fn name(&self) -> String;
    fn decide(&self, r: &Request) -> Result<Reply, String>;
}

/// Recorded outputs, by case id: a run of a model saved as
/// `{"id": ..., "text": ...}` lines (the benchmark writes them), or an oracle.
pub struct Scripted {
    pub label: String,
    pub outputs: BTreeMap<String, String>,
    /// the log-probabilities the run saved, when it had them
    pub tops: BTreeMap<String, Vec<Choice>>,
    /// the codes in these outputs were made with the stable prefix (the table is part of the run)
    pub stable: bool,
}

#[derive(Deserialize)]
struct Line {
    id: String,
    text: String,
    #[serde(default)]
    top: Vec<Choice>,
    /// the run was made with `--stable-prefix`: its codes mean what that table says
    #[serde(default)]
    stable: bool,
}

impl Scripted {
    pub fn from_jsonl(label: &str, text: &str) -> Result<Scripted, String> {
        let mut outputs = BTreeMap::new();
        let mut tops = BTreeMap::new();
        let mut stable = false;
        for (n, l) in text.lines().enumerate() {
            if l.trim().is_empty() {
                continue;
            }
            let x: Line = serde_json::from_str(l).map_err(|e| format!("line {}: {e}", n + 1))?;
            stable |= x.stable;
            if !x.top.is_empty() {
                tops.insert(x.id.clone(), x.top);
            }
            outputs.insert(x.id, x.text);
        }
        Ok(Scripted { label: label.into(), outputs, tops, stable })
    }
}

impl Decider for Scripted {
    fn name(&self) -> String {
        format!("scripted:{}", self.label)
    }
    fn decide(&self, r: &Request) -> Result<Reply, String> {
        let text = self.outputs.get(&r.case.id).ok_or_else(|| format!("no recorded output for {}", r.case.id))?.clone();
        Ok(Reply {
            prompt_tokens: crate::prompt::approx_tokens(&r.prompt.dynamic),
            output_tokens: crate::prompt::approx_tokens(&text),
            text,
            top: self.tops.get(&r.case.id).cloned().unwrap_or_default(),
        })
    }
}

/// The right answer for every case, written as a model would (codes): the
/// ceiling, and the proof that every expectation can be written in its
/// message's grammar.
pub struct Oracle;

impl Decider for Oracle {
    fn name(&self) -> String {
        "oracle".into()
    }
    fn decide(&self, r: &Request) -> Result<Reply, String> {
        // an expectation that cannot be written (its item is not in the shortlist) is a
        // recall miss: the oracle then writes nothing valid, and the report shows it
        let text = r.prompt.table.encode(&r.case.expect).unwrap_or_else(|_| "{}".into());
        Ok(Reply {
            prompt_tokens: crate::prompt::approx_tokens(&r.prompt.dynamic),
            output_tokens: crate::prompt::approx_tokens(&text),
            text,
            top: vec![],
        })
    }
}
