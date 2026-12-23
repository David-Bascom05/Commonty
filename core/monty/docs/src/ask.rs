//! The whole docs answering path, from a question to what the panel shows: search, then (if something was
//! found) a hand-off to the mid-size model through the `Generate` trait, then the rules on what comes back.
//! W1's hand-off implements `Generate`; a scripted one stands in for tests. Nothing here knows a model.

use crate::answer::{finish, hand_task, not_found_text, plan, Plan, Source};
use crate::index::DocsIndex;
use crate::vector::Embedder;

/// Runs one hand-off task on the mid-size model (a route monty.md allows) and returns its text.
pub trait Generate {
    fn run(&self, task: &str) -> Result<String, String>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Nothing in the docs, or the model could not answer with citations: the app's own fixed words.
    DontKnow(&'static str),
    /// A short fact said as it stands, with its source (no model was run).
    Said { text: String, source: Source },
    Answer { text: String, cited: Vec<Source>, show_me: Option<String> },
    /// The route failed; the reason is for the log, the panel shows its usual "couldn't reach a model".
    Failed(String),
}

/// A question is trimmed and capped (`max_question` bytes, a fleet setting); one with control characters
/// other than whitespace is refused rather than searched.
pub fn clean_question(q: &str, max_question: usize) -> Option<String> {
    let q = q.trim();
    if q.is_empty() || q.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return None;
    }
    let mut end = q.len().min(max_question);
    while !q.is_char_boundary(end) {
        end -= 1;
    }
    Some(q[..end].to_string())
}

/// `quick_max`: longest passage said as it stands. `tries`: how many times the model may be asked when its
/// answer breaks the citation rules (at least 1).
pub fn answer(
    index: &DocsIndex,
    embedder: &dyn Embedder,
    model: &dyn Generate,
    question: &str,
    max_question: usize,
    quick_max: usize,
    tries: usize,
) -> Outcome {
    let Some(q) = clean_question(question, max_question) else {
        return Outcome::DontKnow(not_found_text());
    };
    match plan(&index.search(&q, embedder), quick_max) {
        Plan::NotFound => Outcome::DontKnow(not_found_text()),
        Plan::Answer { quick: Some((text, source)), .. } => Outcome::Said { text, source },
        Plan::Answer { blocks, sources, show_me, quick: None } => {
            let task = hand_task(&q, &blocks);
            for _ in 0..tries.max(1) {
                let text = match model.run(&task) {
                    Ok(t) => t,
                    Err(e) => return Outcome::Failed(e),
                };
                if let Ok(f) = finish(&sources, &text) {
                    return Outcome::Answer { text: f.text, cited: f.cited, show_me };
                }
            }
            // It would not cite, or cited what it was not given: say nothing it cannot stand behind.
            Outcome::DontKnow(not_found_text())
        }
    }
}
