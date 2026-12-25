//! The chat models a device may run: those David approved (dictation.md,
//! David's approvals), each file pinned to a commit and a SHA-256, until the
//! signed model list names them. The store checks every byte.
use commonty_ai_runtime::list::ModelFile;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    pub licence: &'static str,
    pub file: ModelFile,
    /// quality among these, higher is better (the router's `rank`)
    pub rank: u32,
    /// the makers' own values for answers without thinking
    pub temperature: f32,
    pub top_p: f32,
    /// what it takes on a GPU with its context, and in RAM without one
    pub gpu_memory: u64,
    pub ram: u64,
}

const GIB: u64 = 1 << 30;

/// Tests answer with a small model instead (feature `testing`, on for tests only)
#[cfg(feature = "testing")]
pub static INSTEAD: std::sync::OnceLock<Vec<Model>> = std::sync::OnceLock::new();

/// The better one first
pub fn all() -> Vec<Model> {
    #[cfg(feature = "testing")]
    if let Some(m) = INSTEAD.get() {
        return m.clone();
    }
    let file = |url: &str, sha256: &str, size| ModelFile { quant: "Q4_K_M".into(), url: url.into(), sha256: sha256.into(), size, projector: None };
    vec![
        Model {
            id: "qwen3.5-4b",
            name: "Qwen3.5 4B",
            licence: "Apache-2.0",
            file: file(
                "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf",
                "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
                2_740_937_888,
            ),
            rank: 60, temperature: 0.7, top_p: 0.8,
            gpu_memory: 5 * GIB,
            ram: 6 * GIB,
        },
        Model {
            id: "qwen3.5-2b",
            name: "Qwen3.5 2B",
            licence: "Apache-2.0",
            // Dictation's clean-up model, the very file
            file: file(
                "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf",
                "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
                1_280_835_840,
            ),
            rank: 40, temperature: 0.7, top_p: 0.8,
            gpu_memory: 3 * GIB,
            ram: 3 * GIB,
        },
    ]
}

pub fn by_id(id: &str) -> Option<Model> {
    all().into_iter().find(|m| m.id == id)
}

/// What a model can stand on here
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    /// the largest GPU the engine can use, and its memory in bytes
    pub gpu: Option<(String, u64)>,
    pub ram: u64,
}

/// The model offered here: the best one that fits a GPU whole; with no GPU
/// that holds one, the smallest, which a processor answers with at reading
/// speed. None: this device has not the memory for any
pub fn suits(hw: &Hardware) -> Option<Model> {
    let gpu = hw.gpu.as_ref().map_or(0, |g| g.1);
    let all = all();
    all.iter().find(|m| m.gpu_memory <= gpu).or_else(|| all.last().filter(|m| m.ram * 2 <= hw.ram)).cloned()
}

/// The computer's memory in bytes; 0 where it cannot be told
pub fn ram() -> u64 {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) * 1024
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_is_pinned_and_its_licence_is_one_we_pass_on() {
        for m in all() {
            assert_eq!(m.file.sha256.len(), 64);
            let commit = m.file.url.strip_prefix("https://huggingface.co/").unwrap().split("/resolve/").nth(1).unwrap().split('/').next().unwrap();
            assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()), "{}", m.file.url);
            assert!(["Apache-2.0", "MIT"].contains(&m.licence));
            assert_eq!(by_id(m.id), Some(m));
        }
    }

    #[test]
    fn a_laptop_with_an_8_gb_card_gets_the_better_model_and_one_without_a_card_the_small_one() {
        let hw = |gpu: Option<u64>, ram: u64| Hardware { gpu: gpu.map(|g| ("a card".into(), g)), ram: ram * GIB };
        // cards say a little less than is on the box
        let id = |hw| suits(&hw).map(|m| m.id);
        assert_eq!(id(hw(Some(7_900_000_000), 16)), Some("qwen3.5-4b"));
        assert_eq!(id(hw(Some(4 * GIB), 16)), Some("qwen3.5-2b"));
        assert_eq!(id(hw(None, 16)), Some("qwen3.5-2b"));
        assert_eq!(id(hw(None, 7)), Some("qwen3.5-2b"));
        assert_eq!(id(hw(None, 4)), None);
    }
}
