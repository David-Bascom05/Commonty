//! The chat model on the CPU with a small pinned model: the binding's
//! promises (it answers, the same twice, bounded, refuses bad input). Answer
//! quality is measured with the real clean-up models in the benchmarks.
use commonty_ai_engine::{Error, Llama};
mod common;
use common::chat_model as model;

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
