//! The docs part of the evaluation set (monty.md, Evaluation). Each case is a question with the passages
//! that must be retrieved and, optionally, facts the retrieved text must contain (so an answer is
//! possible). A case with `none: true` is a question the docs do not cover: nothing may be returned.
//! CI runs this deterministically; the facts the *answer* contains are checked on the laptop's mid-size model.

use crate::index::DocsIndex;
use crate::vector::Embedder;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub id: String,
    pub question: String,
    /// Chunk ids (`page#anchor`) that must all be among the passages.
    #[serde(default)]
    pub retrieve: Vec<String>,
    /// Strings the retrieved passages together must contain.
    #[serde(default)]
    pub facts: Vec<String>,
    /// The docs have nothing on this; `docs.search` must return no passage.
    #[serde(default)]
    pub none: bool,
    /// Needs a real embedding model (a paraphrase with no shared words). CI, which has only the stand-in
    /// embedder, skips these; the laptop run scores them with the catalogue's model.
    #[serde(default)]
    pub semantic: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Gate {
    pub min_recall: f32,
    pub min_unknown: f32,
    pub min_facts: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CaseFile {
    #[serde(default, rename = "_note")]
    pub note: Option<String>,
    pub gate: Gate,
    pub cases: Vec<Case>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// Cases that expect passages, and how many got all of them.
    pub retrieval_cases: usize,
    pub retrieval_ok: usize,
    pub unknown_cases: usize,
    pub unknown_ok: usize,
    pub fact_cases: usize,
    pub fact_ok: usize,
    /// Passages whose citation does not point at a real page and section of the bundle.
    pub bad_citations: usize,
    pub failures: Vec<String>,
}

impl Report {
    pub fn recall(&self) -> f32 {
        ratio(self.retrieval_ok, self.retrieval_cases)
    }
    pub fn unknown(&self) -> f32 {
        ratio(self.unknown_ok, self.unknown_cases)
    }
    pub fn facts(&self) -> f32 {
        ratio(self.fact_ok, self.fact_cases)
    }
    /// The gate: every part at its minimum, and no bad citation at all.
    pub fn passes(&self, g: &Gate) -> bool {
        self.recall() >= g.min_recall && self.unknown() >= g.min_unknown && self.facts() >= g.min_facts && self.bad_citations == 0
    }
}

fn ratio(a: usize, b: usize) -> f32 {
    if b == 0 { 1.0 } else { a as f32 / b as f32 }
}

pub fn score(index: &DocsIndex, embedder: &dyn Embedder, cases: &[Case], with_semantic: bool) -> Report {
    let mut r = Report::default();
    let bundle = index.bundle();
    for c in cases.iter().filter(|c| with_semantic || !c.semantic) {
        let res = index.search(&c.question, embedder);
        for p in &res.passages {
            let cit = p.citation();
            let real = bundle.page(&cit.page).is_some()
                && !cit.version.is_empty()
                && (cit.anchor.is_empty() || bundle.chunks.iter().any(|k| k.page == cit.page && k.anchor == cit.anchor))
                && bundle.chunks.iter().any(|k| k.id == p.chunk_id);
            if !real {
                r.bad_citations += 1;
                r.failures.push(format!("{}: citation of {} is not in the bundle", c.id, p.chunk_id));
            }
        }
        if c.none {
            r.unknown_cases += 1;
            if res.passages.is_empty() {
                r.unknown_ok += 1;
            } else {
                let got: Vec<&str> = res.passages.iter().map(|p| p.chunk_id.as_str()).collect();
                r.failures.push(format!("{}: should know nothing, got {got:?}", c.id));
            }
            continue;
        }
        r.retrieval_cases += 1;
        let missing: Vec<&String> = c.retrieve.iter().filter(|w| !res.passages.iter().any(|p| &p.chunk_id == *w)).collect();
        if missing.is_empty() {
            r.retrieval_ok += 1;
        } else {
            let got: Vec<&str> = res.passages.iter().map(|p| p.chunk_id.as_str()).collect();
            r.failures.push(format!("{}: missing {missing:?}, got {got:?}", c.id));
        }
        if !c.facts.is_empty() {
            r.fact_cases += 1;
            let all = squash(&res.passages.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n"));
            let lost: Vec<&String> = c.facts.iter().filter(|f| !all.contains(&squash(f))).collect();
            if lost.is_empty() {
                r.fact_ok += 1;
            } else {
                r.failures.push(format!("{}: retrieved text lacks {lost:?}", c.id));
            }
        }
    }
    r
}

/// Lower-case with every run of whitespace one space, so a fact survives the docs' line wrapping.
fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}
