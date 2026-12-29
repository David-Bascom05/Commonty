//! Commonty AI (docs/design/ai.md): what AI adds on the shared runtime
//! (`commonty-ai-runtime`).
//!
//! - `attest`: a box's evidence checked before a prompt goes to it
//! - `oai`: the OpenAI chat shape both ways
//! - `route`: where a job runs, the member's settings, per-service routes
//! - `provenance`: every answer's record, signed by boxes and helpers
//! - `provider`: the provider table and both request shapes
//! - `chat`: history records and branches
//! - `memory`: what the person asked to have remembered
//! - `project`: chats with the same instructions and files
//! - `context`: the member's data, searched on the device
//! - `openai`: the device's OpenAI-compatible endpoint and app keys
//! - `engine`: one answer, end to end

pub mod attest;
pub mod chat;
pub mod chatgpt;
pub mod context;
pub mod engine;
pub mod files;
pub mod keep;
pub mod memory;
pub mod oai;
pub mod openai;
pub mod project;
pub mod provenance;
pub mod provider;
pub mod route;
pub mod search;
pub mod share;
pub mod wardrobe;

pub use commonty_ai_runtime as runtime;
