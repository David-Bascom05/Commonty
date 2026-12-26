//! The one adapter between the docs answering path and W1's core: W1's `Generate` job (the shared runtime's
//! job, or its scripted stand-in) becomes this crate's one-method `ask::Generate`.

use crate::ask;
use commonty_monty::backend::{Generate, GenerateError, GenerateRequest};

/// Runs hand-off tasks as free text (an empty grammar: the answer is prose with `[[id]]` markers, which
/// `answer::finish` then holds to the citation rules).
pub struct Handoff<'a> {
    pub job: &'a dyn Generate,
    /// A fleet setting: the longest answer, in tokens.
    pub max_tokens: usize,
    pub seed: u64,
}

impl ask::Generate for Handoff<'_> {
    fn run(&self, task: &str) -> Result<String, String> {
        let req = GenerateRequest { prompt: task.to_string(), start: 0, grammar: String::new(), open: "[p", max_tokens: self.max_tokens, seed: self.seed };
        match self.job.generate(&req, &mut |_| true) {
            Ok(g) => Ok(g.text),
            Err(GenerateError::Unavailable) => Err("no route could run the hand-off".into()),
            Err(GenerateError::Stopped) => Err("stopped".into()),
            Err(GenerateError::Failed(e)) => Err(e),
        }
    }
}
