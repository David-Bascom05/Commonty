//! Models on this device (docs/design/ai.md, Models): which of the approved
//! ones suits it (`models`), and the engine that answers with it, in a
//! process of its own (`worker`). Dictation's clean-up uses the same files by
//! the same hashes. Nothing here knows of chats or accounts.
/// A file of a network may have so many bytes
pub use commonty_ai_engine::onnx::MOST_BYTES as MOST_MODEL;
pub mod models;
pub mod worker;
#[cfg(target_os = "linux")]
mod shut;
