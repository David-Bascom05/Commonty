//! Recognition on the CPU with the pinned small model. The model is fetched
//! once into the build directory and checked against its hash: a changed
//! file is refused, never used (docs/design/dictation.md, Models).
use commonty_ai_engine::{Error, SAMPLE_RATE, Whisper};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;

const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin";
const SHA256: &str = "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f";

fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn model() -> PathBuf {
    // the Nix check hands the same pinned file in (a fixed-output fetch: its sandbox has no network)
    if let Ok(given) = std::env::var("COMMONTY_TEST_WHISPER_MODEL") {
        let path = PathBuf::from(given);
        assert_eq!(sha_hex(&std::fs::read(&path).unwrap()), SHA256, "the given model is not the pinned file");
        return path;
    }
    let dir = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join("ggml-tiny.en.bin");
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

fn jfk() -> Vec<f32> {
    let wav = include_bytes!("data/jfk.wav");
    wav[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect()
}

fn words(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<Vec<_>>().iter().collect::<String>()
}

#[test]
fn recognises_a_known_sentence_with_ordered_timestamps() {
    let mut w = Whisper::open(&model(), false).unwrap();
    let pcm = jfk();
    let r = w.transcribe(&pcm, Some("en"), 4).unwrap();
    let text = words(&r.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" "));
    assert!(text.contains("ask not what your country can do for you"), "got: {text}");
    assert_eq!(r.language, "en");
    let secs = pcm.len() as u64 * 1000 / SAMPLE_RATE as u64;
    let mut last = 0;
    for s in &r.segments {
        assert!(s.start_ms >= last && s.end_ms >= s.start_ms && s.end_ms <= secs + 1000, "{s:?}");
        last = s.start_ms;
    }
}

#[test]
fn silence_has_no_words_and_bad_input_is_refused() {
    let mut w = Whisper::open(&model(), false).unwrap();
    let r = w.transcribe(&vec![0.0f32; SAMPLE_RATE * 2], Some("en"), 4).unwrap();
    let text = words(&r.segments.iter().map(|s| s.text.as_str()).collect::<String>());
    assert!(text.trim().len() < 12, "silence produced: {text}");
    assert_eq!(w.transcribe(&[], Some("en"), 4).err(), Some(Error::Audio));
    assert_eq!(w.transcribe(&[0.0; 100], Some("en\0x"), 4).err(), Some(Error::Language));
    assert_eq!(w.transcribe(&[0.0; 100], Some("../../x"), 4).err(), Some(Error::Language));
}
