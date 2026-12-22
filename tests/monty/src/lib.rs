//! Monty's decision-model evaluation (docs/design/monty.md, Evaluation and
//! Model choice and benchmark plan). W3's crate: the case format, the scorer,
//! the gate, and the stand-ins (registry, prompt, grammar, shortlist) that W2
//! and W1 replace behind the same shapes.

pub mod api_bridge;
pub mod backend;
pub mod case;
pub mod codes;
pub mod decision;
pub mod entry;
pub mod floor;
pub mod gen;
pub mod gate;
pub mod grammar;
pub mod margin;
pub mod prompt;
pub mod registry;
pub mod run;
pub mod score;
pub mod shortlist;
