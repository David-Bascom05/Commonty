//! From passages to an answer's ingredients: what goes into the hand-off prompt, the sources the answer may
//! cite, the "Show me" routine, and the check that an answer cites only what was retrieved. The model that
//! writes the answer is W1's hand-off; nothing here calls one.

use crate::help::place_id;
use crate::passage::{Passage, SearchResult};

/// What an answer may point at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub chunk_id: String,
    pub label: String,
    pub version: String,
    /// The website's page and section.
    pub url: String,
    /// The Help place that opens it (`help.<page>`), for `go`.
    pub place: String,
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)] // one per question; boxing it would only cost the callers
pub enum Plan {
    /// Nothing in the docs covers it: say so; do not guess, and do not hand off to a model with no passages.
    NotFound,
    Answer {
        /// The passages as data blocks, in order; this is all the docs text the model sees.
        blocks: String,
        sources: Vec<Source>,
        /// The routine "Show me" starts, from the best passage's page, if it names one.
        show_me: Option<String>,
        /// A short fact found in one passage may be a `say` (monty.md): its text and source.
        quick: Option<(String, Source)>,
    },
}

/// `quick_max` is the longest passage, in bytes, that may be said as it stands (a fleet setting).
pub fn plan(res: &SearchResult, quick_max: usize) -> Plan {
    if res.passages.is_empty() {
        return Plan::NotFound;
    }
    let sources: Vec<Source> = res.passages.iter().map(source).collect();
    let blocks = res.passages.iter().map(Passage::data_block).collect::<Vec<_>>().join("\n");
    let show_me = res.passages.iter().find_map(|p| p.routine.clone());
    let quick = (res.passages.len() == 1 && res.passages[0].text.len() <= quick_max)
        .then(|| (res.passages[0].text.clone(), sources[0].clone()));
    Plan::Answer { blocks, sources, show_me, quick }
}

fn source(p: &Passage) -> Source {
    let c = p.citation();
    Source { chunk_id: p.chunk_id.clone(), label: c.label.clone(), version: c.version.clone(), url: c.url(), place: place_id(&p.page) }
}

/// An answer's cited chunk ids must all be among the sources; a model cannot make up a citation or a link.
/// Returns the sources in the order cited, or the first id that was not retrieved.
pub fn check_cited<'a>(sources: &'a [Source], cited: &[String]) -> Result<Vec<&'a Source>, String> {
    cited
        .iter()
        .map(|id| sources.iter().find(|s| &s.chunk_id == id).ok_or_else(|| id.clone()))
        .collect()
}

/// The fixed line when nothing matched (words are the app's, never the model's).
pub fn not_found_text() -> &'static str {
    "I could not find that in Commonty's help, and I would rather say so than guess."
}
