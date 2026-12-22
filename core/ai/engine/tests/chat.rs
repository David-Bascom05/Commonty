//! The chat model on the CPU with a small pinned model: the binding's
//! promises (it answers, the same twice, bounded, refuses bad input). Answer
//! quality is measured with the real clean-up models in the benchmarks.
use commonty_ai_engine::{Error, Llama};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;

const URL: &str = "https://huggingface.co/bartowski/SmolLM2-135M-Instruct-GGUF/resolve/main/SmolLM2-135M-Instruct-Q8_0.gguf";
const SHA256: &str = "5a1395716f7913741cc51d98581b9b1228d80987a9f7d3664106742eb06bba83";

fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn model() -> PathBuf {
    // the Nix check hands the same pinned file in (a fixed-output fetch: its sandbox has no network)
    if let Ok(given) = std::env::var("COMMONTY_TEST_CHAT_MODEL") {
        let path = PathBuf::from(given);
        assert_eq!(sha_hex(&std::fs::read(&path).unwrap()), SHA256, "the given model is not the pinned file");
        return path;
    }
    let dir = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join("smollm2-135m-q8.gguf");
    if let Ok(b) = std::fs::read(&path) {
        if sha_hex(&b) == SHA256 {
            return path;
        }
        std::fs::remove_file(&path).unwrap();
    }
    let mut body = Vec::new();
    ureq::get(URL).call().expect("model download").into_body().into_reader().read_to_end(&mut body).unwrap();
    assert_eq!(sha_hex(&body), SHA256, "the downloaded model is not the pinned file");
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, &body).unwrap();
    std::fs::rename(&tmp, &path).unwrap();
    path
}

#[test]
fn answers_deterministically_and_within_bounds() {
    let mut m = Llama::open(&model(), 1024, 0, 4).unwrap();
    let a = m.chat("You answer briefly.", "Say hello.", 24).unwrap();
    let b = m.chat("You answer briefly.", "Say hello.", 24).unwrap();
    assert!(!a.trim().is_empty());
    assert_eq!(a, b, "greedy decoding with nothing kept between calls must repeat");
    // 24 tokens are never more than a few hundred bytes
    assert!(a.len() <= 24 * 16);
    let short = m.chat("", "Count from one to one hundred in words.", 3).unwrap();
    assert!(short.len() < 64, "{short:?}");
}

#[test]
fn bad_input_and_bad_models_are_refused() {
    assert_eq!(Llama::open(std::path::Path::new("/nonexistent.gguf"), 1024, 0, 2).err(), Some(Error::Model));
    let d = std::env::temp_dir().join(format!("ce-garbage-gguf-{}", std::process::id()));
    std::fs::write(&d, b"GGUF but not really a model").unwrap();
    assert_eq!(Llama::open(&d, 1024, 0, 2).err(), Some(Error::Model));
    std::fs::remove_file(&d).unwrap();

    let mut m = Llama::open(&model(), 512, 0, 4).unwrap();
    assert!(m.chat("", "", 8).is_err());
    assert!(m.chat("", "hi", 0).is_err());
    assert!(m.chat("", "hi", 512).is_err());
    assert!(m.chat("a\0b", "hi", 8).is_err());
    // a prompt longer than the context is refused, not truncated or crashed on
    assert_eq!(m.chat("", &"word ".repeat(2000), 8).err(), Some(Error::Engine));
}
