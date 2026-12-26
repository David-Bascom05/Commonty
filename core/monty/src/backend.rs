//! The `Generate` job as the decision needs it.
//!
//! STAND-IN: dictation.md's shared runtime (`core/ai/runtime`, PR 366) owns
//! `Generate`; W1 adds a `grammar` and per-choice probabilities to it. Until
//! that lands the job is this trait, with the same fields, and a scripted
//! backend. The runtime's job will implement the trait.

use std::cell::RefCell;

#[derive(Clone, Debug, PartialEq)]
pub struct GenerateRequest {
    pub prompt: String,
    /// bytes of the prompt that are the same in every message of a sitting:
    /// what the model read of them is kept. Nothing of the member is in them
    pub start: usize,
    /// GBNF text; the model can only write what it allows
    pub grammar: String,
    /// what a choice begins with, where the text begins with one
    pub open: &'static str,
    pub max_tokens: usize,
    /// greedy, fixed seed in CI
    pub seed: u64,
}

/// For one choosing field (`p`, `i`, `a`, `r`) of the output: every code the
/// grammar allowed there, with the probability the model gave it at that
/// point (the engine folds the tokens of a code into one number).
#[derive(Clone, Debug, PartialEq)]
pub struct ChoicePoint {
    pub field: String,
    pub options: Vec<(String, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Generation {
    pub text: String,
    pub choices: Vec<ChoicePoint>,
    pub prompt_tokens: usize,
    pub output_tokens: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenerateError {
    /// no route could run it
    Unavailable,
    /// the member said stop
    Stopped,
    Failed(String),
}

pub trait Generate {
    /// `said` is told each piece as it is written and answers whether to go
    /// on; asked with an empty piece while the prompt is still being read
    fn generate(&self, req: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError>;
}

/// Answers from a script, in order, and keeps what it was asked.
pub struct Scripted {
    answers: RefCell<Vec<Result<Generation, GenerateError>>>,
    pub seen: RefCell<Vec<GenerateRequest>>,
}

impl Scripted {
    pub fn new(mut answers: Vec<Result<Generation, GenerateError>>) -> Self {
        answers.reverse();
        Scripted { answers: RefCell::new(answers), seen: RefCell::new(vec![]) }
    }
    /// One answer: the text, with no choice points.
    pub fn text(t: &str) -> Self {
        Self::new(vec![Ok(Generation {
            text: t.to_string(),
            choices: vec![],
            prompt_tokens: 0,
            output_tokens: 0,
        })])
    }
}

impl Generate for Scripted {
    fn generate(&self, req: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
        self.seen.borrow_mut().push(req.clone());
        let answer = self.answers.borrow_mut().pop().unwrap_or(Err(GenerateError::Unavailable));
        if let Ok(g) = &answer {
            for c in g.text.chars() {
                if !said(c.encode_utf8(&mut [0; 4])) {
                    return Err(GenerateError::Stopped);
                }
            }
        }
        answer
    }
}

/// A request as a box is asked it (core/ai/box, ask.rs): the start as the
/// chat's first message, the rest as the member's
pub fn ask(r: &GenerateRequest) -> serde_json::Value {
    let (start, rest) = r.prompt.split_at(r.start);
    let mut messages = vec![serde_json::json!({ "role": "user", "text": rest.trim_start() })];
    if !start.is_empty() {
        messages.insert(0, serde_json::json!({ "role": "system", "text": start.trim_end() }));
    }
    let shape = (!r.grammar.is_empty()).then(|| serde_json::json!({ "grammar": r.grammar, "choice": r.open }));
    serde_json::json!({ "do": "answer", "messages": messages, "most": r.max_tokens, "start": !start.is_empty(), "shape": shape })
}

/// The choice a model tells of, with the codes whole again: `open` is what it began with
pub fn choice(open: &str, options: impl IntoIterator<Item = (String, f64)>) -> ChoicePoint {
    let head = open.trim_start_matches('[');
    ChoicePoint { field: "p".into(), options: options.into_iter().map(|(c, p)| (format!("{head}{c}"), p)).collect() }
}
