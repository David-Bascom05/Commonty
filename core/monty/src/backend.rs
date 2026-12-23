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
    /// GBNF text; the model can only write what it allows
    pub grammar: String,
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
    Failed(String),
}

pub trait Generate {
    fn generate(&self, req: &GenerateRequest) -> Result<Generation, GenerateError>;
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
    fn generate(&self, req: &GenerateRequest) -> Result<Generation, GenerateError> {
        self.seen.borrow_mut().push(req.clone());
        self.answers.borrow_mut().pop().unwrap_or(Err(GenerateError::Unavailable))
    }
}
