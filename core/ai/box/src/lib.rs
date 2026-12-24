//! A box's AI service (docs/design/ai.md, Box inference service): the
//! front that takes members' requests over the transport, checks and
//! rewrites each into a fixed shape, queues it by class, and runs it on the
//! box's one llama.cpp server process (commonty_ai::llama), signing what it
//! answered and keeping nothing.
//!
//! - `queue`: classes, fairness, abuse limits, the owner's cap, slot pinning
//! - `shape`: the fixed shape every request is rewritten into
//! - `front`: a token-checked request into the queue and out to a slot
//! - `serve`: the front over the transport, protocol `commonty/ai-box/1`

pub mod engine;
pub mod front;
pub mod owner;
pub mod probe;
pub mod queue;
pub mod serve;
pub mod shape;
