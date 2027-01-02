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
//! - `bring`: several files of one job, until somebody says stop
//! - `backend`: what a loaded model looks like to everything above it
//! - `sched`: one queue per device or box, by class, and the resident set

pub mod asr_lang;
pub mod backend;
pub mod bring;
pub mod fetch;
pub mod list;
pub mod sched;
pub mod store;

/// SHA-256 of bytes, as lowercase hex
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

/// The same of a file, read through
pub fn sha256_of(from: &mut dyn std::io::Read) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    std::io::copy(from, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

pub(crate) fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The processor's cores, not its threads: a model is slower on two threads
/// of one core than on one
pub fn cores() -> u32 {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let text = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let mut seen = std::collections::BTreeSet::new();
    let mut package = "";
    for l in text.lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        match k.trim() {
            "physical id" => package = v,
            "core id" => drop(seen.insert((package, v))),
            _ => {}
        }
    }
    if seen.is_empty() { threads as u32 } else { seen.len().min(threads) as u32 }
}
