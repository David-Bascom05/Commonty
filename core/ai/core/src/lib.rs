//! Commonty AI (docs/design/ai.md): what AI adds on the shared runtime
//! (`commonty-ai-runtime`).
//!
//! - `fit`: the best model and quantisation that fits the hardware
//! - `llama`: the pinned llama.cpp server as a box's backend, its fixed flags
//! - `attest`: a box's evidence checked before a prompt goes to it
//! - `oai`: the OpenAI chat shape both ways
//! - `route`: where a job runs, the member's settings, per-service routes
//! - `provenance`: every answer's record, signed by boxes and helpers
//! - `provider`: the provider table and both request shapes
//! - `chat`: history records and branches
//! - `context`: the member's data, searched on the device
//! - `openai`: the device's OpenAI-compatible endpoint and app keys
//! - `rules`: allow, ask and deny
//! - `allowance`: units, earning, the base share
//! - `engine`: one answer, end to end

pub mod allowance;
pub mod attest;
pub mod chat;
pub mod connectors;
pub mod context;
pub mod dispatch;
pub mod engine;
pub mod fit;
pub mod keep;
pub mod llama;
pub mod oai;
pub mod openai;
pub mod provenance;
pub mod provider;
pub mod route;
pub mod rules;
pub mod sdk;
pub mod search;
pub mod wallet;

pub use commonty_ai_runtime as runtime;
