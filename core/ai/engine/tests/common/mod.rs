//! Shared by the engine's tests: the pinned test models, fetched once into the
//! build directory and checked against their hashes (a changed file is
//! refused, never used), or handed in by the Nix check, whose sandbox has no
//! network.
#![allow(dead_code)]
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;

pub const WHISPER_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin";
pub const WHISPER_SHA: &str = "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f";
pub const CHAT_URL: &str = "https://huggingface.co/bartowski/SmolLM2-135M-Instruct-GGUF/resolve/main/SmolLM2-135M-Instruct-Q8_0.gguf";
pub const CHAT_SHA: &str = "5a1395716f7913741cc51d98581b9b1228d80987a9f7d3664106742eb06bba83";

pub fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn pinned(env: &str, file: &str, url: &str, sha: &str) -> PathBuf {
    if let Ok(given) = std::env::var(env) {
        let path = PathBuf::from(given);
        assert_eq!(sha_hex(&std::fs::read(&path).unwrap()), sha, "the given model is not the pinned file");
        return path;
    }
    // one test fetches it, the others wait: two writing the same file took it from under each other
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join(file);
    if let Ok(b) = std::fs::read(&path) {
        if sha_hex(&b) == sha {
            return path;
        }
        std::fs::remove_file(&path).unwrap();
    }
    let mut body = Vec::new();
    ureq::get(url).call().expect("model download").into_body().into_reader().read_to_end(&mut body).unwrap();
    assert_eq!(sha_hex(&body), sha, "the downloaded model is not the pinned file");
    let tmp = path.with_extension(format!("part-{}", std::process::id()));
    std::fs::write(&tmp, &body).unwrap();
    std::fs::rename(&tmp, &path).unwrap();
    path
}

pub const VAD_URL: &str = "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin";
pub const VAD_SHA: &str = "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf";

pub fn vad_model() -> PathBuf {
    pinned("COMMONTY_TEST_VAD_MODEL", "ggml-silero-v5.1.2.bin", VAD_URL, VAD_SHA)
}

pub fn sam_model() -> PathBuf {
    use commonty_ai_engine::sam;
    pinned("COMMONTY_TEST_SAM_MODEL", "sam2.1_hiera_tiny.pt", sam::SIZES[0].url, sam::SIZES[0].sha256)
}
/// the size above it
pub fn sam_base_model() -> PathBuf {
    use commonty_ai_engine::sam;
    pinned("COMMONTY_TEST_SAM_BASE_MODEL", "sam2.1_hiera_base_plus.pt", sam::SIZES[1].url, sam::SIZES[1].sha256)
}

pub fn owl_model() -> PathBuf {
    use commonty_ai_engine::owl;
    pinned("COMMONTY_TEST_OWL_MODEL", "owlv2-base-patch16-ensemble.safetensors", owl::URL, owl::SHA256)
}

pub fn owl_pieces() -> PathBuf {
    use commonty_ai_engine::owl;
    pinned("COMMONTY_TEST_OWL_PIECES", "owlv2-merges.txt", owl::PIECES_URL, owl::PIECES_SHA256)
}

pub fn whisper_model() -> PathBuf {
    pinned("COMMONTY_TEST_WHISPER_MODEL", "ggml-tiny.en.bin", WHISPER_URL, WHISPER_SHA)
}

/// One model answers at a time: each uses every core, and several at once only wait for each other.
pub fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn chat_model() -> PathBuf {
    pinned("COMMONTY_TEST_CHAT_MODEL", "smollm2-135m-q8.gguf", CHAT_URL, CHAT_SHA)
}

/// This test program again, running its test `the_engine` alone: with what the test harness prints sent to the
/// errors, and the engine's answers, which that test writes to descriptor 3, read where the app reads them
pub fn as_engine() -> std::process::Command {
    let mut c = std::process::Command::new("sh");
    c.args(["-c", "exec \"$0\" \"$@\" 3>&1 1>&2"]).arg(std::env::current_exe().unwrap());
    c.args(["--exact", "the_engine", "--nocapture"]).env(ENGINE, "1");
    c
}
const ENGINE: &str = "COMMONTY_TEST_ENGINE";

/// What `the_engine` writes to, None in an ordinary run of the tests
pub fn engine_out() -> Option<std::fs::File> {
    std::env::var_os(ENGINE)?;
    Some(std::fs::OpenOptions::new().write(true).open("/dev/fd/3").unwrap())
}

/// the public-domain sample: 16 kHz mono, 11 s
pub fn jfk() -> Vec<f32> {
    let wav = include_bytes!("../data/jfk.wav");
    wav[44..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect()
}

pub fn words(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect()
}

/// Qwen3-ASR-0.6B at one pinned commit of ggml-org's conversion: the model and its audio part (what llama.cpp's `mtmd` reads).
pub const ASR_COMMIT: &str = "b98bf4381df3b400b929dcaff0dc83b6dafe221b";
pub const ASR_SHA: &str = "05c9e10cecb37f6fc0cac0e786195dba82f12c15021f0b8a09473dbf3b6f090d";
pub const ASR_PROJECTOR_SHA: &str = "3b5e371a03e7d14bc1b5a66f38ff3c5eec3a99b3f96deb72b3814da9adafb16d";

pub fn asr_model() -> PathBuf {
    let url = format!("https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/{ASR_COMMIT}/Qwen3-ASR-0.6B-Q8_0.gguf");
    pinned("COMMONTY_TEST_ASR_MODEL", "Qwen3-ASR-0.6B-Q8_0.gguf", &url, ASR_SHA)
}

pub fn asr_projector() -> PathBuf {
    let url = format!("https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/{ASR_COMMIT}/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf");
    pinned("COMMONTY_TEST_ASR_PROJECTOR", "mmproj-Qwen3-ASR-0.6B-Q8_0.gguf", &url, ASR_PROJECTOR_SHA)
}
