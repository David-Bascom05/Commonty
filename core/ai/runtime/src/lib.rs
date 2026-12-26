//! The shared local-model runtime (docs/design/dictation.md, Shared runtime;
//! docs/design/ai.md, How it fits together). Nothing here knows about chat
//! or speech: Dictation (`core/voice`) and Commonty AI build on the same
//! pieces, and each adds its own above (AI: fitting, the llama.cpp server,
//! attestation, the endpoint; Dictation: the linked ggml engine).
//!
//! - `list`: the model list, signed with a release key and logged like
//!   releases, taken only when it extends what was taken before
//! - `store`: model files, hashed as they arrive, read only once checked
//! - `fetch`: where a file's bytes come from (never trusted: the store checks)
//! - `backend`: what a loaded model looks like to everything above it
//! - `sched`: one queue per device or box, by class, and the resident set

pub mod asr_lang;
pub mod backend;
pub mod fetch;
pub mod list;
pub mod sched;
pub mod store;

/// SHA-256 of bytes, as lowercase hex
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

pub(crate) fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
